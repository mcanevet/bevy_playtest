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
//!   (supplied by the caller, from the state-trace recorder). A
//!   transition is an event, so this part counts as changed on every
//!   frame where any state schedule ran, not by diffing frames (the
//!   frame after a transition would otherwise flip it again);
//! - the screen identity: the caller-supplied screen key (normally
//!   `ActionSurface::screen`);
//! - the world's content: the state digest without its entity and
//!   archetype counts (`digest::compute_content_digest`), so picking
//!   adding its hover component to a node is not a change;
//! - spawns and despawns: the live entity count, leaving out resource
//!   entities, the harness's own probes
//!   ([`HarnessInjected`](crate::injected::HarnessInjected)) and the
//!   virtual pad the delivery plugs in;
//! - the UI surface, enumerated fresh each frame (`takeover` only;
//!   empty without it): the target names with digits stripped (the old
//!   explorer's `signature` recipe, so a ticking counter in a label
//!   does not flip the bit), keeping each target's disabled flag and
//!   its multiplicity (a fifth "Item" button counts);
//! - the cameras: order, active flag, world transform and projection
//!   scale (orthographic scale or perspective field of view) per
//!   game camera (harness probe cameras excluded), so a pan,
//!   rotation, zoom or camera switch counts (needs
//!   `takeover` or `render`; without them there are no camera types
//!   to read and the part stays empty);
//! - how things look: rotation and scale, visibility and text, so
//!   turning the player, showing a hidden panel or relabelling a
//!   button counts (visibility needs `takeover` or `render`, text
//!   needs `takeover`);
//! - gamepad state: connected game-owned pads, pressed buttons and
//!   quantized axis values (the harness-driven [`VirtualPad`] is left
//!   out), so a game reacting only to gamepad input still registers as
//!   a reaction.
//!
//! Comparing two fingerprints yields a [`ReactionBits`] mask naming
//! exactly which parts changed.
//!
//! # Reacted
//!
//! **Reacted = the fingerprint changed, and that part was not already
//! changing on its own.** The second clause is the baseline: on every
//! frame with no action in flight, the parts that changed are
//! remembered (with their frame) for [`BASELINE_HORIZON`] frames. A
//! part counts as self-changing once it has a rhythm there: it changed
//! in [`BASELINE_MIN_RUNS`] separate runs of frames, or over one run of
//! at least [`BASELINE_LONG_RUN`] consecutive frames. Idle animation,
//! timers and a camera that drifts all repeat, so the same parts
//! changing inside an action window are absorbed, while a one-off
//! change (the boot frame's spawns, a splash screen leaving, even when
//! it spills into the next frame's layout) does not mute its part for
//! the whole horizon. A window judges against the baseline as it stood
//! when the window opened, so a long action keeps it. The parts left over — the novel bits — are
//! the reaction.
//!
//! The baseline only learns on frames outside every window, so a
//! caller that plays actions back to back must leave idle frames
//! between them, or the baseline goes stale and idle animation starts
//! to look like a reaction. Right after a window, the parts it changed
//! that the baseline could not explain stay out of the baseline while
//! they keep changing (up to [`SETTLE_FRAMES`]): an action's own fade
//! or camera ease is not the world changing on its own.
//!
//! # Windows and records
//!
//! An action opens a window at [`ReactionDetector::begin_action`]
//! (the frame its input lands on, on the driver's clock) spanning its
//! whole timeline plus [`REACTION_FRAMES`] frames, the horizon the
//! old explorer credited hits over. An action that did not run opens
//! none. When the window closes — elapsed, cut short by the next
//! action, or ended by [`ReactionDetector::settle`] — it
//! becomes a [`ReactionRecord`] with the action, its start frame, the
//! changed and novel parts, and whether it reacted. Records are kept
//! for the whole run and answer the oracle questions:
//! [`records`](ReactionDetector::records),
//! [`record_for`](ReactionDetector::record_for),
//! [`ever_reacted`](ReactionDetector::ever_reacted) and
//! [`reacted_actions`](ReactionDetector::reacted_actions).
//! [`ReactionDetector::reset`] starts a new episode over.
//!
//! The detector is pure harness bookkeeping: never a system, no
//! entities, no resources, nothing added to the game's world.

use std::collections::VecDeque;

use bevy_ecs::prelude::*;

use super::action::{compile, Action};

/// Frames a reaction may trail an action by: the window
/// [`ReactionDetector::begin_action`] opens. The old explorer's
/// `HIT_CREDIT_FRAMES`.
pub(crate) const REACTION_FRAMES: u64 = 10;

/// How long a no-input change stays remembered as self-changing: the
/// baseline horizon, long enough to catch slow timers and gentle
/// camera drift, in frames.
const BASELINE_HORIZON: u64 = 600;

/// How long after an action's window its still-changing parts stay
/// out of the baseline at most, in frames: long enough for a fade or
/// a camera easing in, short enough that an action that started a
/// perpetual animation does not keep that part looking novel forever.
const SETTLE_FRAMES: u64 = 60;

/// How many quiet frames end a part's settling: a few, so a tween
/// that updates on alternate frames (a fixed timestep) keeps settling.
const SETTLE_QUIET: u64 = 4;

/// How many separate runs of changing frames (split by a quiet or
/// unobserved frame) within [`BASELINE_HORIZON`] make a part
/// self-changing: three, so a repeat is needed, and two unrelated
/// one-off events (a boot sequence's splash and loading screens) are
/// not taken for a rhythm.
const BASELINE_MIN_RUNS: usize = 3;

/// How many consecutive changing frames make a part self-changing on
/// their own: a continuous animation seen over one idle gap. Three, so
/// a one-off event spilling into the next frame is not a rhythm.
pub(crate) const BASELINE_LONG_RUN: usize = 3;

/// How many parts a fingerprint has: the bits of [`ReactionBits`].
const PARTS: usize = 8;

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
    /// How things look: rotation, scale, visibility or text.
    pub(crate) const LOOK: Self = Self(1 << 6);
    /// Gamepad state: connected pads, pressed buttons, axis values.
    pub(crate) const GAMEPAD: Self = Self(1 << 7);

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

    /// Each single part, with its index, in bit order.
    fn parts() -> impl Iterator<Item = (usize, Self)> {
        (0..PARTS).map(|i| (i, Self(1 << i)))
    }
}

