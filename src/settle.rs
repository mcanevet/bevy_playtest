//! Settle prelude: an opt-in, game-asserted
//! readiness gate for games with asynchronous startup asset
//! instantiation.
//!
//! The mechanism in one breath: when the scenario sets
//! `settle_assets: true`, the driver runs a PRE-frame-0 prelude —
//! the first (Startup) `app.update()` with zero simulated-time delta,
//! the `ensure` application, then zero-delta updates until the game marks [`PlaytestSettleReady`]
//! (or a hard wall-clock deadline expires, which is a GATING
//! violation, never a silent pass) — and only then starts the
//! recorded tick loop, so recorded frame 0 is the first post-settle
//! tick. Every prelude update is unrecorded: no oracle, capture or
//! digest observation happens during it, and the settle updates
//! consume no frame budget.
//!
//! What zero-delta does NOT freeze (disclosed in the reference docs):
//! the NUMBER of updates and wall-clock state (`Instant::now`,
//! audio-device clocks). The readiness hook is the game's assertion
//! that running arbitrarily many zero-delta updates on its partially
//! loaded world is safe and idempotent — see `docs/reference/
//! scenario-schema.md`.

use bevy_ecs::resource::Resource;

/// Which replay pass an app is running. The driver inserts a
/// [`ReplayPass`] resource before the first `app.update()` for
/// settle-enabled runs (always `Pass::A` now that replay
/// certification is withdrawn); non-settle runs are represented by
/// ABSENCE (inserting it would add a resource entity and change
/// non-settle reports). Read it as
/// `get_resource::<ReplayPass>().map(|p| p.0).unwrap_or(Pass::A)`.
///
/// Diagnostic-only contract: game/twin code MAY read it to inject a
/// deterministic per-pass load asymmetry in tests; PRODUCTION game
/// behavior must never branch on it — the harness could relabel or
/// extend passes without notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Pass A (the only pass current runs label; historical pass B
    /// is retained for report/game compatibility).
    A,
    /// Historical second verified pass label.
    B,
}

/// Harness resource carrying the current replay pass (see [`Pass`]).
/// Inserted before the first update for settle-enabled runs when the
/// game has not pre-inserted one; absent on non-settle runs (absence
/// means pass A). Invisible to the state digest and capability census (a
/// `bevy_playtest::` type, excluded by the harness-path ownership
/// filters).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayPass(pub Pass);

impl Default for ReplayPass {
    fn default() -> Self {
        ReplayPass(Pass::A)
    }
}

/// Default settle deadline (seconds) when `settle_assets` is enabled
/// and the scenario does not declare `settle_deadline_s`.
pub const DEFAULT_SETTLE_DEADLINE_S: f64 = 30.0;

/// Maximum accepted `settle_deadline_s` (hard-rejected above; the
/// deadline is a runaway guard, not a soak budget).
pub const MAX_SETTLE_DEADLINE_S: f64 = 300.0;

/// Internal readiness state. Fields stay private: the ONLY way game
/// code signals readiness is through [`PlaytestSettleReady::mark_ready`]
/// / [`PlaytestSettleReady::fail`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum SettleState {
    /// Installed by the harness; the game has not spoken yet.
    #[default]
    Pending,
    /// The game asserts its world is constituted and safe to run
    /// arbitrarily many zero-delta updates on.
    Ready,
    /// The game asserts loading failed; the settle phase fails with a
    /// GATING `settle_failed` violation naming the game's reason.
    Failed(String),
}

/// The game-asserted readiness hook for the settle prelude
/// (`settle_assets: true`). Installed by the harness before the first
/// update of settle-enabled runs; game code marks it once its world
/// is constituted (assets instantiated, scenes spawned, custom setup
/// done). Until it is marked, the driver keeps running zero-delta
/// updates in the unrecorded prelude; the deadline hard-fails a game
/// that never marks.
///
/// Inert in non-settle runs: the driver never reads it there (game
/// code may still call [`PlaytestSettleReady::mark_ready`] — the
/// resource is inserted on demand and, as a `bevy_playtest::` type,
/// stays digest/census-invisible).
#[derive(Resource, Debug, Default)]
pub struct PlaytestSettleReady {
    state: SettleState,
}

impl PlaytestSettleReady {
    /// Game-side signal: my world is constituted; settle may end.
    /// Inserts the resource if absent (inert non-settle runs stay
    /// harmless). Idempotent: re-marking is a no-op. Failure always
    /// wins over readiness regardless of ordering: a call after
    /// [`Self::fail`] cannot clear the terminal failure, and a
    /// subsequent [`Self::fail`] still overrides an earlier ready.
    pub fn mark_ready(world: &mut bevy_ecs::prelude::World) {
        Self::insert_marked(world);
        let mut hook = world.resource_mut::<Self>();
        if !matches!(hook.state, SettleState::Failed(_)) {
            hook.state = SettleState::Ready;
        }
    }

    /// Game-side signal: loading failed. `reason` names the failure
    /// (e.g. the asset path); it becomes the `settle_failed` finding
    /// detail verbatim. Failure is terminal for the settle phase and
    /// wins over readiness in both signal orders: a later
    /// [`Self::mark_ready`] cannot clear it, and `fail` after
    /// `mark_ready` still fails. First failure reason wins: a
    /// repeated `fail` keeps the first reason.
    pub fn fail(world: &mut bevy_ecs::prelude::World, reason: impl Into<String>) {
        Self::insert_marked(world);
        let mut hook = world.resource_mut::<Self>();
        if !matches!(hook.state, SettleState::Failed(_)) {
            hook.state = SettleState::Failed(reason.into());
        }
    }

