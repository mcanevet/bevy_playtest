//! The reaction detector: one feedback signal that tells whether an
//! action did something. Every exploration policy will use it, and
//! oracles will query it.
//!
//! The detector sits beside the driver loop, not inside it as a
//! system: [`ReactionDetector::observe`] runs right after
//! `app.update()`, where the per-frame recorders already run, so its
//! frame numbers are the driver's own.
//!
//! Each frame is reduced to a [`Fingerprint`] — one comparable value
//! covering:
//!
//! - the `States` trace: which state schedules ran this frame
//!   (supplied by the caller, from the state-trace recorder);
//! - the screen identity: the caller-supplied screen key (normally
//!   `ActionSurface::screen`);
//! - the per-frame state digest ([`crate::digest::compute_digest`]);
//! - spawns and despawns: the live entity count minus the harness's
//!   own probes ([`crate::injected::injected_count`]);
//! - the UI surface: the interactable-centre count and the target
//!   names with digits stripped (the old explorer's `signature`
//!   recipe, so a ticking counter in a label does not flip the bit),
//!   keeping each target's disabled flag;
//! - the cameras: `(order, is_active, translation)` per camera, so a
//!   pan, zoom or camera switch counts (needs `takeover` or `render`;
//!   without them there are no camera types to read and the part
//!   stays empty).
//!
//! Comparing two fingerprints yields a [`ReactionBits`] mask naming
//! exactly which parts changed.
//!
//! # Reacted
//!
//! **Reacted = the fingerprint changed, and that part was not already
//! changing on its own.** The second clause is the baseline: on every
//! frame with no action in flight, the parts that changed are
//! remembered (with their frame) for [`BASELINE_HORIZON`] frames.
//! Idle animation, timers and a camera that drifts all show up there,
//! so the same parts changing inside an action window are absorbed.
//! The parts left over — the novel bits — are the reaction.
//!
//! # Windows and records
//!
//! An action opens a window at [`ReactionDetector::begin_action`]
//! (the frame the delivery log stamps on it) spanning
//! [`REACTION_FRAMES`] frames, the same horizon the old explorer
//! credited hits over. When the window closes — elapsed, cut short by
//! the next action, or ended by [`ReactionDetector::settle`] — it
//! becomes a [`ReactionRecord`] with the action, its start frame, the
//! changed and novel parts, and whether it reacted. Records are kept
//! for the whole run and answer the oracle questions:
//! [`records`](ReactionDetector::records),
//! [`record_for`](ReactionDetector::record_for),
//! [`ever_reacted`](ReactionDetector::ever_reacted) and
//! [`reacted_actions`](ReactionDetector::reacted_actions).
//!
//! The detector is pure harness bookkeeping: never a system, no
//! entities, no resources, nothing added to the game's world.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

use bevy_ecs::prelude::*;

use super::action::Action;
use crate::driver::UiClickTargets;
use crate::injected::injected_count;

/// Frames a reaction may trail an action by: the window
/// [`ReactionDetector::begin_action`] opens. The old explorer's
/// `HIT_CREDIT_FRAMES`.
pub(crate) const REACTION_FRAMES: u64 = 10;

/// How long a no-input change stays remembered as self-changing: the
/// baseline horizon, long enough to catch slow timers and gentle
/// camera drift, in frames.
const BASELINE_HORIZON: u64 = 600;

/// Which observable parts of the world changed. A bitmask of the
/// parts below, so reactions stay attributable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ReactionBits(u64);

impl ReactionBits {
    /// State schedules ran (a `States` transition this frame).
    pub(crate) const STATES: Self = Self(1 << 0);
    /// The screen identity changed.
    pub(crate) const SCREEN: Self = Self(1 << 1);
    /// The per-frame state digest changed.
    pub(crate) const DIGEST: Self = Self(1 << 2);
    /// Entities were spawned or despawned.
    pub(crate) const SPAWN: Self = Self(1 << 3);
    /// The UI interactable surface changed.
    pub(crate) const UI: Self = Self(1 << 4);
    /// A camera changed (order, active flag or translation).
    pub(crate) const CAMERA: Self = Self(1 << 5);

