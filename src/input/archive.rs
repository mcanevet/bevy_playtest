//! Coarse place archive: place signatures recorded during an explorer run,
//! each mapped to the concrete action sequence that first reached it.
//!
//! The place signature is deliberately coarse and heuristic: settled state
//! configuration + `ActionSurface::screen` + content digest quantized to a
//! 32-unit grid (all numeric content, including reflected floats and
//! integers, is coarsened by the same cell) + the non-engine resources
//! written in the fixed observation window after the most recent explorer
//! action. That per-action resource-change set catches settings held in plain
//! `#[derive(Resource)]` types (no `Reflect`) whose values are invisible to
//! the reflected digest, so "setting changed" is a distinct place even when
//! its small integer or enum value stays in one digest cell. It is tied to
//! the action sequence, not to elapsed frames: replay leaves the same
//! post-action window before pushing the next archived action, and any
//! resource observed changing outside an action response window after at least
//! one action was emitted is classified autonomous (timers, animations) and
//! filtered out of the latched set; startup/warm-up writes before any action
//! are not evidence of autonomy. The archive carries that known-autonomous set
//! into fresh replay episodes, so live exploration and replay agree from frame
//! 0 at the same action-sequence place. Action-driven resources that change
//! only inside windows stay included regardless of how regularly the actions
//! are spaced. State
//! configuration prefers reflected `State<S>` resources and otherwise falls
//! back to parsed schedule labels (single-machine common case; concurrent
//! state machines with identical variant names or machines with only `OnExit`
//! schedules can collapse). A game incrementing a counter every frame still
//! crosses a bucket every 32 cells/units — accepted coarse behavior.
//! Limitations: an unreflected resource whose action-triggered write lands
//! later than the post-action window is both missed by this component and
//! mistaken for an autonomous resource; an autonomous resource that has so
//! far changed only inside action windows (for example a one-shot timer
//! coinciding with one) is indistinguishable from a responsive one until it
//! also changes outside a window. Once a post-action outside-window change is
//! seen, all occurrences (past and future) are excluded, already-archived
//! entries are re-keyed without the resource (collisions merge earliest first
//! reach, shortest action sequence, visited/explored OR and reconciled replay
//! outcome; old keys resolve through aliases so active replay targets keep
//! pointing at the merged entry), and the set is shared with later replay
//! episodes.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::change_detection::Tick;

use super::action::Action;
use super::deliver::ActionRecord;
use crate::digest::{fnv_hasher, hash_u64, hash_usize, resource_is_excluded};

#[cfg(feature = "snapshot")]
type SnapshotSlot = crate::snapshot::WorldSnapshot;
#[cfg(not(feature = "snapshot"))]
type SnapshotSlot = ();

/// Maximum number of delivered actions in an archived sequence. Places
/// first reached with a longer sequence are not archived.
pub(crate) const MAX_ARCHIVE_SEQUENCE_LEN: usize = 256;

/// Hash key identifying a place: state configuration + screen + bucketed
/// content digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PlaceKey(u64);

impl PlaceKey {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "test helper; live keys use from_parts")
    )]
    pub(crate) fn new(state_config_hash: u64, screen: u64, digest: u64) -> Self {
        Self::from_parts(state_config_hash, screen, digest, 0)
    }

    fn from_parts(
        state_config_hash: u64,
        screen: u64,
        content_digest: u64,
        resource_hash: u64,
    ) -> Self {
        let mut h = fnv_hasher();
        h = hash_u64(h, state_config_hash);
        h = hash_u64(h, screen);
        h = hash_u64(h, content_digest);
        h = hash_u64(h, resource_hash);
        Self(h)
    }
}

fn hash_resources(resources: &BTreeSet<String>) -> u64 {
    let mut h = fnv_hasher();
    h = hash_usize(h, resources.len());
    for name in resources {
        h = hash_usize(h, name.len());
        for b in name.bytes() {
            h = hash_u64(h, b as u64);
        }
    }
    h
}

/// The place-key ingredients kept so an entry can be re-keyed when a
/// resource later turns out to be autonomous and must leave every key.
#[derive(Clone, Debug)]
struct PlaceParts {
    state_config_hash: u64,
    screen: u64,
    content_digest: u64,
    resources: BTreeSet<String>,
}

impl PlaceParts {
    fn key(&self) -> PlaceKey {
        PlaceKey::from_parts(
            self.state_config_hash,
            self.screen,
            self.content_digest,
            hash_resources(&self.resources),
        )
    }
}

/// A place key plus the ingredients needed to re-key it when an
/// autonomous resource is discovered later.
#[derive(Clone, Debug)]
pub(crate) struct PlaceIdentity {
    pub(crate) key: PlaceKey,
    parts: PlaceParts,
}

impl PlaceIdentity {
    /// The state/screen/content place key without the action-scoped
    /// resource-change component: the world state a replay confirmation
    /// compares (a timed transition changes state/screen/digest even
    /// when an action window happened to latch an unrelated resource).
    pub(crate) fn state_key(&self) -> PlaceKey {
        PlaceKey::from_parts(
            self.parts.state_config_hash,
            self.parts.screen,
            self.parts.content_digest,
            0,
        )
    }
}

#[cfg(test)]
impl PlaceIdentity {
    /// Test-only view of the policy-state ingredients (archive
    /// signature minus the action-scoped resource set).
    pub(crate) fn policy_state_parts_for_test(&self) -> (u64, u64, u64) {
        (
            self.parts.state_config_hash,
            self.parts.screen,
            self.parts.content_digest,
        )
    }
}

/// Tracks the current state configuration from the driver's `ran_states`
/// schedule labels.
#[derive(Default)]
pub(crate) struct StateConfigTracker {
    labels: BTreeSet<String>,
}

impl StateConfigTracker {
    pub(crate) fn apply_labels(&mut self, labels: &[String]) {
        for label in labels {
            self.apply_label(label);
        }
    }