    /// Whether the game marked readiness.
    pub fn is_ready(&self) -> bool {
        self.state == SettleState::Ready
    }

    /// The game's failure reason, when it called [`Self::fail`].
    pub fn failure_reason(&self) -> Option<&str> {
        match &self.state {
            SettleState::Failed(reason) => Some(reason),
            _ => None,
        }
    }

    /// Harness-side install: insert-if-absent (Pending). Callers get
    /// breadth-counter neutrality via [`breadth_excess`], which the
    /// state digest subtracts every frame (bevy 0.20 resources are
    /// entities; an uncorrected harness resource would shift the
    /// entity/archetype counts by one bookkeeping entity — the same
    /// doctrine as the probe entities' `archetype_excess` and the
    /// system-error handler resource correction).
    pub(crate) fn insert_marked(world: &mut bevy_ecs::prelude::World) {
        if world.get_resource::<Self>().is_some() {
            return;
        }
        world.insert_resource(Self::default());
    }
}

/// Breadth-counter correction: bevy 0.20 implements
/// resources as entities, so the settle resources' resource entities
/// and their archetypes would shift the state digest's entity and
/// archetype counts. The digest subtracts this excess every frame:
/// `(entities, archetypes)` — the count of PRESENT settle resources
/// (0-2) and the number of distinct archetypes carrying either
/// settle component. Both answers are honest zeros in worlds without
/// the resources, and membership-based (never occupancy-based) so
/// bevy's lazy archetype pruning cannot flap a comparison.
pub(crate) fn breadth_excess(world: &bevy_ecs::prelude::World) -> (usize, usize) {
    let mut entities = 0usize;
    let mut ids: Vec<bevy_ecs::component::ComponentId> = Vec::new();
    for present in [
        world.resource_entity::<ReplayPass>().is_some(),
        world.resource_entity::<PlaytestSettleReady>().is_some(),
    ] {
        if present {
            entities += 1;
        }
    }
    for id in [
        world.component_id::<ReplayPass>(),
        world.component_id::<PlaytestSettleReady>(),
    ]
    .into_iter()
    .flatten()
    {
        ids.push(id);
    }
    if ids.is_empty() {
        return (entities, 0);
    }
    let archetypes = world
        .archetypes()
        .iter()
        .filter(|archetype| ids.iter().any(|id| archetype.contains(*id)))
        .count();
    (entities, archetypes)
}

/// Harness-internal marker for the settle prelude: while present, the
/// driver's scheduled harness systems (oracles, bots, action
/// delivery, UI liveness) skip every update — the prelude emits NO
/// findings and NO bookkeeping. Inserted before the prelude's first
/// update and removed before recorded frame 0.
///
/// NOT public game API: panics and crash reporting stay armed during
/// the prelude (a panic there is still `PlaytestStatus::Crash`);
/// log-derived findings are suppressed through the run capture
/// suppression for the same window.
#[derive(Resource)]
pub(crate) struct SettlePreludeActive;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_hook_starts_pending_and_marks() {
        let mut world = bevy_ecs::prelude::World::new();
        let hook = PlaytestSettleReady::default();
        assert!(!hook.is_ready());
        assert!(hook.failure_reason().is_none());
        world.insert_resource(hook);
        PlaytestSettleReady::mark_ready(&mut world);
        assert!(world.resource::<PlaytestSettleReady>().is_ready());
    }

    #[test]
    fn fail_hook_names_the_reason() {
        let mut world = bevy_ecs::prelude::World::new();
        PlaytestSettleReady::fail(&mut world, "assets/gone.glb: NotFound");
        let hook = world.resource::<PlaytestSettleReady>();
        assert!(!hook.is_ready());
        assert_eq!(hook.failure_reason(), Some("assets/gone.glb: NotFound"));
    }

    #[test]
    fn mark_ready_inserts_on_demand() {
        let mut world = bevy_ecs::prelude::World::new();
        PlaytestSettleReady::mark_ready(&mut world);
        assert!(world.resource::<PlaytestSettleReady>().is_ready());
        // digest/census exclusion: the type path lives under the
        // harness prefix.
        assert!(crate::digest::resource_is_excluded(
            "bevy_playtest::settle::PlaytestSettleReady",
            "PlaytestSettleReady"
        ));
        assert!(crate::digest::resource_is_excluded(
            "bevy_playtest::settle::ReplayPass",
            "ReplayPass"
        ));
    }

    #[test]
    fn failure_is_terminal_in_both_signal_orderings() {
        let mut world = bevy_ecs::prelude::World::new();
        PlaytestSettleReady::fail(&mut world, "fail then ready");
        PlaytestSettleReady::mark_ready(&mut world);
        let hook = world.resource::<PlaytestSettleReady>();
        assert!(!hook.is_ready());
        assert_eq!(hook.failure_reason(), Some("fail then ready"));

        let mut world = bevy_ecs::prelude::World::new();
        PlaytestSettleReady::mark_ready(&mut world);
        PlaytestSettleReady::fail(&mut world, "ready then fail");
        let hook = world.resource::<PlaytestSettleReady>();
        assert!(!hook.is_ready());
        assert_eq!(hook.failure_reason(), Some("ready then fail"));
    }

    #[test]
    fn replay_pass_defaults_to_a() {
        assert_eq!(ReplayPass::default().0, Pass::A);
    }
}