    /// Nothing changed.
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Everything in `other` is also in `self`.
    pub(crate) fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The parts of `self` that are not in `other`.
    pub(crate) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The parts of both.
    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One frame of the game, reduced to what the detector watches. The
/// parts are kept unhashed (attributable, cheap to compare); `identity`
/// hashes them all for the record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fingerprint {
    /// The state schedules that ran this frame, sorted and deduped.
    states: Vec<String>,
    /// The screen identity key (caller-supplied).
    screen: u64,
    /// The per-frame state digest of the whole world.
    digest: u64,
    /// Live game entities (harness probes excluded).
    entities: u64,
    /// Interactable-centre count, then the target names (digits
    /// stripped) with their disabled flags, sorted and deduped.
    ui: Vec<(String, bool)>,
    /// `(order, is_active, translation bits)` per camera, sorted.
    cameras: Vec<(isize, bool, [u64; 3])>,
    /// A hash of everything above: the fingerprint proper.
    identity: u64,
}

impl Fingerprint {
    /// The parts that differ between `self` (this frame) and
    /// `previous` (the frame before).
    pub(crate) fn changed_since(&self, previous: &Fingerprint) -> ReactionBits {
        let mut bits = ReactionBits::default();
        if self.states != previous.states {
            bits = bits.union(ReactionBits::STATES);
        }
        if self.screen != previous.screen {
            bits = bits.union(ReactionBits::SCREEN);
        }
        if self.digest != previous.digest {
            bits = bits.union(ReactionBits::DIGEST);
        }
        if self.entities != previous.entities {
            bits = bits.union(ReactionBits::SPAWN);
        }
        if self.ui != previous.ui {
            bits = bits.union(ReactionBits::UI);
        }
        if self.cameras != previous.cameras {
            bits = bits.union(ReactionBits::CAMERA);
        }
        bits
    }
}