    pub(crate) fn apply_label(&mut self, label: &str) {
        if let Some(inner) = label
            .strip_prefix("OnEnter(")
            .and_then(|s| s.strip_suffix(')'))
        {
            // Schedule labels carry no state-machine identity; in the
            // fallback path, entering a state replaces the active set so a
            // state without an OnExit schedule cannot linger stale.
            self.labels.clear();
            self.labels.insert(inner.to_string());
        } else if let Some(inner) = label
            .strip_prefix("OnExit(")
            .and_then(|s| s.strip_suffix(')'))
        {
            self.labels.remove(inner);
        } else if let Some(rest) = label.strip_prefix("OnTransition { exited: ") {
            if let Some((exited, entered)) = rest
                .strip_suffix(" }")
                .and_then(|s| s.split_once(", entered: "))
            {
                self.labels.remove(exited);
                self.labels.insert(entered.to_string());
            } else {
                self.labels.insert(label.to_string());
            }
        } else {
            self.labels.insert(label.to_string());
        }
    }

    #[cfg(test)]
    pub(crate) fn labels(&self) -> &BTreeSet<String> {
        &self.labels
    }

    /// Fold the current label set into a deterministic state-config hash.
    pub(crate) fn hash(&self) -> u64 {
        let mut h = fnv_hasher();
        h = hash_usize(h, self.labels.len());
        for label in &self.labels {
            h = hash_usize(h, label.len());
            for b in label.bytes() {
                h = hash_u64(h, b as u64);
            }
        }
        h
    }
}

/// Replay outcome for one archived place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReplayOutcome {
    /// Not replayed yet.
    #[default]
    Pending,
    /// Replay episode started but has not resolved (landed or
    /// abandoned) — e.g. the shared budget ended mid-replay.
    Attempted,
    /// Replay matched the place and live exploration resumed from it.
    Landed,
    /// Replay timed out without matching the place. Never retried.
    Abandoned,
}

/// One archived place: the action sequence that first reached it and its
/// first frame.
pub(crate) struct ArchiveEntry {
    pub(crate) actions: Vec<Action>,
    pub(crate) first_frame: u64,
    pub(crate) visits: u64,
    parts: Option<PlaceParts>,
    /// True once at least one action was emitted while standing at this
    /// place. A first-reached place with no action emitted from it is
    /// under-explored (a replay frontier).
    pub(crate) explored: bool,
    /// Replay attempt outcome (see [`ReplayOutcome`]).
    pub(crate) replay: ReplayOutcome,
    /// Optional per-place snapshot for reflect-complete worlds (opt-in).
    #[cfg(feature = "snapshot")]
    pub(crate) snapshot: Option<crate::snapshot::WorldSnapshot>,
    /// Whether this entry's replay landed via snapshot restore (provenance).
    pub(crate) snapshot_used: bool,
}

/// How many observations after an action are attributed to it: the action
/// queue's own timeline plus the input-pipeline frames before the game reads
/// the event. Fixed in frames, so live and replay use the same window (and
/// replay waits it out before pushing the next archived action).
const ACTION_RESPONSE_OBSERVATIONS: u8 = 5;

/// Tracks which non-engine resources changed in the fixed observation
/// window after each explorer action. Observed changed ticks are compared by
/// value (not with a strict tick inequality), so the first post-action write
/// is never missed. A non-engine resource observed changing outside any
/// action response window is autonomous (a timer/animation) and excluded
/// from the latched set; the known-autonomous set is carried across replay
/// episodes so a fresh replay uses the same exclusions from frame 0.
#[derive(Default)]
pub(crate) struct ResourceChangeTracker {
    last_seen: BTreeMap<String, Tick>,
    latched: BTreeSet<String>,
    pending: BTreeSet<String>,
    remaining: u8,
    initialized: bool,
    emitted_action: bool,
    autonomous: BTreeSet<String>,
}

impl ResourceChangeTracker {
    fn with_autonomous(autonomous: BTreeSet<String>) -> Self {
        Self {
            autonomous,
            ..Default::default()
        }
    }

    /// Start the fixed post-action observation window. The previous action's
    /// latched set is replaced as the new action's writes are observed.
    fn mark_action(&mut self) {
        self.pending.clear();
        self.latched.clear();
        self.remaining = ACTION_RESPONSE_OBSERVATIONS;
        self.emitted_action = true;
    }

    fn window_open(&self) -> bool {
        self.remaining > 0
    }

    fn fingerprint(&mut self, world: &bevy_ecs::world::World) -> u64 {
        let mut snapshot = BTreeMap::new();
        for (id, info, _) in world.iter_resources() {
            let name = info.name().to_string();
            if resource_is_excluded(&name, &name) {
                continue;
            }
            let Some(ticks) = world.get_resource_change_ticks_by_id(id) else {
                continue;
            };
            snapshot.insert(name, ticks.changed);
        }
        self.observe(snapshot);
        self.hash()
    }

    fn observe(&mut self, snapshot: BTreeMap<String, Tick>) {
        let changed_now: Vec<String> = snapshot
            .iter()
            .filter(|(name, tick)| self.last_seen.get(*name) != Some(*tick))
            .map(|(name, _)| name.clone())
            .collect();
        self.last_seen = snapshot;
        if !self.initialized {
            self.initialized = true;
            self.remaining = 0;
            return;
        }
        if self.remaining > 0 {
            for name in changed_now {
                if !self.autonomous.contains(&name) {
                    self.pending.insert(name);
                }
            }
            self.latched = self.pending.clone();
            self.remaining -= 1;
        } else if self.emitted_action {
            // A change outside an action response window, after at least one
            // action was emitted, is autonomous. Startup/warm-up writes
            // before the first action are not evidence of autonomy.
            for name in changed_now {
                self.autonomous.insert(name);
            }
            self.pending.retain(|name| !self.autonomous.contains(name));
            self.latched.retain(|name| !self.autonomous.contains(name));
        }
    }

    fn hash(&self) -> u64 {
        hash_resources(&self.latched)
    }

    fn latched(&self) -> &BTreeSet<String> {
        &self.latched
    }
}

/// Per-episode place-signature state: state configuration and the
/// action-attributed resource-change set.
#[derive(Default)]
pub(crate) struct PlaceTracker {
    state_config: StateConfigTracker,
    resource_changes: ResourceChangeTracker,
}