/// One frame of the game, reduced to what the detector watches. The
/// parts are kept apart so a change stays attributable.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fingerprint {
    /// The state schedules that ran this frame, sorted and deduped.
    states: Vec<String>,
    /// The screen identity key (caller-supplied).
    screen: u64,
    /// The world's content digest (no entity or archetype counts).
    digest: u64,
    /// Live game entities (harness probes excluded).
    entities: u64,
    /// The target names (digits stripped) with their disabled flags,
    /// sorted, duplicates kept.
    ui: Vec<(String, bool)>,
    /// `(order, is_active, world transform bits, projection scale
    /// bits)` per camera, sorted.
    cameras: Vec<CameraKey>,
    /// How things look, hashed: rotation and scale, visibility and
    /// text (see [`appearance`]).
    look: u64,
    /// Gamepad state per connected pad, sorted: pressed buttons and
    /// quantized axis values (see [`gamepad_state`]).
    gamepad: Vec<Vec<String>>,
}

/// One camera's part of the fingerprint: order, active flag, the bits
/// of its world affine transform, and of its projection's scale
/// (orthographic scale or perspective field of view; zero for custom
/// projections or none).
type CameraKey = (isize, bool, [u32; 12], u32);

impl Fingerprint {
    /// The parts that differ between `self` (this frame) and
    /// `previous` (the frame before).
    pub(crate) fn changed_since(&self, previous: &Fingerprint) -> ReactionBits {
        let mut bits = ReactionBits::default();
        if !self.states.is_empty() {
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
        if self.look != previous.look {
            bits = bits.union(ReactionBits::LOOK);
        }
        if self.gamepad != previous.gamepad {
            bits = bits.union(ReactionBits::GAMEPAD);
        }
        bits
    }
}

/// Target names with digits stripped (the old explorer's `signature`
/// recipe: a counter or score inside a label must not flip the UI
/// bit), keeping the disabled flag, sorted. Duplicates stay, so a
/// target appearing beside an identical one still counts.
fn ui_names(targets: &[(String, bool)]) -> Vec<(String, bool)> {
    let mut names: Vec<(String, bool)> = targets
        .iter()
        .map(|(name, disabled)| (without_digits(name), *disabled))
        .collect();
    names.sort();
    names
}

/// `text` with its digits removed: a counter, clock or score must not
/// look like a change of its own.
fn without_digits(text: &str) -> String {
    text.chars().filter(|c| !c.is_numeric()).collect()
}

/// Take the fingerprint of the world as it stands after the frame:
/// the seven parts above, folded into one [`Fingerprint`].
pub(crate) fn fingerprint(world: &mut World, states: &[String], screen: u64) -> Fingerprint {
    let mut states: Vec<String> = states.to_vec();
    states.sort();
    states.dedup();

    let digest = crate::digest::compute_content_digest(world);
    // Resources are entities too: the harness inserting one (the
    // action queue, say) is not the game spawning anything.
    let entities = world
        .query_filtered::<(), (
            Without<bevy_ecs::resource::IsResource>,
            Without<crate::injected::HarnessInjected>,
            Without<super::deliver::VirtualPad>,
        )>()
        .iter(world)
        .count() as u64;

    // Enumerated fresh every frame: the driver's click-target list
    // only refreshes on its recapture interval, later than a
    // reaction window. Needs `takeover` (the UI enumeration);
    // without it the part stays empty.
    #[cfg(feature = "takeover")]
    let ui = ui_names(
        &crate::discovery::ui_surface::enumerate_ui(world)
            .interactables
            .into_iter()
            .filter(|target| target.center.is_some())
            .map(|target| {
                let label = target
                    .label
                    .as_deref()
                    .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| format!("<{:?}>", target.role));
                (label, target.disabled)
            })
            .collect::<Vec<_>>(),
    );
    #[cfg(not(feature = "takeover"))]
    let ui: Vec<(String, bool)> = Vec::new();

    // Needs the camera crates: without `takeover` or `render` there
    // are no camera types to read, and the part stays empty (its bit
    // never flips).
    #[cfg(any(feature = "takeover", feature = "render"))]
    let mut cameras: Vec<CameraKey> = world
        .query_filtered::<(
            &bevy_camera::Camera,
            &bevy_transform::prelude::GlobalTransform,
            Option<&bevy_camera::Projection>,
        ), Without<crate::injected::HarnessInjected>>()
        .iter(world)
        .map(|(camera, transform, projection)| {
            let scale = match projection {
                Some(bevy_camera::Projection::Orthographic(o)) => o.scale,
                Some(bevy_camera::Projection::Perspective(p)) => p.fov,
                Some(bevy_camera::Projection::Custom(_)) | None => 0.0,
            };
            (
                camera.order,
                camera.is_active,
                transform.affine().to_cols_array().map(f32::to_bits),
                scale.to_bits(),
            )
        })
        .collect();
    #[cfg(any(feature = "takeover", feature = "render"))]
    cameras.sort();
    #[cfg(not(any(feature = "takeover", feature = "render")))]
    let cameras: Vec<CameraKey> = Vec::new();

    Fingerprint {
        states,
        screen,
        digest,
        entities,
        ui,
        cameras,
        look: appearance(world),
        gamepad: gamepad_state(world),
    }
}

/// Per connected game-owned pad: sorted pressed button names and
/// quantized axis values. Axis values are quantized to three decimals so
/// a tiny noise drift (deadzone filter rounding) does not flap the part
/// while a real deflection does. The harness-driven `VirtualPad` is left
/// out: driving it is the bot's action, not the game reacting; a game's
/// own `Gamepad` entities still count.
fn gamepad_state(world: &mut World) -> Vec<Vec<String>> {
    use bevy_input::gamepad::{Gamepad, GamepadInput};
    let mut pads: Vec<Vec<String>> = world
        .query_filtered::<&Gamepad, Without<super::deliver::VirtualPad>>()
        .iter(world)
        .map(|pad| {
            let mut items: Vec<String> = pad
                .get_pressed()
                .map(|button| format!("btn:{button:?}"))
                .collect();
            for input in pad.get_analog_axes() {
                let value = pad.get(*input).unwrap_or(0.0);
                let quantized = (value * 1000.0).round() as i32;
                let name = match input {
                    GamepadInput::Axis(axis) => format!("axis:{axis:?}"),
                    GamepadInput::Button(button) => format!("btn_analog:{button:?}"),
                };
                items.push(format!("{name}={quantized}"));
            }
            items.sort();
            items
        })
        .collect();
    pads.sort();
    pads
}