/// Target names with digits stripped (the old explorer's `signature`
/// recipe: a counter or score inside a label must not flip the UI
/// bit), keeping the disabled flag, sorted and deduped.
fn ui_names(targets: &[(String, bool)]) -> Vec<(String, bool)> {
    let mut names: Vec<(String, bool)> = targets
        .iter()
        .map(|(name, disabled)| {
            (
                name.chars()
                    .filter(|c| !c.is_numeric())
                    .collect::<String>(),
                *disabled,
            )
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Take the fingerprint of the world as it stands after the frame:
/// the six parts above, folded into one [`Fingerprint`].
pub(crate) fn fingerprint(world: &mut World, states: &[String], screen: u64) -> Fingerprint {
    let mut states: Vec<String> = states.to_vec();
    states.sort();
    states.dedup();

    let digest = crate::digest::compute_digest(world);
    let entities = world
        .entities()
        .count_spawned()
        .saturating_sub(injected_count(world) as u32) as u64;

    let ui = world
        .get_resource::<UiClickTargets>()
        .map(|targets| ui_names(&targets.ids))
        .unwrap_or_default();

    // Needs the camera crates: without `takeover` or `render` there
    // are no camera types to read, and the part stays empty (its bit
    // never flips).
    #[cfg(any(feature = "takeover", feature = "render"))]
    let mut cameras: Vec<(isize, bool, [u64; 3])> = world
        .query::<(&bevy_camera::Camera, &bevy_transform::prelude::GlobalTransform)>()
        .iter(world)
        .map(|(camera, transform)| {
            let t = transform.translation();
            (
                camera.order,
                camera.is_active,
                [
                    t.x.to_bits() as u64,
                    t.y.to_bits() as u64,
                    t.z.to_bits() as u64,
                ],
            )
        })
        .collect();
    #[cfg(any(feature = "takeover", feature = "render"))]
    cameras.sort();
    #[cfg(not(any(feature = "takeover", feature = "render")))]
    let cameras: Vec<(isize, bool, [u64; 3])> = Vec::new();

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&states, screen, digest, entities, &ui, &cameras).hash(&mut hasher);
    let identity = hasher.finish();

    Fingerprint {
        states,
        screen,
        digest,
        entities,
        ui,
        cameras,
        identity,
    }
}

/// One action's window, resolved: what was tried, when, and which of
/// its changes were its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReactionRecord {
    /// The frame the action started on (the delivery log's frame).
    pub(crate) frame: u64,
    /// The frame the window closed on (start + [`REACTION_FRAMES`],
    /// or earlier when cut short).
    pub(crate) end_frame: u64,
    /// The action that was tried.
    pub(crate) action: Action,
    /// Why the action did not run (the delivery log's reason), if any.
    pub(crate) error: Option<String>,
    /// Everything that changed in the window.
    pub(crate) changed: ReactionBits,
    /// The changes the baseline could not explain: the reaction.
    pub(crate) novel: ReactionBits,
    /// The changes the baseline absorbed (already changing on its
    /// own).
    pub(crate) baseline: ReactionBits,
}

impl ReactionRecord {
    /// Did any change survive the baseline?
    pub(crate) fn reacted(&self) -> bool {
        !self.novel.is_empty()
    }
}

/// The action currently in flight: its window and what changed inside
/// it so far.
struct Window {
    start: u64,
    end: u64,
    action: Action,
    error: Option<String>,
    changed: ReactionBits,
    novel: ReactionBits,
}

/// The reaction detector: harness-side bookkeeping only, one per run.
#[derive(Default)]
pub(crate) struct ReactionDetector {
    /// Finished records, oldest first.
    records: Vec<ReactionRecord>,
    /// The window of the action in flight, if any.
    window: Option<Window>,
    /// The previous frame's fingerprint (None before the first
    /// observation).
    previous: Option<Fingerprint>,
    /// Parts that changed on no-input frames, with the frame, newest
    /// last: the baseline. Kept for [`BASELINE_HORIZON`] frames.
    baseline: VecDeque<(u64, ReactionBits)>,
    /// The last frame observed.
    last_frame: u64,
}

impl ReactionDetector {
    /// Open the window for `action` starting at `frame` (the delivery
    /// log's start frame). Closes the window of a previous action if
    /// one is still open (cut short at the previous frame).
    pub(crate) fn begin_action(
        &mut self,
        frame: u64,
        action: Action,
        error: Option<String>,
    ) {
        if let Some(window) = self.window.take() {
            let end = self.last_frame.min(window.end);
            self.records.push(Self::resolve(window, end));
        }
        self.window = Some(Window {
            start: frame,
            end: frame + REACTION_FRAMES,
            action,
            error,
            changed: ReactionBits::default(),
            novel: ReactionBits::default(),
        });
    }

    /// Observe one frame, right after `app.update()`: `frame` is the
    /// driver's frame number, `states` the labels the state-trace
    /// recorder saw run, `screen` the current screen key (normally
    /// `ActionSurface::screen`). Fingerprint the world, diff against
    /// the previous frame, and attribute the change: to the open
    /// window if one covers this frame, to the baseline otherwise.
    /// A window whose horizon elapsed closes here and becomes a
    /// record.
    pub(crate) fn observe(
        &mut self,
        frame: u64,
        states: &[String],
        screen: u64,
        world: &mut World,
    ) {
        self.last_frame = frame;
        let fingerprint = fingerprint(world, states, screen);
        let Some(previous) = self.previous.replace(fingerprint.clone()) else {
            return; // The first observation only seeds.
        };
        let bits = fingerprint.changed_since(&previous);
        if bits.is_empty() {
            return;
        }
        if self.window.as_ref().is_some_and(|w| frame <= w.end) {
            // Inside the window: attribute the change to the action,
            // minus the parts already changing on their own.
            let self_changing = self.self_changing(frame);
            let window = self.window.as_mut().expect("window just checked");
            window.changed = window.changed.union(bits);
            window.novel = window.novel.union(bits.without(self_changing));
            return;
        }
        if let Some(window) = self.window.take() {
            // The horizon elapsed: close the window, and this frame —
            // after the action — feeds the baseline again.
            let end = window.end;
            self.records.push(Self::resolve(window, end));
        }
        self.note_baseline(frame, bits);
    }

    /// Close any open window (end of a run, or between episodes) and
    /// make its record final. Windows closed here keep whatever the
    /// frames so far showed.
    pub(crate) fn settle(&mut self) {
        if let Some(window) = self.window.take() {
            let end = self.last_frame.min(window.end);
            self.records.push(Self::resolve(window, end));
        }
    }

    /// Nothing in flight: no window is open.
    pub(crate) fn is_idle(&self) -> bool {
        self.window.is_none()
    }

    /// All finished records, oldest first.
    pub(crate) fn records(&self) -> &[ReactionRecord] {
        &self.records
    }

    /// The record whose window covers `frame`, if any: what was being
    /// tried when something was observed.
    pub(crate) fn record_for(&self, frame: u64) -> Option<&ReactionRecord> {
        self.records
            .iter()
            .rev()
            .find(|record| record.frame <= frame && frame <= record.end_frame)
            .or_else(|| self.records.iter().rev().find(|record| record.frame <= frame))
    }

    /// Did any action ever have an effect outside the baseline?
    pub(crate) fn ever_reacted(&self) -> bool {
        self.records.iter().any(|record| record.reacted())
    }

    /// The records of the actions that reacted, in try order.
    pub(crate) fn reacted_actions(&self) -> impl Iterator<Item = &ReactionRecord> {
        self.records.iter().filter(|record| record.reacted())
    }

    /// The parts already changing on their own within the horizon
    /// ending at `frame`: the baseline as a mask.
    fn self_changing(&self, frame: u64) -> ReactionBits {
        let cutoff = frame.saturating_sub(BASELINE_HORIZON);
        self.baseline
            .iter()
            .rev()
            .take_while(|(at, _)| *at > cutoff)
            .fold(ReactionBits::default(), |bits, (_, more)| bits.union(*more))
    }

    /// Remember a no-input change for the baseline, dropping entries
    /// older than the horizon.
    fn note_baseline(&mut self, frame: u64, bits: ReactionBits) {
        let cutoff = frame.saturating_sub(BASELINE_HORIZON);
        while self
            .baseline
            .front()
            .is_some_and(|(at, _)| *at <= cutoff)
        {
            self.baseline.pop_front();
        }
        self.baseline.push_back((frame, bits));
    }

    /// Fold a closed window into a record: the novel part is what the
    /// window collected, the baseline part the rest of the change.
    fn resolve(window: Window, end: u64) -> ReactionRecord {
        ReactionRecord {
            frame: window.start,
            end_frame: end,
            action: window.action,
            error: window.error,
            changed: window.changed,
            novel: window.novel,
            baseline: window.changed.without(window.novel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;
    use bevy_ecs::prelude::{Name, Resource};
    use bevy_transform::prelude::Transform;

    /// Fires once, then stands down: the stand-in for an action that
    /// worked (a state transition).
    #[derive(Resource, Default)]
    struct Fire(bool);

    /// Idle animation: moves every frame unconditionally. Spawns a
    /// labelled entity when `Fire` is set, once.
    fn fire(world: &mut World) {
        let mut transforms = world.query::<&mut Transform>();
        for mut transform in transforms.iter_mut(world) {
            transform.translation.z += 1.0;
        }
        if world.resource::<Fire>().0 {
            world.resource_mut::<Fire>().0 = false;
            world.spawn(Name::new("level_panel"));
        }
    }

    fn fired_app() -> App {
        let mut app = App::new();
        app.init_resource::<Fire>();
        app.add_systems(bevy_app::Update, fire);
        app
    }

    fn tick(app: &mut App, detector: &mut ReactionDetector, frame: u64, states: &[&str]) {
        app.update();
        let states: Vec<String> = states.iter().map(|s| s.to_string()).collect();
        detector.observe(frame, &states, 1, app.world_mut());
    }

    #[test]
    fn an_action_that_changes_state_counts_as_a_reaction() {
        let mut app = fired_app();
        app.world_mut().spawn(Transform::default());
        let mut detector = ReactionDetector::default();

        // Two no-input frames: the idle animation becomes the
        // baseline.
        for frame in 0..2 {
            tick(&mut app, &mut detector, frame, &[]);
        }

        // The action: the "state transition" fires on its frame.
        app.world_mut().resource_mut::<Fire>().0 = true;
        detector.begin_action(
            2,
            Action::Keys {
                keys: vec!["KeyE".into()],
                hold: 1,
            },
            None,
        );
        tick(&mut app, &mut detector, 2, &["OnEnter(InGame)"]);
        for frame in 3..=13 {
            tick(&mut app, &mut detector, frame, &[]);
        }

        assert!(detector.is_idle());
        let [record] = detector.records() else {
            panic!("one window, one record: {:?}", detector.records());
        };
        assert_eq!(record.frame, 2);
        assert_eq!(record.end_frame, 2 + REACTION_FRAMES);
        assert!(record.error.is_none());
        assert!(record.reacted(), "a state transition is a reaction");
        assert!(
            record.novel.contains(ReactionBits::STATES),
            "the state part is novel: {:?}",
            record.novel
        );
        assert!(
            !record.novel.contains(ReactionBits::DIGEST),
            "the digest part was already changing on its own: {:?}",
            record.novel
        );
        assert!(record.changed.contains(ReactionBits::DIGEST));

        // The oracle queries.
        assert!(detector.ever_reacted());
        assert_eq!(detector.reacted_actions().count(), 1);
        assert!(detector.record_for(2).is_some_and(|r| r.frame == 2));
        assert!(detector.record_for(12).is_some_and(|r| r.frame == 2));
    }

    #[test]
    fn an_already_changing_part_does_not_count() {
        let mut app = fired_app();
        app.world_mut().spawn(Transform::default());
        let mut detector = ReactionDetector::default();

        // The idle animation alone: two baseline frames...
        for frame in 0..2 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        // ...then an action window it keeps moving through.
        detector.begin_action(2, Action::Wait { frames: 1 }, None);
        for frame in 2..=13 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.settle();

        let [record] = detector.records() else {
            panic!("one window, one record: {:?}", detector.records());
        };
        assert!(
            !record.reacted(),
            "idle animation must not count as a reaction"
        );
        assert!(record.novel.is_empty());
        assert!(
            record.baseline.contains(ReactionBits::DIGEST),
            "the change is attributed to the baseline: {:?}",
            record.baseline
        );
        assert!(!detector.ever_reacted());
        assert_eq!(detector.reacted_actions().count(), 0);
    }

    #[test]
    fn a_record_can_be_cut_short_by_the_next_action() {
        let mut app = fired_app();
        app.world_mut().spawn(Transform::default());
        let mut detector = ReactionDetector::default();
        for frame in 0..2 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(2, Action::Wait { frames: 1 }, None);
        tick(&mut app, &mut detector, 2, &[]);
        // The next action cuts the window short at the last frame
        // observed.
        detector.begin_action(3, Action::Wait { frames: 1 }, None);
        for frame in 3..=14 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.settle();

        let [first, second] = detector.records() else {
            panic!("two windows, two records: {:?}", detector.records());
        };
        assert_eq!((first.frame, first.end_frame), (2, 2));
        assert_eq!((second.frame, second.end_frame), (3, 13));
    }

    #[test]
    fn identical_worlds_share_a_fingerprint() {
        let mut a = World::new();
        a.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        let mut b = World::new();
        b.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        let fa = fingerprint(&mut a, &["OnEnter(Menu)".to_string()], 42);
        let fb = fingerprint(&mut b, &["OnEnter(Menu)".to_string()], 42);
        assert_eq!(fa, fb, "identical states must fingerprint equal");

        b.spawn(Transform::from_xyz(9.0, 0.0, 0.0));
        let fc = fingerprint(&mut b, &["OnEnter(Menu)".to_string()], 42);
        assert_ne!(fb, fc, "a spawn must change the fingerprint");
        assert_eq!(
            fc.changed_since(&fb),
            ReactionBits::DIGEST.union(ReactionBits::SPAWN),
            "a spawn flips exactly the digest and spawn parts"
        );
    }

    #[test]
    fn reaction_parts_are_disjoint_bits() {
        let parts = [
            ReactionBits::STATES,
            ReactionBits::SCREEN,
            ReactionBits::DIGEST,
            ReactionBits::SPAWN,
            ReactionBits::UI,
            ReactionBits::CAMERA,
        ];
        let all = parts.iter().fold(ReactionBits::default(), |a, b| a.union(*b));
        assert_eq!(all, ReactionBits(63), "six parts, six bits");
        for part in parts {
            assert!(all.contains(part));
            assert!(!part.is_empty());
        }
        assert!(ReactionBits::default().is_empty());
        assert_eq!(all.without(ReactionBits::DIGEST).0, 63 & !4);
    }

    #[test]
    fn ui_names_strip_digits_and_keep_disabled_flags() {
        let targets = vec![
            ("Level 12".to_string(), false),
            ("Level 99".to_string(), false),
            ("Quit".to_string(), true),
        ];
        // Both counters collapse to one "Level " target (digits
        // stripped, deduped); the disabled flag survives.
        assert_eq!(
            ui_names(&targets),
            vec![("Level ".to_string(), false), ("Quit".to_string(), true)]
        );
    }
}