impl PlaceTracker {
    pub(crate) fn with_autonomous(autonomous: BTreeSet<String>) -> Self {
        Self {
            state_config: StateConfigTracker::default(),
            resource_changes: ResourceChangeTracker::with_autonomous(autonomous),
        }
    }

    pub(crate) fn autonomous_resources(&self) -> &BTreeSet<String> {
        &self.resource_changes.autonomous
    }

    fn latched_resources(&self) -> &BTreeSet<String> {
        self.resource_changes.latched()
    }

    /// Record that an explorer action was emitted on this frame; the next
    /// observations attribute that window's resource writes to the action.
    pub(crate) fn mark_action(&mut self) {
        self.resource_changes.mark_action();
    }

    /// Whether an action's post-action observation window still has frames
    /// left. Replay waits it out before pushing the next archived action so
    /// delayed writes stay attributed to the action that caused them.
    pub(crate) fn action_response_pending(&self) -> bool {
        self.resource_changes.window_open()
    }
}

/// Settled state-configuration hash: reflected `State<S>` resources,
/// falling back to schedule labels. Shared by the archive place key and
/// the learned policy state adapter so both see the same state notion.
pub(crate) fn state_config_hash(
    world: &mut bevy_ecs::world::World,
    tracker: &mut PlaceTracker,
    ran_states: &[String],
) -> u64 {
    crate::digest::state_config_digest(world).unwrap_or_else(|| {
        tracker.state_config.apply_labels(ran_states);
        tracker.state_config.hash()
    })
}

/// Shared place-key recipe: settled state configuration (reflected
/// `State<S>` resources, falling back to schedule labels), screen key,
/// quantized content digest (32-unit grid), and the action-attributed
/// resource-change set. Used by both live recording and replay matching so
/// they cannot drift.
pub(crate) fn compute_place_key(
    world: &mut bevy_ecs::world::World,
    tracker: &mut PlaceTracker,
    ran_states: &[String],
    screen: u64,
) -> PlaceIdentity {
    let content_digest = crate::digest::compute_content_digest_quantized(world, 32.0);
    tracker.resource_changes.fingerprint(world);
    let state_config_hash = state_config_hash(world, tracker, ran_states);
    let parts = PlaceParts {
        state_config_hash,
        screen,
        content_digest,
        resources: tracker.latched_resources().clone(),
    };
    PlaceIdentity {
        key: parts.key(),
        parts,
    }
}

fn merge_replay_outcome(
    explored: bool,
    left: ReplayOutcome,
    right: ReplayOutcome,
) -> ReplayOutcome {
    if !explored && (left == ReplayOutcome::Pending || right == ReplayOutcome::Pending) {
        return ReplayOutcome::Pending;
    }
    fn rank(outcome: ReplayOutcome) -> u8 {
        match outcome {
            ReplayOutcome::Landed => 3,
            ReplayOutcome::Attempted => 2,
            ReplayOutcome::Pending => 1,
            ReplayOutcome::Abandoned => 0,
        }
    }
    if rank(left) >= rank(right) {
        left
    } else {
        right
    }
}

fn merge_entry(existing: &mut ArchiveEntry, incoming: ArchiveEntry) {
    let existing_order = (existing.actions.len(), existing.first_frame);
    let incoming_order = (incoming.actions.len(), incoming.first_frame);
    existing.first_frame = existing.first_frame.min(incoming.first_frame);
    if incoming_order < existing_order {
        existing.actions = incoming.actions;
    }
    existing.visits = existing.visits.saturating_add(incoming.visits);
    existing.explored |= incoming.explored;
    existing.parts = existing.parts.take().or(incoming.parts);
    #[cfg(feature = "snapshot")]
    if existing.snapshot.is_none() {
        existing.snapshot = incoming.snapshot;
    }
    existing.replay = merge_replay_outcome(existing.explored, existing.replay, incoming.replay);
    existing.snapshot_used |= incoming.snapshot_used;
}

/// Place archive for one explorer run.
#[derive(Default)]
pub(crate) struct Archive {
    entries: BTreeMap<PlaceKey, ArchiveEntry>,
    seen: BTreeSet<PlaceKey>,
    dropped_too_long: usize,
    autonomous_resources: BTreeSet<String>,
    key_aliases: BTreeMap<PlaceKey, PlaceKey>,
    #[cfg(feature = "snapshot")]
    snapshot_fallbacks: usize,
}

impl Archive {
    /// Resources observed changing outside an action response window in any
    /// episode of this run; replay episodes start with these excluded.
    pub(crate) fn autonomous_resources(&self) -> &BTreeSet<String> {
        &self.autonomous_resources
    }