/// How the game's things look, beyond where they are (the content
/// digest only hashes translations): every rotation and scale, every
/// visibility, and every text (digits stripped, like the UI part's
/// names), sorted. Harness probes are left out.
/// A reaction that rotates the player, shows a hidden panel or changes
/// a label lands here. Visibility needs `takeover` or `render` and
/// text needs `takeover`; without them those parts are not hashed.
fn appearance(world: &mut World) -> u64 {
    use crate::digest::{fnv_hasher, hash_u64, hash_usize};
    use crate::injected::HarnessInjected;
    let mut hasher = fnv_hasher();
    let mut poses: Vec<[u32; 7]> = world
        .query_filtered::<&bevy_transform::prelude::Transform, Without<HarnessInjected>>()
        .iter(world)
        .map(|t| {
            let (r, s) = (t.rotation, t.scale);
            [r.x, r.y, r.z, r.w, s.x, s.y, s.z].map(f32::to_bits)
        })
        .collect();
    poses.sort_unstable();
    hasher = hash_usize(hasher, poses.len());
    for bits in poses.iter().flatten() {
        hasher = hash_u64(hasher, u64::from(*bits));
    }
    #[cfg(any(feature = "takeover", feature = "render"))]
    {
        let mut shown: Vec<u8> = world
            .query_filtered::<&bevy_camera::visibility::Visibility, Without<HarnessInjected>>()
            .iter(world)
            .map(|v| match v {
                bevy_camera::visibility::Visibility::Inherited => 0,
                bevy_camera::visibility::Visibility::Hidden => 1,
                bevy_camera::visibility::Visibility::Visible => 2,
            })
            .collect();
        shown.sort_unstable();
        hasher = hash_usize(hasher, shown.len());
        for v in shown {
            hasher = hash_u64(hasher, u64::from(v));
        }
    }
    #[cfg(feature = "takeover")]
    {
        let mut texts: Vec<String> = Vec::new();
        texts.extend(
            world
                .query_filtered::<&bevy::ui::widget::Text, Without<HarnessInjected>>()
                .iter(world)
                .map(|t| without_digits(&t.0)),
        );
        texts.extend(
            world
                .query_filtered::<&bevy::text::TextSpan, Without<HarnessInjected>>()
                .iter(world)
                .map(|t| without_digits(&t.0)),
        );
        texts.extend(
            world
                .query_filtered::<&bevy_sprite::Text2d, Without<HarnessInjected>>()
                .iter(world)
                .map(|t| without_digits(&t.0)),
        );
        texts.sort_unstable();
        hasher = hash_usize(hasher, texts.len());
        for text in &texts {
            hasher = hash_usize(hasher, text.len());
            for byte in text.bytes() {
                hasher = hash_u64(hasher, u64::from(byte));
            }
        }
    }
    hasher
}

/// One action's window, resolved: what was tried, when, and which of
/// its changes were its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReactionRecord {
    /// The frame the action started on (the driver's frame).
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
    /// Per part, how many observed frames it changed on inside the
    /// window, and the last of them: what tells a lasting effect from
    /// a one-off.
    activity: [(u32, u64); PARTS],
}

/// One part settling after the window that changed it: kept out of
/// the baseline, and out of later windows, until `until`, or until it
/// has been quiet for [`SETTLE_QUIET`] frames since `last_change`.
#[derive(Clone, Copy, Debug)]
struct Settle {
    until: u64,
    last_change: u64,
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
    /// Per part, the last frame it is kept out of the baseline on,
    /// while it is still settling after a window that changed it
    /// novelly: an action's own lasting effect (a fade, a camera
    /// easing to its new target) is not the world changing on its own.
    settling: [Option<Settle>; PARTS],
    /// The last frame observed.
    last_frame: u64,
}

impl ReactionDetector {
    /// Open the window for `action` starting at `frame`, the frame its
    /// input lands on, counted on the same clock as
    /// [`observe`](Self::observe) (the driver's frame — not the
    /// delivery queue's own count, which starts when the queue does).
    /// Call it before that frame's `observe`. The window spans the
    /// action's whole timeline plus [`REACTION_FRAMES`], so a long
    /// hold or drag is never mistaken for no-input frames. Closes the
    /// window of a previous action if one is still open (cut short at
    /// the last frame observed).
    ///
    /// An action that did not run (`error` is set), or a
    /// [`Action::Wait`] (no input), opens no window and leaves the one
    /// in flight open: its record is final at once,
    /// with no change credited to it. Frames observed before `frame`
    /// still count as no-input frames.
    pub(crate) fn begin_action(&mut self, frame: u64, action: Action, error: Option<String>) {
        let window = Window {
            start: frame,
            end: frame,
            action,
            error,
            changed: ReactionBits::default(),
            novel: ReactionBits::default(),
            activity: [(0, 0); PARTS],
        };
        if window.error.is_some() || matches!(window.action, Action::Wait { .. }) {
            // Nothing ran, or nothing was input (a wait): the action in
            // flight keeps its window, and the frames stay no-input
            // frames.
            self.records.push(Self::resolve(window, frame));
            return;
        }
        if let Some(open) = self.window.take() {
            let end = self.last_frame.min(open.end).max(open.start);
            self.close(open, end);
        }
        let frames = compile(&window.action).map_or(1, |timeline| u64::from(timeline.frames));
        self.window = Some(Window {
            end: frame + frames.saturating_sub(1) + REACTION_FRAMES,
            ..window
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
        let observed_before = std::mem::replace(&mut self.last_frame, frame);
        let fingerprint = fingerprint(world, states, screen);
        let Some(previous) = self.previous.replace(fingerprint.clone()) else {
            return; // The first observation only seeds.
        };
        let bits = fingerprint.changed_since(&previous);
        let settling = self.settle_step(frame, bits);
        let elapsed = self.window.as_ref().is_some_and(|w| frame > w.end);
        if elapsed && observed_before >= self.window.as_ref().map_or(0, |w| w.end) {
            // Its last frame was observed already: close it untouched.
            let window = self.window.take().expect("window just checked");
            let end = window.end;
            self.close(window, end);
        }
        if let Some((start, end)) = self
            .window
            .as_ref()
            .map(|w| (w.start, w.end))
            .filter(|(start, _)| frame >= *start)
        {
            // Inside the window — or past it with frames skipped, the
            // diff then spanning its last frames: attribute the change
            // to the action, minus the parts already changing on their
            // own as of the window's start, and minus an earlier
            // action's parts still settling.
            let self_changing = self.self_changing(start).union(settling);
            let window = self.window.as_mut().expect("window just checked");
            window.changed = window.changed.union(bits);
            window.novel = window.novel.union(bits.without(self_changing));
            for (i, part) in ReactionBits::parts() {
                if bits.contains(part) {
                    window.activity[i] = (window.activity[i].0 + 1, frame);
                }
            }
            if frame >= end {
                // Its last frame: the record is final now, so the
                // detector reads idle without waiting for a change.
                let window = self.window.take().expect("window just checked");
                self.close(window, end);
            }
            return;
        }
        // An action's parts still settling stay out of the baseline.
        let learn = bits.without(settling);
        if !learn.is_empty() {
            self.note_baseline(frame, learn);
        }
    }

    /// Close any open window (end of a run) and make its record final.
    /// A window closed here keeps whatever the frames so far showed.
    pub(crate) fn settle(&mut self) {
        if let Some(window) = self.window.take() {
            let end = self.last_frame.min(window.end).max(window.start);
            self.close(window, end);
        }
    }

    /// Start over at an episode boundary: settle the open window, then
    /// forget the last fingerprint and the baseline, so the next
    /// episode's first frame only seeds and the old episode's rhythms
    /// mute nothing. The records stay.
    pub(crate) fn reset(&mut self) {
        self.settle();
        self.previous = None;
        self.baseline.clear();
        self.settling = [None; PARTS];
    }

    /// Nothing in flight: no window is open.
    pub(crate) fn is_idle(&self) -> bool {
        self.window.is_none()
    }

    /// The frame of the most recently CLOSED window, if any: emission
    /// waits a few idle frames past it (the baseline rhythm needs its
    /// quiet frames between actions).
    pub(crate) fn last_closed_frame(&self) -> Option<u64> {
        self.records.last().map(|r| r.end_frame)
    }

    /// All finished records, oldest first.
    pub(crate) fn records(&self) -> &[ReactionRecord] {
        &self.records
    }

    /// The record whose window covers `frame`, if any: what was being
    /// tried when something was observed. Actions that delivered no
    /// input (failed, or a wait) had no window and are never the
    /// answer.
    pub(crate) fn record_for(&self, frame: u64) -> Option<&ReactionRecord> {
        self.records.iter().rev().find(|record| {
            record.error.is_none()
                && !matches!(record.action, Action::Wait { .. })
                && record.frame <= frame
                && frame <= record.end_frame
        })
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
    /// ending at `frame`: those with a rhythm there —
    /// [`BASELINE_MIN_RUNS`] separate runs of changing frames, or one
    /// run of [`BASELINE_LONG_RUN`]. The baseline as a mask.
    fn self_changing(&self, frame: u64) -> ReactionBits {
        let cutoff = frame.saturating_sub(BASELINE_HORIZON);
        let mut mask = ReactionBits::default();
        for (_, part) in ReactionBits::parts() {
            let (mut runs, mut run, mut longest, mut last) = (0, 0, 0, None);
            for (at, bits) in &self.baseline {
                if *at <= cutoff || *at > frame || !bits.contains(part) {
                    continue;
                }
                if last.is_some_and(|l: u64| l + 1 == *at) {
                    run += 1;
                } else {
                    runs += 1;
                    run = 1;
                }
                longest = longest.max(run);
                last = Some(*at);
            }
            if runs >= BASELINE_MIN_RUNS || longest >= BASELINE_LONG_RUN {
                mask = mask.union(part);
            }
        }
        mask
    }

    /// Remember a no-input change for the baseline, dropping entries
    /// older than the horizon.
    fn note_baseline(&mut self, frame: u64, bits: ReactionBits) {
        let cutoff = frame.saturating_sub(BASELINE_HORIZON);
        while self.baseline.front().is_some_and(|(at, _)| *at <= cutoff) {
            self.baseline.pop_front();
        }
        self.baseline.push_back((frame, bits));
    }

    /// Advance the settling parts to `frame`, whose change is `bits`:
    /// a part changing again stays settling, one quiet for
    /// [`SETTLE_QUIET`] frames or out of time has settled. Returns the
    /// parts still settling.
    fn settle_step(&mut self, frame: u64, bits: ReactionBits) -> ReactionBits {
        let mut active = ReactionBits::default();
        for (i, part) in ReactionBits::parts() {
            let Some(settle) = self.settling[i].as_mut() else {
                continue;
            };
            if frame > settle.until || frame.saturating_sub(settle.last_change) > SETTLE_QUIET {
                self.settling[i] = None;
                continue;
            }
            if bits.contains(part) {
                settle.last_change = frame;
            }
            active = active.union(part);
        }
        active
    }

    /// Close `window` at `end` into a record, and keep the parts it
    /// changed out of the baseline while they settle.
    fn close(&mut self, window: Window, end: u64) {
        // Only the novel parts: a part the baseline already explained
        // keeps teaching it, or idle animation would stop being learned
        // after every action. Only lasting effects: changing on more
        // than one frame and still changing near the end; a one-off
        // spawn is over and must not mask the next action's. Merged, so
        // an earlier action's part keeps settling.
        for (i, part) in ReactionBits::parts() {
            let (frames, last_change) = window.activity[i];
            let lasting = frames >= 2 && end.saturating_sub(last_change) <= SETTLE_QUIET;
            if window.novel.contains(part) && lasting {
                let until = end + SETTLE_FRAMES;
                let earlier = self.settling[i];
                self.settling[i] = Some(Settle {
                    until: earlier.map_or(until, |s| s.until.max(until)),
                    last_change: earlier.map_or(last_change, |s| s.last_change.max(last_change)),
                });
            }
        }
        self.records.push(Self::resolve(window, end));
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

    /// A one-frame action: the cursor moves, nothing else.
    fn hover() -> Action {
        Action::Hover { at: [1.0, 1.0] }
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

        // No-input frames (the first only seeds): the idle animation
        // repeats and becomes the baseline.
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }

        // The action: the "state transition" fires on its frame.
        app.world_mut().resource_mut::<Fire>().0 = true;
        detector.begin_action(
            4,
            Action::Keys {
                keys: vec!["KeyE".into()],
                hold: 1,
            },
            None,
        );
        tick(&mut app, &mut detector, 4, &["OnEnter(InGame)"]);
        // Press on frame 4, release on 5: the window runs to 5 + 10.
        let end = 5 + REACTION_FRAMES;
        for frame in 5..=end {
            tick(&mut app, &mut detector, frame, &[]);
        }

        assert!(detector.is_idle(), "the window closes on its last frame");
        let [record] = detector.records() else {
            panic!("one window, one record: {:?}", detector.records());
        };
        assert_eq!(record.frame, 4);
        assert_eq!(record.end_frame, end);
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
        assert!(detector.record_for(4).is_some_and(|r| r.frame == 4));
        assert!(detector.record_for(end).is_some_and(|r| r.frame == 4));
        assert!(detector.record_for(3).is_none(), "before the window");
        assert!(detector.record_for(end + 1).is_none(), "after the window");
    }

    #[test]
    fn an_already_changing_part_does_not_count() {
        let mut app = fired_app();
        app.world_mut().spawn(Transform::default());
        let mut detector = ReactionDetector::default();

        // The idle animation alone: a few baseline frames...
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        // ...then an action window it keeps moving through.
        detector.begin_action(4, hover(), None);
        for frame in 4..=14 {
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
        detector.begin_action(2, hover(), None);
        tick(&mut app, &mut detector, 2, &[]);
        // The next action cuts the window short at the last frame
        // observed.
        detector.begin_action(3, hover(), None);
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
        let fc = fingerprint(&mut b, &[], 42);
        assert_ne!(fb, fc, "a spawn must change the fingerprint");
        assert_eq!(
            fc.changed_since(&fb),
            ReactionBits::DIGEST
                .union(ReactionBits::SPAWN)
                .union(ReactionBits::LOOK),
            "a posed spawn flips exactly the digest, spawn and look parts"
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
            ReactionBits::LOOK,
            ReactionBits::GAMEPAD,
        ];
        let all = parts
            .iter()
            .fold(ReactionBits::default(), |a, b| a.union(*b));
        assert_eq!(all, ReactionBits(255), "eight parts, eight bits");
        for part in parts {
            assert!(all.contains(part));
            assert!(!part.is_empty());
        }
        assert!(ReactionBits::default().is_empty());
        assert_eq!(all.without(ReactionBits::DIGEST).0, 255 & !4);
    }

    #[test]
    fn ui_names_strip_digits_and_keep_disabled_flags() {
        let targets = vec![
            ("Level 12".to_string(), false),
            ("Level 99".to_string(), false),
            ("Quit".to_string(), true),
        ];
        // Both counters read "Level " (digits stripped) and both stay,
        // so a target appearing beside an identical one still counts;
        // the disabled flag survives.
        assert_eq!(
            ui_names(&targets),
            vec![
                ("Level ".to_string(), false),
                ("Level ".to_string(), false),
                ("Quit".to_string(), true)
            ]
        );
    }

    #[test]
    fn a_window_in_a_still_world_closes_on_its_horizon() {
        // Nothing moves: no change ever arrives to close the window.
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, hover(), None);
        for frame in 1..=REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
            assert!(!detector.is_idle(), "still open at frame {frame}");
        }
        tick(&mut app, &mut detector, 1 + REACTION_FRAMES, &[]);
        assert!(detector.is_idle(), "closed on its last frame");
        let [record] = detector.records() else {
            panic!("one window, one record: {:?}", detector.records());
        };
        assert_eq!(record.end_frame, 1 + REACTION_FRAMES);
        assert!(!record.reacted());
    }

    #[test]
    fn a_one_off_change_does_not_mute_its_part() {
        // A single no-input spawn (the boot frame's, say) is not a
        // rhythm: a spawn inside a later action window still reacts.
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        app.world_mut().spawn(Name::new("boot"));
        for frame in 1..5 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(5, hover(), None);
        app.world_mut().spawn(Name::new("level_panel"));
        tick(&mut app, &mut detector, 5, &[]);
        detector.settle();
        let [record] = detector.records() else {
            panic!("one window, one record: {:?}", detector.records());
        };
        assert!(
            record.novel.contains(ReactionBits::SPAWN),
            "one earlier spawn must not absorb this one: {record:?}"
        );
    }

    #[test]
    fn a_transition_flips_the_states_part_on_its_frame_only() {
        let mut world = World::new();
        let idle = fingerprint(&mut world, &[], 1);
        let entered = fingerprint(&mut world, &["OnEnter(Menu)".to_string()], 1);
        let after = fingerprint(&mut world, &[], 1);
        assert_eq!(entered.changed_since(&idle), ReactionBits::STATES);
        assert!(
            after.changed_since(&entered).is_empty(),
            "the frame after a transition is not another transition"
        );
        let again = fingerprint(&mut world, &["OnEnter(Menu)".to_string()], 1);
        assert_eq!(
            again.changed_since(&entered),
            ReactionBits::STATES,
            "back-to-back transitions each count"
        );
    }

    #[cfg(any(feature = "takeover", feature = "render"))]
    #[test]
    fn a_camera_zoom_flips_the_camera_part() {
        use bevy_camera::{Camera, OrthographicProjection, Projection};
        use bevy_transform::prelude::GlobalTransform;
        let mut world = World::new();
        let camera = world
            .spawn((
                Camera::default(),
                GlobalTransform::default(),
                Projection::Orthographic(OrthographicProjection::default_2d()),
            ))
            .id();
        let before = fingerprint(&mut world, &[], 1);
        let mut projection = world.get_mut::<Projection>(camera).expect("spawned above");
        let Projection::Orthographic(ortho) = &mut *projection else {
            panic!("spawned orthographic");
        };
        ortho.scale *= 2.0;
        let zoomed = fingerprint(&mut world, &[], 1);
        assert_eq!(zoomed.changed_since(&before), ReactionBits::CAMERA);
    }

    /// Two idle-animation baseline frames, then the detector is ready.
    fn animated() -> (App, ReactionDetector) {
        let mut app = fired_app();
        app.world_mut().spawn(Transform::default());
        let mut detector = ReactionDetector::default();
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        (app, detector)
    }

    #[test]
    fn a_long_hold_keeps_its_window_open_and_out_of_the_baseline() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        let hold = Action::Keys {
            keys: vec!["KeyD".into()],
            hold: 60,
        };
        detector.begin_action(1, hold, None);
        // The held key moves something every frame of the hold.
        for frame in 1..=60 {
            app.world_mut().spawn(Name::new("step"));
            tick(&mut app, &mut detector, frame, &[]);
            assert!(!detector.is_idle(), "the hold is still running at {frame}");
        }
        assert!(
            detector.baseline.is_empty(),
            "frames with input held never teach the baseline"
        );
        detector.settle();
        assert!(detector.records()[0].novel.contains(ReactionBits::SPAWN));
    }

    #[test]
    fn an_action_that_did_not_run_opens_no_window() {
        let (mut app, mut detector) = animated();
        let bad = Action::Keys {
            keys: vec!["NotAKey".into()],
            hold: 1,
        };
        detector.begin_action(4, bad, Some("unknown key 'NotAKey'".into()));
        assert!(detector.is_idle(), "nothing ran, nothing to watch");
        app.world_mut().spawn(Name::new("splash_gone"));
        tick(&mut app, &mut detector, 4, &["OnEnter(Menu)"]);
        let [record] = detector.records() else {
            panic!("one record: {:?}", detector.records());
        };
        assert!(!record.reacted(), "a change on its own is not its reaction");
        assert_eq!((record.frame, record.end_frame), (4, 4));
        assert!(!detector.ever_reacted());
    }

    #[test]
    fn actions_begun_on_one_frame_keep_well_formed_records() {
        let (mut app, mut detector) = animated();
        detector.begin_action(4, hover(), None);
        detector.begin_action(4, hover(), None);
        tick(&mut app, &mut detector, 4, &[]);
        detector.settle();
        let [first, second] = detector.records() else {
            panic!("two records: {:?}", detector.records());
        };
        assert_eq!((first.frame, first.end_frame), (4, 4));
        assert_eq!((second.frame, second.end_frame), (4, 4));
        assert!(detector.record_for(4).is_some());
    }

    #[cfg(any(feature = "takeover", feature = "render"))]
    #[test]
    fn a_harness_probe_camera_is_not_a_camera_change() {
        use bevy_camera::Camera;
        use bevy_transform::prelude::GlobalTransform;
        let mut world = World::new();
        world.spawn((Camera::default(), GlobalTransform::default()));
        let before = fingerprint(&mut world, &[], 1);
        world.spawn((
            Camera::default(),
            GlobalTransform::default(),
            crate::injected::HarnessInjected,
        ));
        let after = fingerprint(&mut world, &[], 1);
        assert!(
            !after.changed_since(&before).contains(ReactionBits::CAMERA),
            "a capture rig's clone camera is harness bookkeeping"
        );
    }

    #[test]
    fn an_actions_lasting_effect_does_not_teach_the_baseline() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, hover(), None);
        // The action starts a slide-in that outlasts its window.
        for frame in 1..=30 {
            app.world_mut().spawn(Name::new("slide"));
            tick(&mut app, &mut detector, frame, &[]);
        }
        // Then the world is still a while, and the next action spawns.
        for frame in 31..40 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(40, hover(), None);
        app.world_mut().spawn(Name::new("inventory"));
        tick(&mut app, &mut detector, 40, &[]);
        detector.settle();
        let [first, second] = detector.records() else {
            panic!("two records: {:?}", detector.records());
        };
        assert!(first.reacted());
        assert!(
            second.novel.contains(ReactionBits::SPAWN),
            "the first action's slide-in must not mute the second: {second:?}"
        );
    }

    #[test]
    fn skipped_frames_credit_the_window_they_span() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, hover(), None);
        tick(&mut app, &mut detector, 1, &[]);
        // The next observation comes after the window's end; the
        // action's spawn happened in between.
        app.world_mut().spawn(Name::new("late"));
        tick(&mut app, &mut detector, 20, &[]);
        assert!(detector.is_idle());
        let [record] = detector.records() else {
            panic!("one record: {:?}", detector.records());
        };
        assert!(record.novel.contains(ReactionBits::SPAWN), "{record:?}");
        assert!(detector.baseline.is_empty(), "the diff was the action's");
    }

    #[test]
    fn a_reset_starts_the_next_episode_over() {
        let (mut app, mut detector) = animated();
        assert!(!detector.self_changing(4).is_empty());
        detector.reset();
        assert!(detector.self_changing(4).is_empty(), "the old rhythms go");
        // The new episode's world differs; its first frame only seeds.
        app.world_mut().spawn(Name::new("menu"));
        detector.begin_action(4, hover(), None);
        tick(&mut app, &mut detector, 4, &[]);
        tick(&mut app, &mut detector, 5, &[]);
        detector.settle();
        assert!(
            !detector.records()[0].novel.contains(ReactionBits::SPAWN),
            "the episode switch is not the action's: {:?}",
            detector.records()
        );
    }

    #[test]
    fn idle_animation_keeps_teaching_the_baseline_between_actions() {
        // Actions with short gaps for longer than the horizon: the
        // animation the baseline explained is never held out of it.
        let (mut app, mut detector) = animated();
        let mut frame = 4;
        while frame < 2 * BASELINE_HORIZON {
            detector.begin_action(frame, hover(), None);
            for f in frame..frame + 1 + REACTION_FRAMES + 5 {
                tick(&mut app, &mut detector, f, &[]);
            }
            frame += 1 + REACTION_FRAMES + 5;
        }
        assert!(detector.settling.iter().all(Option::is_none));
        assert!(
            !detector.ever_reacted(),
            "idle animation never reads as a reaction: {:?}",
            detector.reacted_actions().next()
        );
    }

    #[test]
    fn an_earlier_actions_part_keeps_settling_past_a_later_window() {
        let mut app = App::new();
        let mover = app.world_mut().spawn(Transform::default()).id();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        // A spawns, and its spawns linger past its window...
        detector.begin_action(1, hover(), None);
        tick(&mut app, &mut detector, 1, &[]);
        app.world_mut().spawn(Name::new("slide"));
        tick(&mut app, &mut detector, 2, &[]);
        // ...while B only moves something.
        detector.begin_action(3, hover(), None);
        app.world_mut()
            .get_mut::<Transform>(mover)
            .expect("spawned")
            .translation
            .x += 1.0;
        for frame in 3..=3 + REACTION_FRAMES {
            app.world_mut().spawn(Name::new("slide"));
            tick(&mut app, &mut detector, frame, &[]);
        }
        let spawn = ReactionBits::parts()
            .find(|(_, part)| *part == ReactionBits::SPAWN)
            .map(|(i, _)| i)
            .expect("a part");
        assert!(
            detector.settling[spawn].is_some(),
            "B's window must not end A's settling: {:?}",
            detector.settling
        );
        for frame in 14..20 {
            app.world_mut().spawn(Name::new("slide"));
            tick(&mut app, &mut detector, frame, &[]);
        }
        assert!(
            !detector.self_changing(20).contains(ReactionBits::SPAWN),
            "A's lingering spawns are not the world's rhythm"
        );
    }

    #[test]
    fn a_window_longer_than_the_horizon_keeps_its_baseline() {
        let (mut app, mut detector) = animated();
        let frames = BASELINE_HORIZON as u32 + 300;
        let hold = Action::Keys {
            keys: vec!["KeyD".into()],
            hold: frames,
        };
        detector.begin_action(4, hold, None);
        for frame in 4..4 + u64::from(frames) + REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.settle();
        assert!(
            !detector.records()[0].reacted(),
            "idle animation late in a long wait is still idle: {:?}",
            detector.records()
        );
    }

    #[test]
    fn frames_before_an_actions_start_are_not_its_own() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(5, hover(), None);
        app.world_mut().spawn(Name::new("splash_gone"));
        tick(&mut app, &mut detector, 2, &[]);
        for frame in 3..=5 + REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
        }
        let [record] = detector.records() else {
            panic!("one record: {:?}", detector.records());
        };
        assert!(
            !record.reacted(),
            "frame 2 came before the input: {record:?}"
        );
        assert_eq!(detector.baseline.len(), 1, "it was a no-input frame");
    }

    #[test]
    fn an_action_that_did_not_run_leaves_the_window_in_flight_open() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, hover(), None);
        tick(&mut app, &mut detector, 1, &[]);
        detector.begin_action(2, Action::Wait { frames: 0 }, Some("bad".into()));
        app.world_mut().spawn(Name::new("menu"));
        tick(&mut app, &mut detector, 3, &[]);
        detector.settle();
        let [failed, first] = detector.records() else {
            panic!("two records: {:?}", detector.records());
        };
        assert!(failed.error.is_some() && !failed.reacted());
        assert!(
            detector.record_for(2).is_some_and(|r| r.frame == 1),
            "the failed action is never what was being tried"
        );
        assert_eq!(first.frame, 1);
        assert!(
            first.reacted(),
            "the menu was the first action's: {first:?}"
        );
    }

    #[test]
    fn a_one_off_spilling_into_the_next_frame_is_not_a_rhythm() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        for frame in 1..=2 {
            app.world_mut().spawn(Name::new("menu_button"));
            tick(&mut app, &mut detector, frame, &[]);
        }
        tick(&mut app, &mut detector, 3, &[]);
        assert!(detector.self_changing(4).is_empty());
        // A rhythm: two separate runs, or one long run.
        for frame in [5, 6, 7] {
            app.world_mut().spawn(Name::new("tick"));
            tick(&mut app, &mut detector, frame, &[]);
        }
        assert!(detector.self_changing(8).contains(ReactionBits::SPAWN));
    }

    #[test]
    fn pressing_the_virtual_pad_alone_is_not_a_gamepad_reaction() {
        use bevy_input::gamepad::{Gamepad, GamepadButton};
        let mut app = App::new();
        app.init_resource::<Fire>();
        app.add_systems(bevy_app::Update, fire);
        app.world_mut().spawn(Transform::default());
        let pad = app
            .world_mut()
            .spawn((Gamepad::default(), super::super::deliver::VirtualPad))
            .id();
        let mut detector = ReactionDetector::default();
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(
            4,
            Action::PadButton {
                button: "south".into(),
                hold: 1,
            },
            None,
        );
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .expect("pad")
            .digital_mut()
            .press(GamepadButton::South);
        tick(&mut app, &mut detector, 4, &[]);
        for frame in 5..=5 + REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
        }
        let [record] = detector.records() else {
            panic!("one window: {:?}", detector.records());
        };
        assert!(
            !record.reacted(),
            "the harness-driven virtual pad is not the game reacting: {record:?}"
        );
        assert!(
            !record.changed.contains(ReactionBits::GAMEPAD),
            "the virtual pad is outside the gamepad fingerprint: {record:?}"
        );
    }

    #[test]
    fn a_game_owned_pad_press_is_a_novel_gamepad_reaction() {
        use bevy_input::gamepad::{Gamepad, GamepadButton};
        let mut app = App::new();
        app.init_resource::<Fire>();
        app.add_systems(bevy_app::Update, fire);
        app.world_mut().spawn(Transform::default());
        // A game-owned pad: no VirtualPad marker.
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        let mut detector = ReactionDetector::default();
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(
            4,
            Action::PadButton {
                button: "south".into(),
                hold: 1,
            },
            None,
        );
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .expect("pad")
            .digital_mut()
            .press(GamepadButton::South);
        tick(&mut app, &mut detector, 4, &[]);
        for frame in 5..=5 + REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
        }
        let [record] = detector.records() else {
            panic!("one window: {:?}", detector.records());
        };
        assert!(record.reacted(), "gamepad press is a reaction: {record:?}");
        assert!(
            record.novel.contains(ReactionBits::GAMEPAD),
            "the gamepad part is novel: {:?}",
            record.novel
        );
    }

    #[test]
    fn a_game_reaction_triggered_by_the_virtual_pad_still_registers() {
        use bevy_input::gamepad::{Gamepad, GamepadButton};
        let mut app = App::new();
        app.init_resource::<Fire>();
        app.add_systems(bevy_app::Update, fire);
        app.world_mut().spawn(Transform::default());
        let pad = app
            .world_mut()
            .spawn((Gamepad::default(), super::super::deliver::VirtualPad))
            .id();
        let mut detector = ReactionDetector::default();
        for frame in 0..4 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(
            4,
            Action::PadButton {
                button: "south".into(),
                hold: 1,
            },
            None,
        );
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .expect("pad")
            .digital_mut()
            .press(GamepadButton::South);
        // The game observes the pad and reacts with observable world state.
        app.world_mut().resource_mut::<Fire>().0 = true;
        tick(&mut app, &mut detector, 4, &[]);
        for frame in 5..=5 + REACTION_FRAMES {
            tick(&mut app, &mut detector, frame, &[]);
        }
        let [record] = detector.records() else {
            panic!("one window: {:?}", detector.records());
        };
        assert!(
            record.reacted(),
            "the world change is a reaction: {record:?}"
        );
        assert!(
            !record.novel.contains(ReactionBits::GAMEPAD),
            "the gamepad bit stays quiet: {:?}",
            record.novel
        );
        assert!(
            record.novel.contains(ReactionBits::SPAWN),
            "the game's spawn registers: {:?}",
            record.novel
        );
    }

    #[test]
    fn layout_bookkeeping_and_the_virtual_pad_are_not_changes() {
        #[derive(bevy_ecs::component::Component)]
        struct Hovered;
        let mut world = World::new();
        let node = world.spawn(Transform::default()).id();
        let before = fingerprint(&mut world, &[], 1);
        // A new archetype (picking's hover component, say) and the
        // delivery's virtual pad.
        world.entity_mut(node).insert(Hovered);
        world.spawn(super::super::deliver::VirtualPad);
        let after = fingerprint(&mut world, &[], 1);
        assert!(
            after.changed_since(&before).is_empty(),
            "{:?}",
            after.changed_since(&before)
        );
    }

    #[test]
    fn a_wait_is_no_input() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, Action::Wait { frames: 30 }, None);
        assert!(detector.is_idle(), "a wait opens no window");
        app.world_mut().spawn(Name::new("timer"));
        tick(&mut app, &mut detector, 10, &[]);
        assert!(!detector.ever_reacted());
        assert_eq!(detector.baseline.len(), 1, "its frames teach the baseline");
    }

    #[test]
    fn a_later_window_does_not_take_an_earlier_actions_settling_part() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        detector.begin_action(1, hover(), None);
        // A's effect: a spawn every other frame, outlasting its window
        // and running into B's.
        for frame in 1..=30 {
            if frame % 2 == 0 {
                app.world_mut().spawn(Name::new("slide"));
            }
            if frame == 15 {
                detector.begin_action(15, hover(), None);
            }
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.settle();
        let [first, second] = detector.records() else {
            panic!("two records: {:?}", detector.records());
        };
        assert!(first.novel.contains(ReactionBits::SPAWN));
        assert!(
            !second.reacted(),
            "A's alternate-frame slide-in is not B's reaction: {second:?}"
        );
        assert!(
            !detector.self_changing(31).contains(ReactionBits::SPAWN),
            "nor the world's rhythm"
        );
    }

    #[test]
    fn rotation_visibility_and_text_are_look_changes() {
        let mut world = World::new();
        let player = world.spawn(Transform::default()).id();
        let before = fingerprint(&mut world, &[], 1);
        world
            .get_mut::<Transform>(player)
            .expect("spawned")
            .rotate_z(1.0);
        let turned = fingerprint(&mut world, &[], 1);
        assert_eq!(turned.changed_since(&before), ReactionBits::LOOK);
        #[cfg(feature = "takeover")]
        {
            use bevy_camera::visibility::Visibility;
            let panel = world
                .spawn((
                    Visibility::Hidden,
                    bevy::ui::widget::Text("Paused 3".into()),
                ))
                .id();
            let hidden = fingerprint(&mut world, &[], 1);
            *world.get_mut::<Visibility>(panel).expect("spawned") = Visibility::Visible;
            let shown = fingerprint(&mut world, &[], 1);
            assert_eq!(shown.changed_since(&hidden), ReactionBits::LOOK);
            world
                .get_mut::<bevy::ui::widget::Text>(panel)
                .expect("spawned")
                .0 = "Paused 12".into();
            let ticked = fingerprint(&mut world, &[], 1);
            assert!(
                ticked.changed_since(&shown).is_empty(),
                "a counter in a label is not a change"
            );
            world
                .get_mut::<bevy::ui::widget::Text>(panel)
                .expect("spawned")
                .0 = "Go".into();
            let relabelled = fingerprint(&mut world, &[], 1);
            assert_eq!(relabelled.changed_since(&shown), ReactionBits::LOOK);
        }
    }

    #[test]
    fn a_one_off_reaction_does_not_mask_the_next_actions() {
        let mut app = App::new();
        let mut detector = ReactionDetector::default();
        tick(&mut app, &mut detector, 0, &[]);
        // A spawns once, on its first frame.
        detector.begin_action(1, hover(), None);
        app.world_mut().spawn(Name::new("panel"));
        tick(&mut app, &mut detector, 1, &[]);
        // B, right after (cut short), spawns too.
        detector.begin_action(2, hover(), None);
        app.world_mut().spawn(Name::new("panel"));
        tick(&mut app, &mut detector, 2, &[]);
        // C, right after B's window closed, spawns too.
        for frame in 3..=12 {
            tick(&mut app, &mut detector, frame, &[]);
        }
        detector.begin_action(13, hover(), None);
        app.world_mut().spawn(Name::new("inventory"));
        tick(&mut app, &mut detector, 13, &[]);
        detector.settle();
        for record in detector.records() {
            assert!(
                record.novel.contains(ReactionBits::SPAWN),
                "every press spawned: {record:?}"
            );
        }
        assert_eq!(detector.records().len(), 3);
    }

    #[test]
    fn a_harness_resource_is_not_a_spawn() {
        #[derive(Resource)]
        struct Queue;
        let mut world = World::new();
        world.spawn(Name::new("player"));
        let before = fingerprint(&mut world, &[], 1);
        world.insert_resource(Queue);
        let after = fingerprint(&mut world, &[], 1);
        assert!(
            !after.changed_since(&before).contains(ReactionBits::SPAWN),
            "a resource entity is not a game spawn"
        );
    }
}