    pub(crate) fn note_autonomous_resources(
        &mut self,
        names: &BTreeSet<String>,
    ) -> BTreeMap<PlaceKey, PlaceKey> {
        let mut newly = BTreeSet::new();
        for name in names {
            if self.autonomous_resources.insert(name.clone()) {
                newly.insert(name.clone());
            }
        }
        if newly.is_empty() {
            return BTreeMap::new();
        }
        let stale: Vec<PlaceKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry
                    .parts
                    .as_ref()
                    .is_some_and(|parts| parts.resources.iter().any(|r| newly.contains(r)))
            })
            .map(|(key, _)| *key)
            .collect();
        let mut remap = BTreeMap::new();
        for old_key in stale {
            let Some(mut entry) = self.entries.remove(&old_key) else {
                continue;
            };
            self.seen.remove(&old_key);
            let new_key = if let Some(parts) = entry.parts.as_mut() {
                parts
                    .resources
                    .retain(|resource| !self.autonomous_resources.contains(resource));
                parts.key()
            } else {
                old_key
            };
            if new_key != old_key {
                self.key_aliases.insert(old_key, new_key);
            }
            remap.insert(old_key, new_key);
            if let Some(existing) = self.entries.get_mut(&new_key) {
                merge_entry(existing, entry);
                self.seen.insert(new_key);
            } else {
                self.seen.insert(new_key);
                self.entries.insert(new_key, entry);
            }
        }
        remap
    }

    fn resolve_key(&self, mut key: PlaceKey) -> PlaceKey {
        for _ in 0..self.key_aliases.len().saturating_add(1) {
            let Some(next) = self.key_aliases.get(&key) else {
                break;
            };
            if *next == key {
                break;
            }
            key = *next;
        }
        key
    }

    /// Record a place observed on `frame` with the current delivered action
    /// log. First reach wins; places needing more than
    /// [`MAX_ARCHIVE_SEQUENCE_LEN`] delivered actions are counted dropped.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "test helper; live recording passes the identity")
    )]
    pub(crate) fn record(&mut self, key: PlaceKey, frame: u64, log: &[ActionRecord]) -> bool {
        self.record_entry(key, None, frame, log, None)
    }

    pub(crate) fn record_identity(
        &mut self,
        identity: PlaceIdentity,
        frame: u64,
        log: &[ActionRecord],
    ) -> bool {
        self.record_entry(identity.key, Some(identity.parts), frame, log, None)
    }

    /// Like [`Self::record_identity`], but invokes `capture_snapshot` only
    /// when this is a first-reach place that will actually be inserted. The
    /// closure returns `None` when the world is not reflect-complete (or the
    /// feature is disabled), which is an honest input-replay fallback.
    #[cfg(feature = "snapshot")]
    pub(crate) fn record_identity_with_snapshot(
        &mut self,
        identity: PlaceIdentity,
        frame: u64,
        log: &[ActionRecord],
        capture_snapshot: impl FnOnce() -> Option<SnapshotSlot>,
    ) -> bool {
        self.record_entry_with_capture(
            identity.key,
            Some(identity.parts),
            frame,
            log,
            Some(capture_snapshot),
        )
    }

    fn record_entry(
        &mut self,
        key: PlaceKey,
        parts: Option<PlaceParts>,
        frame: u64,
        log: &[ActionRecord],
        snapshot: Option<SnapshotSlot>,
    ) -> bool {
        self.record_entry_with_capture(key, parts, frame, log, snapshot.map(|s| move || Some(s)))
    }

    fn record_entry_with_capture(
        &mut self,
        key: PlaceKey,
        parts: Option<PlaceParts>,
        frame: u64,
        log: &[ActionRecord],
        capture_snapshot: Option<impl FnOnce() -> Option<SnapshotSlot>>,
    ) -> bool {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.visits += 1;
            return false;
        }
        if !self.seen.insert(key) {
            // First reach was dropped for length; still count later frames
            // as visits to the same seen place without recounting.
            return false;
        }
        // Actions starting on the observation frame cannot have caused this
        // place: delivery lands in the next frame's PreUpdate.
        let delivered = || log.iter().filter(|r| r.error.is_none() && r.frame < frame);
        let count = delivered().count();
        if count > MAX_ARCHIVE_SEQUENCE_LEN {
            self.dropped_too_long += 1;
            return false;
        }
        let actions = delivered().map(|r| r.action.clone()).collect();
        #[cfg(feature = "snapshot")]
        let snapshot = capture_snapshot.and_then(|capture| capture());
        #[cfg(not(feature = "snapshot"))]
        let _ = capture_snapshot;
        self.entries.insert(
            key,
            ArchiveEntry {
                actions,
                first_frame: frame,
                visits: 1,
                parts,
                explored: false,
                replay: ReplayOutcome::Pending,
                #[cfg(feature = "snapshot")]
                snapshot,
                snapshot_used: false,
            },
        );
        true
    }

    /// Actions of an archived place (for explicit input-replay fallback).
    #[cfg(feature = "snapshot")]
    pub(crate) fn actions_for(&self, key: PlaceKey) -> Option<Vec<Action>> {
        self.entries
            .get(&self.resolve_key(key))
            .map(|entry| entry.actions.clone())
    }

    /// Take the archived snapshot for `key`, if the snapshot feature is on
    /// and capture succeeded for that place. Taking consumes it: a failed
    /// restore must fall back to input replay, not retry the snapshot.
    #[cfg(feature = "snapshot")]
    pub(crate) fn take_snapshot(
        &mut self,
        key: PlaceKey,
    ) -> Option<crate::snapshot::WorldSnapshot> {
        let key = self.resolve_key(key);
        self.entries
            .get_mut(&key)
            .and_then(|entry| entry.snapshot.take())
    }

    /// Record that an opt-in snapshot replay could not be used (capture
    /// unavailable or restore verification failed) and input replay ran.
    #[cfg(feature = "snapshot")]
    pub(crate) fn note_snapshot_fallback(&mut self) {
        self.snapshot_fallbacks += 1;
    }

    /// Mark a place as explored from (an action was emitted while
    /// standing there).
    pub(crate) fn mark_explored(&mut self, key: PlaceKey) {
        let key = self.resolve_key(key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.explored = true;
        }
    }

    /// Mark a replay attempt as started (in progress).
    pub(crate) fn mark_replay_attempted(&mut self, key: PlaceKey) {
        let key = self.resolve_key(key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.replay = ReplayOutcome::Attempted;
        }
    }

    /// Mark a replay attempt as landed.
    pub(crate) fn mark_replay_landed(&mut self, key: PlaceKey) {
        let key = self.resolve_key(key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.replay = ReplayOutcome::Landed;
        }
    }

    /// Mark a landed replay as having used snapshot restore (provenance).
    #[cfg(feature = "snapshot")]
    pub(crate) fn mark_snapshot_used(&mut self, key: PlaceKey) {
        let key = self.resolve_key(key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.snapshot_used = true;
        }
    }

    /// Mark a replay attempt as abandoned (never retried).
    pub(crate) fn mark_replay_abandoned(&mut self, key: PlaceKey) {
        let key = self.resolve_key(key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.replay = ReplayOutcome::Abandoned;
        }
    }

    /// The under-explored frontier entry: not explored from, no replay
    /// attempted yet. Chosen by shortest action sequence, then fewest
    /// visits, then lowest place key for determinism.
    pub(crate) fn next_frontier(&self) -> Option<(PlaceKey, Vec<Action>)> {
        self.entries
            .iter()
            .filter(|(_, e)| !e.explored && e.replay == ReplayOutcome::Pending)
            .min_by(|(ka, a), (kb, b)| {
                (a.actions.len(), a.visits, **ka).cmp(&(b.actions.len(), b.visits, **kb))
            })
            .map(|(k, e)| (*k, e.actions.clone()))
    }

    /// Whether an under-explored replay frontier exists.
    pub(crate) fn has_frontier(&self) -> bool {
        self.entries
            .values()
            .any(|e| !e.explored && e.replay == ReplayOutcome::Pending)
    }

    pub(crate) fn summary(&self) -> crate::state::ArchiveSummary {
        let places_explored = self.entries.values().filter(|e| e.explored).count();
        let replays_landed = self
            .entries
            .values()
            .filter(|e| e.replay == ReplayOutcome::Landed)
            .count();
        let replays_abandoned = self
            .entries
            .values()
            .filter(|e| e.replay == ReplayOutcome::Abandoned)
            .count();
        let replays_attempted = self
            .entries
            .values()
            .filter(|e| e.replay != ReplayOutcome::Pending)
            .count();
        crate::state::ArchiveSummary {
            places_seen: self.seen.len(),
            places_archived: self.entries.len(),
            dropped_too_long: self.dropped_too_long,
            places_explored,
            replays_attempted,
            replays_landed,
            replays_abandoned,
            #[cfg(feature = "snapshot")]
            replays_snapshot_used: self
                .entries
                .values()
                .filter(|e| e.replay == ReplayOutcome::Landed && e.snapshot_used)
                .count(),
            #[cfg(feature = "snapshot")]
            replays_snapshot_fallback: self.snapshot_fallbacks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_record(frame: u64, action: Action) -> ActionRecord {
        ActionRecord {
            frame,
            action,
            error: None,
        }
    }

    fn err_record(frame: u64, action: Action) -> ActionRecord {
        ActionRecord {
            frame,
            action,
            error: Some("bad key".to_string()),
        }
    }

    fn key(n: &str, screen: u64, digest: u64) -> PlaceKey {
        let mut config = StateConfigTracker::default();
        if !n.is_empty() {
            config.apply_label(&format!("OnEnter({n})"));
        }
        PlaceKey::new(config.hash(), screen, digest)
    }

    #[test]
    fn state_config_tracks_enter_exit_transition_and_idempotence() {
        let mut tracker = StateConfigTracker::default();
        tracker.apply_labels(&["OnEnter(Main)".to_string()]);
        assert_eq!(
            tracker.labels().iter().cloned().collect::<Vec<_>>(),
            ["Main"]
        );
        tracker.apply_labels(&["OnEnter(Main)".to_string()]);
        assert_eq!(tracker.labels().len(), 1, "re-applying is idempotent");

        tracker.apply_labels(&["OnEnter(Settings)".to_string()]);
        assert_eq!(
            tracker.labels().iter().cloned().collect::<Vec<_>>(),
            ["Settings"]
        );

        tracker.apply_labels(&["OnExit(Settings)".to_string()]);
        assert!(tracker.labels().is_empty());

        tracker.apply_labels(&["OnTransition { exited: Settings, entered: Play }".to_string()]);
        assert_eq!(
            tracker.labels().iter().cloned().collect::<Vec<_>>(),
            ["Play"]
        );

        // Menu -> Settings -> Menu with only OnEnter labels returns to the
        // same configuration.
        let mut only_enter = StateConfigTracker::default();
        only_enter.apply_labels(&["OnEnter(Menu)".to_string()]);
        let menu_first = only_enter.hash();
        only_enter.apply_labels(&["OnEnter(Settings)".to_string()]);
        let settings = only_enter.hash();
        only_enter.apply_labels(&["OnEnter(Menu)".to_string()]);
        assert_eq!(menu_first, only_enter.hash());
        assert_ne!(menu_first, settings);

        // Unparseable labels do not panic and remain distinguishable.
        tracker.apply_label("SomethingUnexpected");
        assert!(tracker.labels().contains("SomethingUnexpected"));
    }

    fn snapshot(entries: &[(&str, u32)]) -> BTreeMap<String, Tick> {
        entries
            .iter()
            .map(|(name, tick)| (name.to_string(), Tick::new(*tick)))
            .collect()
    }

    #[test]
    fn first_mutation_after_action_boundary_is_latched() {
        let mut tracker = ResourceChangeTracker::default();
        tracker.observe(snapshot(&[("setting", 10), ("timer", 10)]));
        tracker.mark_action();

        // The very first write after the boundary (tick 11) must be seen;
        // a strict baseline inequality with the current tick would miss it.
        tracker.observe(snapshot(&[("setting", 11), ("timer", 10)]));
        assert_eq!(tracker.latched, BTreeSet::from(["setting".to_string()]));
    }

    #[test]
    fn live_and_replay_agree_when_a_timer_mutates_later_in_live() {
        let mut live = ResourceChangeTracker::default();
        live.observe(snapshot(&[("setting", 5), ("timer", 5)]));
        live.mark_action();
        // One delivery-latency frame, then the setting write inside the window.
        live.observe(snapshot(&[("setting", 5), ("timer", 5)]));
        live.observe(snapshot(&[("setting", 6), ("timer", 5)]));
        while live.remaining > 0 {
            live.observe(snapshot(&[("setting", 6), ("timer", 5)]));
        }
        let live_key = live.hash();

        // Later idle frames in live mutate a timer before the next action;
        // they are outside the action window and must not rewrite the place.
        for tick in 6..12 {
            live.observe(snapshot(&[("setting", 6), ("timer", tick)]));
        }
        assert_eq!(
            live.hash(),
            live_key,
            "later idle-frame timer writes must not rewrite the action-attributed place"
        );

        // Replay reaches the same action-sequence place with compressed
        // spacing and the same latched resource set.
        let mut replay = ResourceChangeTracker::default();
        replay.observe(snapshot(&[("setting", 5), ("timer", 5)]));
        replay.mark_action();
        replay.observe(snapshot(&[("setting", 5), ("timer", 5)]));
        replay.observe(snapshot(&[("setting", 6), ("timer", 5)]));
        while replay.remaining > 0 {
            replay.observe(snapshot(&[("setting", 6), ("timer", 5)]));
        }
        assert_eq!(replay.latched, live.latched);
        assert_eq!(replay.hash(), live_key);
    }

    #[test]
    fn delayed_first_action_write_stays_with_its_action_window() {
        let mut tracker = ResourceChangeTracker::default();
        tracker.observe(snapshot(&[("first", 1), ("second", 1)]));
        tracker.mark_action(); // action 1
        assert!(tracker.window_open());
        tracker.observe(snapshot(&[("first", 1), ("second", 1)]));
        // Delayed write caused by action 1, still inside its window.
        tracker.observe(snapshot(&[("first", 2), ("second", 1)]));
        while tracker.window_open() {
            tracker.observe(snapshot(&[("first", 2), ("second", 1)]));
        }
        assert_eq!(tracker.latched, BTreeSet::from(["first".to_string()]));

        // Replay waits the window out before starting action 2, so only
        // action 2's own write is latched for the next place.
        tracker.mark_action(); // action 2
        tracker.observe(snapshot(&[("first", 2), ("second", 2)]));
        while tracker.window_open() {
            tracker.observe(snapshot(&[("first", 2), ("second", 2)]));
        }
        assert_eq!(
            tracker.latched,
            BTreeSet::from(["second".to_string()]),
            "the first action's delayed write must not leak into the second window"
        );
    }

    #[test]
    fn periodic_timer_coincidence_does_not_change_place_keys() {
        fn run(steps: u64, action_frame: u64) -> ResourceChangeTracker {
            let mut tracker = ResourceChangeTracker::default();
            let (mut setting_tick, mut timer_tick) = (10_u32, 10_u32);
            for frame in 0..steps {
                if frame > 0 {
                    if frame % 7 == 0 {
                        timer_tick += 1;
                    }
                    if frame == action_frame + 2 {
                        setting_tick += 1;
                    }
                }
                let mut snap = BTreeMap::new();
                snap.insert("setting".to_string(), Tick::new(setting_tick));
                snap.insert("timer".to_string(), Tick::new(timer_tick));
                tracker.observe(snap);
                if frame == action_frame {
                    tracker.mark_action();
                }
            }
            tracker
        }

        // Live sees timer changes outside windows before frame 495; replay is
        // seeded with that autonomous set and starts at frame 22.
        let live = run(520, 495);
        let mut replay = ResourceChangeTracker::with_autonomous(live.autonomous.clone());
        let replay = {
            let (mut setting_tick, mut timer_tick) = (10_u32, 10_u32);
            for frame in 0..50 {
                if frame > 0 {
                    if frame % 7 == 0 {
                        timer_tick += 1;
                    }
                    if frame == 24 {
                        setting_tick += 1;
                    }
                }
                let mut snap = BTreeMap::new();
                snap.insert("setting".to_string(), Tick::new(setting_tick));
                snap.insert("timer".to_string(), Tick::new(timer_tick));
                replay.observe(snap);
                if frame == 22 {
                    replay.mark_action();
                }
            }
            replay
        };
        assert_eq!(
            live.latched,
            BTreeSet::from(["setting".to_string()]),
            "the timer is filtered even when it fires inside the window"
        );
        assert_eq!(live.latched, replay.latched);
        assert_eq!(live.hash(), replay.hash());
    }

    #[test]
    fn seeded_autonomous_timer_is_excluded_in_early_replay_window() {
        let mut live = ResourceChangeTracker::default();
        live.observe(snapshot(&[("setting", 1), ("timer", 1)]));
        live.mark_action();
        // Both the setting and the timer change inside live's first window.
        live.observe(snapshot(&[("setting", 2), ("timer", 2)]));
        while live.window_open() {
            live.observe(snapshot(&[("setting", 2), ("timer", 2)]));
        }
        // A later timer change outside the window classifies it autonomous.
        live.observe(snapshot(&[("setting", 2), ("timer", 3)]));
        assert!(live.autonomous.contains("timer"));
        let live_key = live.hash();
        assert_eq!(live.latched, BTreeSet::from(["setting".to_string()]));

        // Replay starts its first action immediately: the timer's first two
        // changes land inside that first replay window.
        let mut replay = ResourceChangeTracker::with_autonomous(live.autonomous.clone());
        replay.observe(snapshot(&[("setting", 1), ("timer", 1)]));
        replay.mark_action();
        replay.observe(snapshot(&[("setting", 2), ("timer", 2)]));
        replay.observe(snapshot(&[("setting", 2), ("timer", 3)]));
        while replay.window_open() {
            replay.observe(snapshot(&[("setting", 2), ("timer", 3)]));
        }
        assert_eq!(replay.latched, live.latched);
        assert_eq!(replay.hash(), live_key);
    }

    #[test]
    fn startup_outside_window_write_does_not_make_setting_autonomous() {
        let mut tracker = ResourceChangeTracker::default();
        tracker.observe(snapshot(&[("setting", 1), ("timer", 1)]));
        // Startup/normalization write on an idle frame before any action.
        tracker.observe(snapshot(&[("setting", 2), ("timer", 1)]));
        assert!(tracker.autonomous.is_empty());

        tracker.mark_action();
        tracker.observe(snapshot(&[("setting", 3), ("timer", 1)]));
        while tracker.window_open() {
            tracker.observe(snapshot(&[("setting", 3), ("timer", 1)]));
        }
        assert!(
            !tracker.autonomous.contains("setting"),
            "a pre-action startup write must not permanently filter the setting"
        );
        assert_eq!(tracker.latched, BTreeSet::from(["setting".to_string()]));

        // Timers changing outside windows after an action still classify.
        tracker.mark_action();
        while tracker.window_open() {
            tracker.observe(snapshot(&[("setting", 3), ("timer", 1)]));
        }
        tracker.observe(snapshot(&[("setting", 3), ("timer", 2)]));
        assert!(tracker.autonomous.contains("timer"));
    }

    #[test]
    fn regular_action_driven_setting_is_never_classified_autonomous() {
        let mut tracker = ResourceChangeTracker::default();
        let mut setting_tick = 1_u32;
        tracker.observe(snapshot(&[("setting", setting_tick), ("timer", 1)]));
        for _ in 0..4 {
            tracker.mark_action();
            // Equally spaced actions: 10 observations per cycle, write inside
            // the response window only.
            for step in 0..10_u32 {
                if step == 2 {
                    setting_tick += 1;
                }
                tracker.observe(snapshot(&[("setting", setting_tick), ("timer", 1)]));
            }
            assert!(
                tracker.latched.contains("setting"),
                "the setting stays in the place key on every regular press"
            );
        }
        assert!(
            !tracker.autonomous.contains("setting"),
            "only-inside-window changes are never autonomous"
        );
    }

    #[test]
    fn one_shot_autonomous_change_is_filtered_retroactively() {
        let mut tracker = ResourceChangeTracker::default();
        tracker.observe(snapshot(&[("setting", 1), ("oneshot", 1)]));
        tracker.mark_action();
        tracker.observe(snapshot(&[("setting", 1), ("oneshot", 2)]));
        while tracker.window_open() {
            tracker.observe(snapshot(&[("setting", 1), ("oneshot", 2)]));
        }
        assert_eq!(tracker.latched, BTreeSet::from(["oneshot".to_string()]));

        // The one-shot timer fires again outside any action window.
        tracker.observe(snapshot(&[("setting", 1), ("oneshot", 3)]));
        assert!(tracker.autonomous.contains("oneshot"));
        assert!(
            tracker.latched.is_empty(),
            "an autonomous outside-window change is excluded from latched places"
        );
    }

    fn identity(resources: &[&str], screen: u64, digest: u64, state: u64) -> PlaceIdentity {
        let resources: BTreeSet<String> = resources.iter().map(|r| r.to_string()).collect();
        let parts = PlaceParts {
            state_config_hash: state,
            screen,
            content_digest: digest,
            resources,
        };
        PlaceIdentity {
            key: parts.key(),
            parts,
        }
    }

    #[test]
    fn rekey_updates_active_target_and_resolves_old_keys() {
        let mut archive = Archive::default();
        let old = identity(&["timer", "setting"], 1, 2, 3);
        let old_key = old.key;
        archive.record_identity(old, 5, &[]);
        archive.mark_replay_attempted(old_key);
        let mut timer = BTreeSet::new();
        timer.insert("timer".to_string());
        let remap = archive.note_autonomous_resources(&timer);
        let new_key = remap[&old_key];
        assert_ne!(old_key, new_key);
        assert!(archive.entries.contains_key(&new_key));
        assert!(!archive.entries.contains_key(&old_key));

        // Landing through the stale target key resolves to the re-keyed entry.
        archive.mark_replay_landed(old_key);
        assert_eq!(archive.entries[&new_key].replay, ReplayOutcome::Landed);
        assert_eq!(
            archive.entries[&new_key].parts.as_ref().unwrap().resources,
            BTreeSet::from(["setting".to_string()])
        );
    }

    #[test]
    fn rekey_collision_merges_best_sequence_and_bookkeeping() {
        let mut archive = Archive::default();
        let stale = identity(&["timer", "setting"], 1, 2, 3);
        let stale_key = stale.key;
        let target = identity(&["setting"], 1, 2, 3);
        let target_key = target.key;
        let long = vec![
            ok_record(0, Action::Wait { frames: 1 }),
            ok_record(1, Action::Wait { frames: 2 }),
        ];
        let short = [ok_record(0, Action::Wait { frames: 3 })];
        archive.record_identity(stale, 10, &long);
        archive.record_identity(target.clone(), 20, &short);
        archive.entries.get_mut(&target_key).unwrap().visits = 2;
        archive.entries.get_mut(&stale_key).unwrap().replay = ReplayOutcome::Abandoned;
        archive.entries.get_mut(&target_key).unwrap().replay = ReplayOutcome::Pending;

        let mut timer = BTreeSet::new();
        timer.insert("timer".to_string());
        let remap = archive.note_autonomous_resources(&timer);
        assert_eq!(remap[&stale_key], target_key);
        assert_eq!(archive.entries.len(), 1);
        let merged = &archive.entries[&target_key];
        assert_eq!(merged.first_frame, 10, "earliest first reach preserved");
        assert_eq!(merged.actions.len(), 1, "shortest action sequence wins");
        assert_eq!(merged.visits, 3);
        assert!(!merged.explored);
        assert_eq!(
            merged.replay,
            ReplayOutcome::Pending,
            "an unexplored place with a pending frontier stays pending"
        );
    }

    #[test]
    fn rekey_collision_with_parts_none_preserves_entry() {
        let mut archive = Archive::default();
        let stale = identity(&["timer"], 1, 2, 3);
        let stale_key = stale.key;
        let target = identity(&[], 1, 2, 3);
        let target_key = target.key;
        let log = [ok_record(0, Action::Wait { frames: 1 })];
        archive.record(target_key, 5, &log);
        archive.record_identity(stale, 10, &log);

        let mut timer = BTreeSet::new();
        timer.insert("timer".to_string());
        let remap = archive.note_autonomous_resources(&timer);
        assert_eq!(remap[&stale_key], target_key);
        assert_eq!(archive.entries.len(), 1);
        let merged = &archive.entries[&target_key];
        assert_eq!(merged.first_frame, 5);
        assert_eq!(merged.visits, 2);
        assert!(
            merged.parts.is_some(),
            "the re-keyed entry keeps ingredients for future re-keys"
        );
    }

    #[test]
    fn place_key_distinguishes_state_screen_and_digest() {
        assert_ne!(key("A", 1, 2), key("B", 1, 2));
        assert_ne!(key("A", 1, 2), key("A", 3, 2));
        assert_ne!(key("A", 1, 2), key("A", 1, 3));
        assert_eq!(key("A", 1, 2), key("A", 1, 2));
    }

    #[test]
    fn archive_first_reach_wins_and_excludes_rejected_actions() {
        let mut archive = Archive::default();
        let k = key("Main", 7, 9);
        let log = vec![
            ok_record(
                0,
                Action::Keys {
                    keys: vec!["KeyA".into()],
                    hold: 1,
                },
            ),
            err_record(
                1,
                Action::Keys {
                    keys: vec!["NoSuchKey".into()],
                    hold: 1,
                },
            ),
            ok_record(2, Action::Wait { frames: 1 }),
        ];
        archive.record(k, 5, &log);
        archive.record(k, 6, &log);
        assert_eq!(archive.summary().places_seen, 1);
        assert_eq!(archive.summary().places_archived, 1);
        assert_eq!(archive.summary().dropped_too_long, 0);
        let entry = &archive.entries[&k];
        assert_eq!(entry.first_frame, 5);
        assert_eq!(entry.actions.len(), 2, "rejected action excluded");
        assert_eq!(entry.visits, 2);

        // First reach wins: a later longer log does not overwrite.
        let mut longer = log.clone();
        longer.push(ok_record(3, Action::Wait { frames: 2 }));
        archive.record(k, 10, &longer);
        assert_eq!(archive.entries[&k].first_frame, 5);
        assert_eq!(archive.entries[&k].actions.len(), 2);
    }

    #[test]
    fn archive_excludes_action_started_on_observation_frame() {
        let mut archive = Archive::default();
        let k = key("Main", 1, 1);
        let log = vec![
            ok_record(4, Action::Wait { frames: 1 }),
            ok_record(5, Action::Wait { frames: 2 }),
            ok_record(6, Action::Wait { frames: 3 }),
        ];
        archive.record(k, 5, &log);
        let actions = &archive.entries[&k].actions;
        assert_eq!(actions.len(), 1, "only actions from before frame 5 count");
        assert_eq!(actions[0], Action::Wait { frames: 1 });
    }

    #[test]
    fn frontier_picks_shortest_sequence_with_tie_breaks_and_skips_abandoned() {
        let mut archive = Archive::default();
        let ka = key("A", 1, 1);
        let kb = key("B", 1, 1);
        let kc = key("C", 1, 1);
        let kd = key("D", 1, 1);
        let a1 = ok_record(0, Action::Wait { frames: 1 });
        let a2 = ok_record(1, Action::Wait { frames: 2 });
        let a3 = ok_record(2, Action::Wait { frames: 3 });

        // A: 3 actions, B: 1 action twice visited, C: 1 action once, D: 0 actions.
        archive.record(ka, 10, &[a1.clone(), a2.clone(), a3.clone()]);
        archive.record(kb, 5, std::slice::from_ref(&a1));
        archive.record(kb, 6, std::slice::from_ref(&a1));
        archive.record(kc, 5, std::slice::from_ref(&a1));
        archive.record(kd, 1, &[]);
        // D is shortest (0 actions).
        assert_eq!(archive.next_frontier().expect("frontier").0, kd);
        // Mark D explored from: now shortest is 1 action, tie fewest
        // visits -> C (1 visit) before B (2 visits).
        archive.mark_explored(kd);
        assert_eq!(archive.next_frontier().expect("frontier").0, kc);
        archive.mark_explored(kc);
        assert_eq!(archive.next_frontier().expect("frontier").0, kb);
        archive.mark_replay_abandoned(kb);
        assert_eq!(archive.next_frontier().expect("frontier").0, ka);
        archive.mark_replay_landed(ka);
        assert!(archive.next_frontier().is_none());
        assert!(!archive.has_frontier());

        // Equal sequence length and visits: lowest key wins deterministically.
        let mut tie = Archive::default();
        let k1 = key("X", 1, 1);
        let k2 = key("Y", 1, 1);
        tie.record(k1, 2, std::slice::from_ref(&a1));
        tie.record(k2, 2, std::slice::from_ref(&a1));
        let lowest = k1.min(k2);
        assert_eq!(tie.next_frontier().expect("frontier").0, lowest);
    }

    #[test]
    fn a_place_recorded_then_explored_same_frame_is_not_a_frontier() {
        let mut archive = Archive::default();
        let k = key("Main", 1, 1);
        let log = [ok_record(0, Action::Wait { frames: 1 })];
        assert!(archive.record(k, 5, &log));
        archive.mark_explored(k);
        assert!(!archive.has_frontier());
        assert!(archive.next_frontier().is_none());
        assert_eq!(archive.summary().places_explored, 1);
    }

    #[test]
    fn summary_counts_explored_and_replay_outcomes() {
        let mut archive = Archive::default();
        let ka = key("A", 1, 1);
        let kb = key("B", 1, 1);
        let kc = key("C", 1, 1);
        let kd = key("D", 1, 1);
        let log = [ok_record(0, Action::Wait { frames: 1 })];
        archive.record(ka, 5, &log);
        archive.record(kb, 5, &log);
        archive.record(kc, 5, &log);
        archive.record(kd, 5, &log);
        archive.mark_explored(ka);
        archive.mark_replay_landed(kb);
        archive.mark_replay_abandoned(kc);
        archive.mark_replay_attempted(kd);
        let s = archive.summary();
        assert_eq!(s.places_explored, 1);
        assert_eq!(s.replays_attempted, 3);
        assert_eq!(s.replays_landed, 1);
        assert_eq!(s.replays_abandoned, 1);
    }

    #[test]
    fn archive_drops_sequences_longer_than_cap() {
        let mut archive = Archive::default();
        let log: Vec<_> = (0..=MAX_ARCHIVE_SEQUENCE_LEN as u32)
            .map(|_| ok_record(0, Action::Wait { frames: 1 }))
            .collect();
        let long = key("Long", 1, 1);
        assert!(
            !archive.record(long, 1, &log),
            "dropped-too-long place is not reported as newly archived"
        );
        assert_eq!(archive.summary().places_seen, 1);
        assert_eq!(archive.summary().places_archived, 0);
        assert_eq!(archive.summary().dropped_too_long, 1);
        archive.record(long, 2, &log);
        assert_eq!(
            archive.summary().dropped_too_long,
            1,
            "same place is not recounted as dropped on later frames"
        );

        let ok = key("Short", 1, 1);
        archive.record(ok, 1, &log[..MAX_ARCHIVE_SEQUENCE_LEN]);
        assert_eq!(archive.summary().places_archived, 1);
    }
}
