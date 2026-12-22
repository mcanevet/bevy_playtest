#[cfg(feature = "input-readers")]
use super::explorer::explorer_bound_chords_pads;
#[cfg(not(feature = "input-readers"))]
use super::explorer::ExplorerChordsPads;
use super::explorer::{
    explorer_action_entries, explorer_build_surface, explorer_code_chords_pads, explorer_coverage,
    explorer_observe_frame, explorer_tiers,
};
#[cfg(feature = "input-readers")]
use super::mouse::BeiKeySurface;
use super::mouse::{CursorInputResource, MouseHoldState};
use super::oracles::frozen_world_oracle_system;
#[cfg(feature = "takeover")]
use super::oracles::ui_liveness_system;
use super::scheduled::{scripted_bot_system, ScheduledHoldState};
use super::scripted::{
    scripted_gamepad_system, scripted_motion_system, scripted_mouse_system, scripted_scroll_system,
    GamepadHoldState,
};
use super::{
    apply_schedule_shuffle_seed, force_single_threaded, install_panic_hook, is_scripted_bot,
    undelivered_input_findings, vacuity_findings, RunViolations, ScenarioResource,
};
use crate::discovery::source_scan;
use crate::enums::{BotType, PlaytestStatus};
use crate::input::adapter::*;
use crate::rules::Rule;
use crate::scenario::{validate_scenario, Scenario, ScenarioError};
use crate::settle::{Pass, PlaytestSettleReady, ReplayPass, SettlePreludeActive};
use crate::sinks;
use crate::state::PlaytestReport;
use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_input::prelude::ButtonInput;
use bevy_time::{Time, TimeUpdateStrategy};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Run state
// ---------------------------------------------------------------------------

/// Resolves the pending-press ledger each frame, appending the
/// settled trace entries. Called by the driver loop AFTER
/// `app.update()`: injection runs in `PreUpdate` before `InputSystems`,
/// and translation (InputPlugin or the harness fallback) completes in
/// the same frame, so the check observes the injection frame itself.
fn resolve_input_deliveries(
    world: &mut bevy_ecs::world::World,
    pending: &mut Vec<PendingDelivery>,
    trace: &mut Vec<crate::state::InputTraceEntry>,
    current_frame: u64,
) {
    let mut still_pending = Vec::with_capacity(pending.len());
    for p in pending.drain(..) {
        // Unstamped entries were injected during this tick; stamp them
        // in the driver loop before resolving.
        let Some(frame) = p.frame else {
            still_pending.push(p);
            continue;
        };
        // Injection and translation both complete before the driver
        // loop checks the world after `app.update()`; the check frame is
        // the injection frame itself.
        if current_frame < frame {
            still_pending.push(p);
            continue;
        }
        let (just_pressed, pressed) = match (p.key, p.button) {
            (Some(code), _) => world
                .get_resource::<ButtonInput<bevy_input::keyboard::KeyCode>>()
                .map(|b| (b.just_pressed(code), b.pressed(code)))
                .unwrap_or((false, false)),
            (_, Some(button)) => world
                .get_resource::<ButtonInput<bevy_input::mouse::MouseButton>>()
                .map(|b| (b.just_pressed(button), b.pressed(button)))
                .unwrap_or((false, false)),
            (None, None) => (true, true), // Unknown code: nothing to check.
        };
        // `just_pressed` is the delivery signal: the translator sets
        // it at the check frame's PreUpdate, so a healthy graph reads
        // true EXACTLY here. `pressed` alone is NOT delivery — a
        // mid-frame `clear()` wipes just_pressed but leaves `pressed`
        // alive (probed empirically: the classic double-InputPlugin /
        // consumer-clear shape reads pressed=true at the check), so
        // counting it as delivered would false-clear the very
        // incident family this trace exists to surface. The
        // pressed-survivor shape is named in the detail instead.
        let status = if just_pressed {
            crate::state::InputDeliveryStatus::Delivered
        } else {
            crate::state::InputDeliveryStatus::Undelivered
        };
        trace.push(crate::state::InputTraceEntry {
            frame,
            kind: p.kind.to_string(),
            code: p.code.clone(),
            status,
            translated_frame: just_pressed.then_some(current_frame),
            consumed_frame: None,
            detail: (!just_pressed).then(|| {
                if pressed {
                    "pressed is still set but just_pressed was cleared \
                     before the same-frame check — the channel is being wiped \
                     between translation and the check (doubled \
                     InputPlugin, or a consumer calling clear()/\
                     just_pressed clear each frame)"
                        .to_string()
                } else {
                    "no just_pressed/pressed state on ButtonInput the \
                     frame after injection — the press went blind \
                     between the harness and ButtonInput-reading game \
                     code (missing or doubled InputPlugin, or a \
                     consumer clearing the channel)"
                        .to_string()
                }
            }),
        });
    }
    *pending = still_pending;
}

/// Flush any entries still unresolved when the loop ends (for example a
/// press registered after its frame's check block): honest `unresolved`
/// beats a false `undelivered`. Same-frame injection normally resolves
/// even final-frame presses before this flush.
fn finalize_input_deliveries(
    pending: Vec<PendingDelivery>,
    trace: &mut Vec<crate::state::InputTraceEntry>,
) {
    for p in pending {
        trace.push(crate::state::InputTraceEntry {
            frame: p.frame.unwrap_or_default(),
            kind: p.kind.to_string(),
            code: p.code,
            status: crate::state::InputDeliveryStatus::Unresolved,
            translated_frame: None,
            consumed_frame: None,
            detail: Some(
                "run ended before this press could be resolved — delivery \
                 unknown, honestly"
                    .to_string(),
            ),
        });
    }
}

/// Whether every declared resource/component invariant has been witnessed
/// at least once. Validation rejects other rule kinds when
/// `end_when_all_witnessed` is enabled, so this list is exhaustive there.
fn all_required_invariants_witnessed(world: &bevy_ecs::world::World, scenario: &Scenario) -> bool {
    if scenario.invariants.is_empty() {
        return false;
    }
    let resources = world.get_resource::<crate::invariant_eval::WatchedResources>();
    let components = world.get_resource::<crate::invariant_eval::WatchedInvariants>();
    scenario.invariants.iter().all(|inv| match inv.rule {
        crate::enums::InvariantRule::ResourceCheck => {
            resources.is_some_and(|w| w.first_held_frame.contains_key(&inv.name))
        }
        crate::enums::InvariantRule::ComponentCheck => {
            components.is_some_and(|w| w.first_held_frame.contains_key(&inv.name))
        }
        _ => false,
    })
}

/// Whether every scheduled scripted input (including hold/repeat tails)
/// has been delivered by `frame`.
fn scheduled_inputs_delivered(scenario: &Scenario, frame: u64) -> bool {
    let mut last = 0u64;
    let mut any = false;
    let mut note = |at: u64| {
        any = true;
        last = last.max(at);
    };
    for bot in scenario.effective_bots() {
        for kp in &bot.key_presses {
            note(kp.frame.saturating_add(kp.hold_frames.max(1)));
        }
        for click in &bot.mouse_clicks {
            note(click.frame.saturating_add(click.hold_frames.max(1)));
        }
        for motion in &bot.mouse_motion {
            note(
                motion
                    .frame
                    .saturating_add(motion.repeat_frames.saturating_sub(1)),
            );
        }
        for scroll in &bot.mouse_scrolls {
            note(scroll.frame);
        }
        for connect in &bot.gamepad_connects {
            note(connect.frame);
        }
        for button in &bot.gamepad_buttons {
            note(button.frame.saturating_add(button.hold_frames.max(1)));
        }
        for axis in &bot.gamepad_axes {
            note(axis.frame);
        }
    }
    !any || frame >= last
}

/// State resource tracking the current run.
#[derive(Resource)]
pub struct RunState {
    pub frame: u64,
    pub(crate) epoch: u64,
    pub(crate) tps: u64,
    pub(super) metrics: crate::state::Metrics,
    pub(super) frame_timing: FrameTimingStats,
    /// Consecutive frames with no liveness evidence; read by the
    /// progress recorder (churn = frozen_frames == 0) — the progress
    /// oracle fires exactly where this streak never builds.
    pub(crate) frozen_frames: u64,
    // ----- Phantom-write detection (M3) -----
    /// Last sampled transform value hash (sorted bitwise
    /// translations). None until the first sample.
    pub(super) phantom_last_hash: Option<u64>,
    /// Frames since the last interval sample (K = PHANTOM_INTERVAL_FRAMES).
    pub(super) phantom_frames_since_sample: u64,
    /// Of the frames since the last sample: frames where
    /// `Changed<Transform>` fired (churn evidence).
    pub(super) phantom_changed_frames: u64,
    /// Consecutive bit-identical intervals with churn on every frame
    /// (the phantom signature). Reset by any genuine change, any
    /// sample mismatch, or a report (one per crossing).
    pub(super) phantom_consecutive_intervals: u64,
    /// Consecutive DOMINANT-phantom intervals: ≥90% of frames
    /// flagged `Changed<Transform>` AND the value hash unchanged.
    /// Softer than the strict counter above (which demands ALL frames
    /// flagged); it counts worlds where most churn is phantom and a
    /// minority of frames see real writes that land back on the same
    /// values. Reset only by an interval whose hash CHANGED (a
    /// genuine change actually happened); mere flag-density dips do
    /// not reset it. Reaching `phantom_grace_intervals + 1` while the
    /// strict counter has not fired is a SECONDARY detection: same
    /// rule, "mostly phantom writes" detail.
    pub(super) phantom_dominant_consecutive_intervals: u64,
    /// Threshold in intervals: ceil(frozen_grace_frames / K), set
    /// alongside frozen_grace_frames in run_scenario.
    pub(super) phantom_grace_intervals: u64,
    /// Grace period (frames) before frozen_world is reported.
    pub(super) frozen_grace_frames: u64,
    /// True once ANY Transform-bearing entity existed during the run.
    /// The vacuity guard uses this instead of a post-hoc world query:
    /// a game whose entities all despawn before the end is NOT vacuous
    /// (the oracles observed them while they lived).
    pub(super) saw_transform_entity: bool,
    /// True once any UI-node entity existed (`Node`-bearing, or carrying
    /// a UI-only component). Same purpose as `saw_transform_entity`: a
    /// pure-UI world is observable world state, not a vacuous run.
    pub(super) saw_ui_entity: bool,
    /// Set by `ui_liveness_system` when any visible UI component value
    /// changed this frame; consumed (and cleared) by
    /// `frozen_world_oracle_system`, which runs after it in the frame.
    pub(super) ui_activity_this_frame: bool,
    /// Last sampled UI visual value hash (under `takeover`), used for
    /// value-identity: same-value rewrites through `Mut<T>` set Bevy's
    /// `Changed<T>` flag but are not liveness.
    #[cfg(feature = "takeover")]
    pub(super) ui_value_hash: Option<u64>,
    /// Whether visible UI activity happened since the current phantom
    /// sample interval began. A phantom transform interval with visible
    /// UI response is NOT a dead world: the UI is honest liveness, so
    /// the phantom counters reset instead of flagging.
    pub(super) phantom_ui_activity_since_sample: bool,
    /// Active phantom-write streak's gating detail (set when a strict or
    /// dominant phantom crossing is first classified). Retained while the
    /// phantom streak persists so a late escalation reports the original
    /// phantom detail; cleared when the phantom streak resets.
    pub(super) phantom_streak_detail: Option<String>,
    /// Whether the active phantom streak already emitted gating
    /// `frozen_world` (report-once per streak; mirrors
    /// `frozen_streak_reported`).
    pub(super) phantom_streak_reported: bool,
    /// Explorer v2 surface coverage signal for `frozen_world`, tagged
    /// with the frame it was observed on; `None` for every other bot
    /// (the oracle keeps its legacy gating behavior there). Published
    /// by the driver loop after `app.update()`, so at oracle frame F
    /// the latest available signal is frame F-1's.
    pub(super) explorer_signal: Option<ExplorerSignal>,
    /// Whether the current frozen streak has already emitted the gating
    /// `frozen_world` finding (report-once per streak; an explorer
    /// streak that started idle-advisory may turn gating later).
    pub(super) frozen_streak_reported: bool,
    /// A grace crossing whose classification awaits the explorer signal
    /// observed on the crossing frame (published one frame later).
    pub(super) pending_frozen_crossing: Option<PendingFrozenCrossing>,
    /// A phantom-write crossing awaiting its frame's explorer signal.
    pub(super) pending_phantom_crossing: Option<PendingPhantomCrossing>,
    /// Driver frame at which the current surface first had zero untried
    /// candidates (the start of the exhausted-surface probing phase).
    /// Reset when fresh candidates appear on a surface. Used by the
    /// phantom path so an isolated reaction that restarts a phantom
    /// streak cannot reset the bounded probing grace forever.
    pub(super) phantom_probe_start_frame: Option<u64>,
    /// Effective per-axis half-extents for the runaway bounds oracle
    /// ([`crate::oracles::bounds_oracle_system`]): the per-axis union
    /// of the ±[`crate::oracles::DEFAULT_BOUNDS_EXTENT`] default box
    /// and every DECLARED `nodes_in_bounds` box, computed ONCE at run
    /// start (see [`Self::runaway_bounds_extents`]) so the oracle's
    /// hot path never rescans invariants. Undeclared axes (and a run
    /// with no bounds invariants at all) keep the default, making the
    /// widening strictly authoring-gated.
    runaway_extent_x: f32,
    runaway_extent_y: f32,
    runaway_extent_z: f32,
    /// Per-entity outward-streak state for the advisory runaway diagnostic.
    pub(crate) runaway_outward: std::collections::HashMap<Entity, (f32, u32)>,
}

impl RunState {
    /// Count one delivered input write in the run's metrics.
    pub(crate) fn count_input(&mut self) {
        self.metrics.input_count += 1;
    }

    #[cfg(test)]
    pub(crate) fn input_count(&self) -> u64 {
        self.metrics.input_count
    }

    /// Phantom-detection interval sampling period: a transform VALUE
    /// hash is taken every K frames. Changing it trades detection
    /// latency for per-sample cost, nothing else.
    pub(crate) const PHANTOM_INTERVAL_FRAMES: u64 = 30;

    /// Per-axis effective half-extents for the runaway bounds oracle:
    /// the UNION of the ±`oracles::DEFAULT_BOUNDS_EXTENT`
    /// default box with every scenario-declared `nodes_in_bounds`
    /// box, per axis: `extent_i = max(1000, |declared min_i|,
    /// |declared max_i|)` over ALL declared bounds invariants.
    /// Axes no invariant declares (and a run declaring none) stay at
    /// the default — the widening is strictly authoring-gated, never
    /// free. Computed once here so `oracles::bounds_oracle_system`
    /// stays O(entities) per frame, never O(invariants).
    pub fn runaway_bounds_extents(scenario: &crate::scenario::Scenario) -> [f32; 3] {
        let mut extents = [crate::oracles::DEFAULT_BOUNDS_EXTENT; 3];
        for inv in &scenario.invariants {
            if inv.rule != crate::enums::InvariantRule::NodesInBounds {
                continue;
            }
            let declared = [
                [inv.min_x, inv.max_x],
                [inv.min_y, inv.max_y],
                [inv.min_z, inv.max_z],
            ];
            for (extent, axis) in extents.iter_mut().zip(declared) {
                for bound in axis.into_iter().flatten() {
                    *extent = extent.max(bound.abs());
                }
            }
        }
        extents
    }

    /// The run's effective runaway-box half-extents (x, y, z), set
    /// once at run start from [`Self::runaway_bounds_extents`];
    /// `oracles::bounds_oracle_system` reads this, never the invariants.
    pub fn runaway_extents(&self) -> [f32; 3] {
        [
            self.runaway_extent_x,
            self.runaway_extent_y,
            self.runaway_extent_z,
        ]
    }
}

impl Default for RunState {
    fn default() -> Self {
        Self {
            frame: 0,
            epoch: 0,
            tps: 60,
            metrics: Default::default(),
            frame_timing: Default::default(),
            frozen_frames: 0,
            // Grace from scenario liveness.timeout_s: short pauses OK,
            // true freezes caught. Injected in run_scenario before the
            // loop runs.
            frozen_grace_frames: 180,
            phantom_last_hash: None,
            phantom_frames_since_sample: 0,
            phantom_changed_frames: 0,
            phantom_consecutive_intervals: 0,
            phantom_dominant_consecutive_intervals: 0,
            phantom_grace_intervals: 0,
            saw_transform_entity: false,
            saw_ui_entity: false,
            ui_activity_this_frame: false,
            #[cfg(feature = "takeover")]
            ui_value_hash: None,
            phantom_ui_activity_since_sample: false,
            phantom_streak_detail: None,
            phantom_streak_reported: false,
            explorer_signal: None,
            frozen_streak_reported: false,
            pending_frozen_crossing: None,
            pending_phantom_crossing: None,
            phantom_probe_start_frame: None,
            runaway_extent_x: crate::oracles::DEFAULT_BOUNDS_EXTENT,
            runaway_extent_y: crate::oracles::DEFAULT_BOUNDS_EXTENT,
            runaway_extent_z: crate::oracles::DEFAULT_BOUNDS_EXTENT,
            runaway_outward: std::collections::HashMap::new(),
        }
    }
}

/// Explorer v2 frozen-world signal observed on a driver frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct ExplorerSignal {
    pub(super) frame: u64,
    pub(super) untried: u64,
    pub(super) recent_reaction: bool,
    /// The explorer emitted an action recently: input is still being
    /// actively probed even when every surface candidate has already
    /// been tried and none reacted.
    pub(super) recent_probe: bool,
    /// Driver frame of the last ingested action reaction, if any.
    pub(super) last_reaction_frame: Option<u64>,
}

/// Grace crossing waiting for the signal of its own frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct PendingFrozenCrossing {
    pub(super) frame: u64,
    pub(super) frozen_frames: u64,
    pub(super) stepping: Option<bool>,
    pub(super) crossed: bool,
}

/// Phantom-write crossing (or late gating escalation) waiting for the
/// signal of its own frame.
#[derive(Clone, Debug)]
pub(super) struct PendingPhantomCrossing {
    pub(super) frame: u64,
    pub(super) frames: u64,
    pub(super) detail: String,
    /// Idle-advisory wording kind, e.g. "phantom transform writes".
    pub(super) idle_kind: String,
    /// True for the grace crossing (which may report the idle advisory);
    /// false for a late gating escalation (gates only).
    pub(super) initial: bool,
}

/// Non-gating wall-time statistics per update.
#[derive(Default)]
pub(crate) struct FrameTimingStats {
    pub worst_ms: f64,
}

impl FrameTimingStats {
    pub fn observe(&mut self, value: f64) {
        self.worst_ms = self.worst_ms.max(value);
    }
}
// ---------------------------------------------------------------------------
// Main run loop
// ---------------------------------------------------------------------------

/// Whether the driver should stop polling the Leafwing declared
/// tier and LATCH the read. Polling stops only once the read is
/// worth keeping: a read with at least one NON-PAD row. A pad-only
/// InputMap at boot (the chord work made `read_declared` return its
/// rows) keeps the poll alive, so a keyboard InputMap spawned later
/// is still read. While polling continues, the latest read is kept
/// either way — the pad rows are real evidence and must reach
/// `PlaytestReport::lw_declared`.
#[cfg(feature = "input-readers")]
fn lw_should_capture(declared: &[crate::discovery::lw::LwDeclaration]) -> bool {
    declared
        .iter()
        .any(|row| !crate::discovery::lw::is_pad_row(row))
}

/// Whether a fresh Leafwing read REPLACES the kept one while
/// unlatched. ALWAYS while the kept read is EMPTY (nothing to lose:
/// main polled-and-stored every frame). Otherwise only a NON-SMALLER
/// read does: if the map despawns (or a transient empty read races
/// it), the rows already seen are real evidence and must survive to
/// the report; keeping the last non-empty read is monotone (a later
/// read is the same map's superset-or-equal in practice).
#[cfg(feature = "input-readers")]
fn lw_read_replaces(kept: usize, fresh: usize) -> bool {
    kept == 0 || fresh >= kept
}

/// Whether the loop STORES a fresh unlatched read, superseding the
/// kept rows. A fresh read bearing ANY non-pad row ALWAYS wins: it
/// is the latching keyboard/mouse evidence, and a stale larger pad
/// read must not eat it — a 1-row keyboard map arriving after a
/// 3-row pad map latches AND its rows reach the report. A pad-only
/// fresh read falls back to the size rule: the already-kept rows
/// are real evidence a smaller read must not erase.
#[cfg(feature = "input-readers")]
fn lw_fresh_read_wins(kept: usize, fresh: &[crate::discovery::lw::LwDeclaration]) -> bool {
    lw_should_capture(fresh) || lw_read_replaces(kept, fresh.len())
}

/// Explorer v2 replay: driver frames without a new archived place before
/// live exploration is considered stalled (3 s at 60 tps).
pub(super) const STALL_WINDOW_FRAMES: u64 = 180;

/// Explore auto-captures: frames between the bot's first reach of
/// a new place and the shot firing. The 2-frame default mirrors
/// [`MATCH_SETTLE_FRAMES`]: two frames for transient visuals
/// (flashes, wipes, the move's own landing shake) to drain before
/// the PNG freezes the moment, while staying inside the replay
/// liveness window so a stall-driven hand-back cannot orphan a
/// queued shot late in the run.
/// Wire sharing (r1 NIT 7, accepted residual): auto shots ride the
/// SAME one-in-flight readback wire as authored captures; when a
/// DUE authored capture appears during an in-flight auto readback
/// the authored retry wins the NEXT slot (index order favors
/// authored specs), but a readback already in flight cannot be
/// preempted. In the razor-thin end-of-run race this can cost an
/// authored capture its runway — an authored `capture_unfulfilled`
/// induced by auto traffic. The window is bounded by one readback
/// latency at run end; yielding the wire to authored specs over
/// the last N frames was judged not worth the added scheduler
/// state at this ceiling.
pub(super) const EXPLORE_CAPTURE_SETTLE_FRAMES: u64 = 2;
/// Explorer v2 replay: consecutive observed frames the target place key
/// must match before a replay counts as landed.
pub(super) const MATCH_SETTLE_FRAMES: u32 = 2;
/// Explorer v2 replay: frames after the replay prefix finishes within
/// which the target place must match; otherwise the entry is abandoned.
pub(super) const MATCH_TIMEOUT_FRAMES: u64 = 120;

/// Marker resource present while a replay episode is replaying its prefix
/// (before the target place matched). Scheduled oracles stand down while
/// it exists.
#[derive(Resource)]
pub(super) struct ReplayPrefixActive;

/// How one episode starts.
pub(super) enum EpisodePhase {
    /// Normal live exploration from the episode's first frame.
    Live { trigger_stall: bool },
    /// Replay `actions`, wait for `target`, then explore live.
    Replay {
        target: crate::input::archive::PlaceKey,
        actions: Vec<crate::input::action::Action>,
        /// Optional reflected-world snapshot for the opt-in restore path.
        #[cfg(feature = "snapshot")]
        snapshot: Option<crate::snapshot::WorldSnapshot>,
    },
    /// Confirmation probe: replay `actions` (the prefix without a
    /// reacted key/chord), wait for `target`, and stop. No live
    /// exploration, report or budget accounting.
    Confirm {
        target: crate::input::archive::PlaceKey,
        pre: crate::input::archive::PlaceKey,
        actions: Vec<crate::input::action::Action>,
    },
}

/// Per-episode driver configuration handed by the episode orchestrator.
pub(super) struct EpisodeConfig {
    /// Global driver frame at which this episode starts.
    pub frame_base: u64,
    /// Exclusive global frame budget end.
    pub end_frame: u64,
    /// Monotonic episode epoch (fresh-App namespace for entity keys).
    pub epoch: u64,
    /// Episode start phase.
    pub phase: EpisodePhase,
    /// Whether this run finalizes the report verdict/summary/issue gate
    /// (true for a standalone run; false for intermediate episodes whose
    /// reports are merged and finalized once by the episode driver).
    pub finalize: bool,
}

/// Per-episode carry state that must survive the fresh App boundary.
/// Oracle bookkeeping accumulates positive observations (matched
/// entities, first-held frames, open episode folders) so the final
/// run-end audit sees the whole run instead of only its last episode.
#[derive(Default)]
pub(super) struct EpisodeCarry {
    pub(super) oracle_books: Option<crate::held::HeldBooks>,
    pub(super) dangling: Option<crate::invariant_eval::DanglingRefSweep>,
    pub(super) progress: Option<crate::progress::ProgressRecorder>,
    pub(super) entities_observable: bool,
    /// Key/chord reaction claims awaiting replay confirmation.
    pub(super) reaction_claims: Vec<ReactionClaim>,
    /// Inputs backing the last explorer episode's coverage summary.
    pub(super) coverage_inputs: Option<CoverageInputs>,
}

/// One key/chord reaction credit awaiting confirmation: replay the
/// action prefix without the reacting action and see whether the new
/// target place is reached anyway (a timed transition, not the key).
pub(super) struct ReactionClaim {
    pub(super) candidate_key: String,
    /// Episode epoch that owns both the credit and the coverage it
    /// belongs to.
    pub(super) epoch: u64,
    pub(super) pre_place: crate::input::archive::PlaceKey,
    pub(super) target: crate::input::archive::PlaceKey,
    pub(super) prefix: Vec<crate::input::action::Action>,
    /// False for snapshot-restored episodes (the action prefix is
    /// incomplete, so a fresh-App input replay would probe another
    /// world); such claims stay unconfirmed and keep their credit.
    pub(super) confirmable: bool,
}

/// Inputs behind one episode's explorer coverage summary, retained so
/// the episode driver can rebuild it after replay confirmation.
pub(super) struct CoverageInputs {
    pub(super) epoch: u64,
    pub(super) places: usize,
    pub(super) seen: std::collections::BTreeMap<String, crate::input::surface::Evidence>,
    pub(super) tried: std::collections::BTreeSet<String>,
    pub(super) reacted: std::collections::BTreeSet<String>,
    pub(super) tried_kinds: std::collections::BTreeSet<&'static str>,
}

/// Per-emitted-action reaction bookkeeping: the state place before the
/// action and the first NEW state place observed while its window is
/// open (state/screen/digest, without action-scoped resource changes).
struct PendingActionContext {
    pre_place: crate::input::archive::PlaceKey,
    target_place: Option<crate::input::archive::PlaceKey>,
}

/// What ended an episode early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EpisodeSignal {
    /// Budget spent (or episode ran to its end).
    Completed,
    /// Confirmation probe finished: whether the target place and the
    /// pre-action place were reached without the removed action.
    ConfirmFinished {
        reached_target: bool,
        reached_pre: bool,
    },
    /// Live exploration stalled and a replay frontier is available.
    Stalled,
    /// A replay prefix timed out without matching.
    ReplayAbandoned,
    /// Opt-in snapshot restore failed verification: retry the same target
    /// with the ordinary input-replay path in a fresh App.
    #[cfg(feature = "snapshot")]
    SnapshotFallback,
}

/// Run one scenario against an already-built `App`.
///
/// Returns a structured report with violations, metrics, and action log.
/// Explorer v2: idle frames the driver waits after a reaction window
/// closes before emitting the next action, so the baseline rhythm
/// (reaction.rs's `BASELINE_LONG_RUN` is 3 frames) gets its quiet
/// frames between actions.
const EMIT_IDLE_GAP: u64 = 4;
/// Extra silence (frame margin) an explorer reaction counts as "recent"
/// for frozen_world beyond the grace window. A silent streak that starts
/// right after a reaction crosses the grace threshold at
/// `frozen_grace_frames + 1` frames, so a fixed window shorter than the
/// grace could never classify it as idle at the crossing; the effective
/// window is `frozen_grace_frames + FROZEN_RECENT_REACTION_FRAMES` (and
/// at least this value for short graces).
pub(super) const FROZEN_RECENT_REACTION_FRAMES: u64 = 300;

/// Explorer v2: idle frames before the FIRST emit — startup layout and
/// idle animation must settle before the detector can blame the first
/// action for them. Several `BASELINE_LONG_RUN`s
/// long.
pub(super) const EMIT_WARMUP_FRAMES: u64 = 12;

pub fn run_scenario(app: &mut App, scenario: &Scenario) -> Result<PlaytestReport, ScenarioError> {
    let mut archive = None;
    let config = EpisodeConfig {
        frame_base: 0,
        end_frame: u64::MAX,
        epoch: 0,
        phase: EpisodePhase::Live {
            trigger_stall: false,
        },
        finalize: true,
    };
    let mut carry = EpisodeCarry::default();
    let (report, _signal) = run_scenario_inner(app, scenario, config, &mut archive, &mut carry)?;
    Ok(report)
}

/// Apply the resolved ensure plan at T1. Shared by the plain loop's
/// `i == 0` branch and the settle prelude's pre-settle point — both
/// apply at the SAME semantic instant (after the first update, before
/// the next tick is driven or scored). Patch zero-select stays the
/// ONE apply-time rejection (gate 3, world-content); the caller turns
/// the error into the Rejected stub.
#[cfg(feature = "ensure")]
fn apply_ensure_plan(
    app: &mut App,
    plan: &[crate::ensure::ResolvedEntry],
) -> Result<crate::state::EnsuredBlock, ScenarioError> {
    let registry_arc = app
        .world()
        .get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
        .expect("AppTypeRegistry is seeded by App::new")
        .clone();
    let registry = registry_arc.read();
    crate::ensure::apply_entries(app.world_mut(), plan, &registry)
        .map_err(|e| ScenarioError::Rejected(format!("ensure application failed: {e}")))
}

pub(super) fn run_scenario_inner(
    app: &mut App,
    scenario: &Scenario,
    config: EpisodeConfig,
    archive_slot: &mut Option<crate::input::archive::Archive>,
    carry: &mut EpisodeCarry,
) -> Result<(PlaytestReport, EpisodeSignal), ScenarioError> {
    validate_scenario(scenario)?;
    let confirm_phase = matches!(&config.phase, EpisodePhase::Confirm { .. });
    #[cfg(feature = "snapshot")]
    let mut config = config;
    #[cfg(feature = "snapshot")]
    let snapshot_to_restore = match &mut config.phase {
        EpisodePhase::Replay { snapshot, .. } => snapshot.take(),
        EpisodePhase::Live { .. } | EpisodePhase::Confirm { .. } => None,
    };
    #[cfg(feature = "snapshot")]
    let snapshot_restore_mode = snapshot_to_restore.is_some();

    // Settle runs insert the pass-labelled resource before the first
    // update (before Startup). Non-settle plain runs deliberately do
    // NOT insert it: a resource entity would shift entity IDs and
    // progress counts relative to pre-settle reports, breaking the
    // bit-for-bit unchanged contract (absence means pass A).
    if scenario.settle_assets && app.world().get_resource::<ReplayPass>().is_none() {
        app.insert_resource(ReplayPass(Pass::A));
    }
    // Readiness hook (issue #299): harness-installed, Pending, BEFORE
    // the first update of settle-enabled runs. WITHIN one episode the
    // hook is insert-if-absent, so a snapshot restore that carries an
    // already-ready hook keeps it ready and the settle phase exits
    // quiet with zero additional updates. Each replay EPISODE builds a
    // fresh App (episodes.rs), so a fresh episode starts with a fresh
    // Pending hook — the game re-marks readiness there. Inert in
    // non-settle runs (the driver never reads it; game calls insert
    // on demand).
    if scenario.settle_assets {
        PlaytestSettleReady::insert_marked(app.world_mut());
    }

    // Issue-DB resolution (memo §2.1/2.5): the env-override +
    // UNNAMED-scenario combination is refused LOUDLY, before any
    // run cost is paid — identical digests from unnamed siblings
    // are indistinguishable after the fact, so prevention is the
    // only tool. A refusal is Rejected (config-error-shaped),
    // pointing at naming the scenario. The file itself loads
    // after the run (the gate needs the FINAL violation snapshot);
    // this pre-pass only refuses impossible combinations early.
    if !scenario.required {
        let explicit = std::env::var_os(crate::issues::ENV_ISSUES_FILE);
        if explicit.is_some() && scenario.name.is_none() {
            return Err(ScenarioError::Rejected(format!(
                "scenario must have a name before {} can be used: an \
                 unnamed scenario sharing one issues file collides at the \
                 fingerprint level. Add \"name\": \"...\" to the scenario",
                crate::issues::ENV_ISSUES_FILE
            )));
        }
    }

    // Own a drivable copy and compile the steering forms
    // (turn_to/aim_at_point) to raw deltas here, once: every
    // downstream consumer (the motion system, the cursor stream,
    // reports) sees the exact hand-authored-equivalent stream.
    let mut scenario = scenario.clone();
    // Steering compile touches the SINGULAR bot only (v1 rule 7:
    // multi-bot entries carry no mouse inputs — nothing to
    // compile for them).
    if let Some(bot) = scenario.bot.as_mut() {
        crate::motion_compile::compile_into_deltas(&mut bot.mouse_motion)?;
    }

    // Install global tracing subscriber (captures ERROR/WARN logs into the
    // run's violation buffer). The panic hook is installed separately below.
    sinks::ensure_global_subscriber();
    // While the bridge owns the `log` logger slot, the max level is
    // harness-owned state for the run: re-assert it to undo any
    // foreign log::set_max_level(Off) applied before the run (game
    // code, test frameworks). max_level is checked at emission sites,
    // so re-assert BEFORE setup (plugin finishing, census) and the
    // first frame; the loop re-asserts per tick for mid-run cases.
    sinks::assert_log_bridge_level();
    install_panic_hook();

    // Acquire the exclusive run buffer FIRST: everything after this
    // point (setup included — plugin finishing, hook invocation, system
    // registration) is attributable to this run. Concurrent or nested
    // run_scenario calls are rejected here, not blocked: a blocked
    // second caller would emit setup-phase events into OUR buffer
    // (misattribution), and a nested call from a worker thread of this
    // very app would deadlock the loop waiting for that worker. The
    // guard must outlive the catch_unwind so the unwinding loop's own
    // panic is captured before the run ends.
    let replay_phase = matches!(
        config.phase,
        EpisodePhase::Replay { .. } | EpisodePhase::Confirm { .. }
    );
    // Replay episodes suppress panic/log capture from BEFORE acquisition
    // so nothing emitted during App finish/cleanup, oracle installation
    // or the replay prefix (before the target place matches) can become a
    // finding. Live episodes keep the historical capture-on behavior.
    let _run_guard =
        sinks::try_acquire_run_suppressed(replay_phase).map_err(ScenarioError::Rejected)?;
    let _suppression_guard = replay_phase.then(sinks::suppress_capture_guard);
    sinks::set_capture_phase(sinks::CapturePhase::Setup);

    // Finish plugin building exactly like App::run would, bounded by a
    // wall-clock deadline so a plugin that never becomes ready fails as a
    // setup crash instead of spinning forever.
    let finish_deadline = std::time::Instant::now() + crate::driver::PLUGIN_READINESS_DEADLINE;
    let finish_result = {
        let _panic_owner = sinks::own_panic_output();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::driver::finish_plugins_until(app, finish_deadline)
        }))
    };
    let finish_error = match finish_result {
        Ok(Ok(())) => None,
        Ok(Err(msg)) => Some(msg),
        Err(_) => Some("setup panicked during plugin finish/cleanup".to_string()),
    };
    if let Some(msg) = finish_error {
        let drained = sinks::drain();
        return Ok((
            setup_crash_report(&scenario, drained, &msg, "setup"),
            EpisodeSignal::Completed,
        ));
    }

    // Wrap the app's fallback error handler only after plugin build/finish so
    // a handler installed during game setup is what gets wrapped. Restoration
    // is explicit after the guarded scope below (no raw-pointer guard).
    let restoration = crate::system_error::install(app);
    let crash_scenario = scenario.clone();
    // Crash phase label: setup until the settle prelude or recorded loop
    // actually starts, prelude during zero-delta settle updates, run once
    // the recorded tick loop begins, finalize during post-loop report
    // assembly. Shared with the outer catch so status and violation phase
    // agree.
    let run_phase = std::cell::Cell::new("setup");
    let guarded_result = {
        let _panic_owner = sinks::own_panic_output();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_scenario_guarded(
                app,
                scenario,
                config,
                confirm_phase,
                #[cfg(feature = "snapshot")]
                snapshot_to_restore,
                #[cfg(feature = "snapshot")]
                snapshot_restore_mode,
                archive_slot,
                carry,
                &run_phase,
            )
        }))
    };
    crate::system_error::restore(app, restoration);
    match guarded_result {
        Ok(result) => result,
        Err(_) => {
            let drained = sinks::drain();
            let phase = run_phase.get();
            Ok((
                setup_crash_report(
                    &crash_scenario,
                    drained,
                    &format!("{phase} panicked"),
                    phase,
                ),
                EpisodeSignal::Completed,
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_scenario_guarded(
    app: &mut App,
    scenario: Scenario,
    config: EpisodeConfig,
    confirm_phase: bool,
    #[cfg(feature = "snapshot")] snapshot_to_restore: Option<crate::snapshot::WorldSnapshot>,
    #[cfg(feature = "snapshot")] snapshot_restore_mode: bool,
    archive_slot: &mut Option<crate::input::archive::Archive>,
    carry: &mut EpisodeCarry,
    run_phase: &std::cell::Cell<&'static str>,
) -> Result<(PlaytestReport, EpisodeSignal), ScenarioError> {
    let ctx = RunCtx::setup(
        app,
        scenario,
        config,
        confirm_phase,
        #[cfg(feature = "snapshot")]
        snapshot_to_restore,
        #[cfg(feature = "snapshot")]
        snapshot_restore_mode,
        archive_slot,
        carry,
        run_phase,
    )?;
    let mut ctx = ctx;
    ctx.drive(app);
    ctx.finalize(app)
}

/// Loop-local bookkeeping owned alongside the run context between
/// setup and finalization.
struct LoopState {
    explorer_bot: bool,
    reaction_detector: crate::input::reaction::ReactionDetector,
    scheduler: crate::input::scheduler::Scheduler,
    place_tracker: crate::input::archive::PlaceTracker,
    explorer_seed: u64,
    learned_policy: Option<crate::input::learned::LearnedPolicy>,
    pending_learned: Option<(
        crate::input::learned::PolicyStateKey,
        String,
        crate::input::surface::Evidence,
    )>,
    ingested: usize,
    explorer_seen: std::collections::BTreeMap<String, crate::input::surface::Evidence>,
    explorer_places: std::collections::BTreeSet<u64>,
    explorer_last_reaction_frame: Option<u64>,
    explorer_last_probe_frame: Option<u64>,
    action_contexts: std::collections::VecDeque<PendingActionContext>,
    last_new_place_frame: u64,
    replay_prefix: Option<ReplayPrefix>,
    replay_landed_frame: Option<u64>,
    config_phase_target: Option<crate::input::archive::PlaceKey>,
    allow_stall: bool,
    explorer_learned: std::collections::BTreeSet<Vec<usize>>,
    tiers: super::explorer::ExplorerTiers,
    code_chords_pads: super::explorer::ExplorerChordsPads,
    settle_abort: bool,
    witness_complete_at: Option<u64>,
    #[cfg(feature = "ensure")]
    ensure_pending: bool,
    #[cfg(feature = "takeover")]
    recapture_next: bool,
    #[cfg(feature = "input-readers")]
    lw_declared_captured: bool,
    #[cfg(feature = "input-readers")]
    bei_declared_captured: bool,
}

/// Result of one driver phase step.
enum StepOutcome<T> {
    Continue(T),
    Break,
    Stop,
}

/// Owned per-run state and bookkeeping. Separating setup, each driven
/// update, observation, and finalization keeps the loop's state in one
/// owned value instead of hoisting run bookkeeping through `RefCell`/`Cell`
/// across a single enclosing `catch_unwind`.
struct RunCtx<'a> {
    scenario: Scenario,
    config: EpisodeConfig,
    confirm_phase: bool,
    #[cfg(feature = "snapshot")]
    snapshot_to_restore: Option<crate::snapshot::WorldSnapshot>,
    #[cfg(feature = "snapshot")]
    snapshot_restore_mode: bool,
    archive_slot: &'a mut Option<crate::input::archive::Archive>,
    carry: &'a mut EpisodeCarry,
    run_phase: &'a std::cell::Cell<&'static str>,
    tps: u64,
    capability_census: crate::discovery::census::CapabilityCensus,
    oracles: Vec<Box<dyn crate::oracle::Oracle>>,
    record_digest: bool,
    input_trace: Vec<crate::state::InputTraceEntry>,
    episode_start_frame: u64,
    total_ticks: u64,
    start: std::time::Instant,
    settle_outcome: Option<crate::state::SettleOutcome>,
    state_trace: Option<crate::discovery::state_trace::StateTraceRecorder>,
    #[cfg(feature = "input-readers")]
    lw_declared: Vec<crate::discovery::lw::LwDeclaration>,
    #[cfg(feature = "input-readers")]
    lw_tap_stats: Vec<crate::discovery::lw::LwTapStats>,
    #[cfg(feature = "input-readers")]
    bei_declared: Vec<crate::discovery::bei::BeiDeclaration>,
    #[cfg(feature = "input-readers")]
    bei_run_stats: Vec<crate::discovery::bei::BeiRunStat>,
    #[cfg(feature = "takeover")]
    ui_surface_tracker: crate::discovery::ui_surface::UiSurfaceTracker,
    #[cfg(feature = "takeover")]
    ui_recapture_interval: u64,
    #[cfg(feature = "takeover")]
    entities_on_screen_latest: Option<crate::discovery::entities_on_screen::EntitiesOnScreenDump>,
    #[cfg(feature = "screen")]
    capture_rig_attached: bool,
    #[cfg(feature = "screen")]
    capture_rig: crate::discovery::capture_rig::CaptureRig,
    #[cfg(feature = "screen")]
    capture_engine: Option<crate::discovery::captures::CaptureEngine>,
    #[cfg(feature = "ensure")]
    ensure_plan: Option<Vec<crate::ensure::ResolvedEntry>>,
    #[cfg(feature = "ensure")]
    ensured_echo: Option<crate::state::EnsuredBlock>,
    #[cfg(feature = "ensure")]
    ensure_apply_error: Option<ScenarioError>,
    explorer_archive: Option<crate::input::archive::Archive>,
    coverage_summary: Option<crate::state::CoverageSummary>,
    learned_summary: Option<crate::state::LearnedSummary>,
    replay_phase: bool,
    snapshot_restored: bool,
    trigger_stall: bool,
    episode_signal: EpisodeSignal,
    stalled_at_budget_end: bool,
    replay_abandoned_at_budget_end: bool,
    issued_explore_captures: u32,
    crash_detected: bool,
}

/// Drive one `app.update()` under the per-update panic boundary. A panic
/// is captured by the installed hook and the caller stops driving this
/// app; later updates are never attempted.
fn catch_update(app: &mut App) -> bool {
    let _panic_owner = sinks::own_panic_output();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.update())).is_ok()
}

impl<'a> RunCtx<'a> {
    #[allow(clippy::too_many_arguments)]
    fn setup(
        app: &mut App,
        scenario: Scenario,
        config: EpisodeConfig,
        confirm_phase: bool,
        #[cfg(feature = "snapshot")] snapshot_to_restore: Option<crate::snapshot::WorldSnapshot>,
        #[cfg(feature = "snapshot")] snapshot_restore_mode: bool,
        archive_slot: &'a mut Option<crate::input::archive::Archive>,
        carry: &'a mut EpisodeCarry,
        run_phase: &'a std::cell::Cell<&'static str>,
    ) -> Result<RunCtx<'a>, ScenarioError> {
        if let Some(seed) = scenario.schedule_shuffle_seed {
            apply_schedule_shuffle_seed(app, seed)?;
        }
        if scenario.single_threaded {
            force_single_threaded(app)?;
        }

        let tps = scenario.tps as u64;
        // Frozen-world grace derives from the scenario's liveness timeout:
        // one source of truth, honoring liveness.timeout_s. Checked conversion
        // (validation already bounds timeout_s to duration_s).
        let frozen_grace_frames =
            crate::scenario::seconds_to_ticks_ceil(scenario.liveness.timeout_s, scenario.tps)
                .ok_or_else(|| {
                    ScenarioError::Rejected(format!(
                        "liveness.timeout_s {} cannot be represented as a tick count",
                        scenario.liveness.timeout_s
                    ))
                })?
                .max(1);
        // Phantom-write grace: same one source of truth (liveness.timeout_s),
        // expressed in interval units — a phantom regime must persist as
        // long as a true freeze would before it is called out.
        let phantom_grace_intervals =
            frozen_grace_frames.div_ceil(RunState::PHANTOM_INTERVAL_FRAMES);
        // Runaway bounds gate: fold the DECLARED nodes_in_bounds boxes
        // into the oracle's effective extents once, up front (the oracle
        // reads RunState, never the invariants).
        let [runaway_x, runaway_y, runaway_z] = RunState::runaway_bounds_extents(&scenario);
        app.insert_resource(ScenarioResource(Arc::new(scenario.clone())));
        app.insert_resource(RunState {
            frame: config.frame_base,
            epoch: config.epoch,
            tps,
            frozen_grace_frames,
            phantom_grace_intervals,
            runaway_extent_x: runaway_x,
            runaway_extent_y: runaway_y,
            runaway_extent_z: runaway_z,
            ..Default::default()
        });
        app.insert_resource(RunViolations::default());
        // Delivery-trace ledger (B1 cheap tier): seeded like
        // RunViolations, drained by the driver loop.
        app.insert_resource(InputDeliveryLedger::default());

        if scenario.simulated_time {
            app.insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f64(1.0 / tps as f64),
            ));
        }

        // Input channels the bots write, registered even on apps that
        // never set up input (see `crate::input`).
        crate::input::prepare_channels(app);
        // Some game/input code expects a Time resource; minimal apps may lack one.
        if app.world().get_resource::<Time>().is_none() {
            app.insert_resource(Time::<()>::default());
        }

        // Load-time capability census (default-on, milliseconds-cheap,
        // in-process). It runs before bot/oracle registration below, and
        // the input-signal seeding above cannot inflate counts: every
        // seeded type (`KeyboardInput`, `ButtonInput<..>`, `Time`, ...)
        // lives under an engine `bevy_*` path the census's ownership filter
        // already excludes. Structurally neutral (pinned in
        // tests/it/census.rs); the one-line summary goes to stderr, full
        // rows ride in the report artifact.
        let capability_census = if confirm_phase {
            crate::discovery::census::CapabilityCensus::default()
        } else {
            let census = crate::discovery::census::run_capability_census(app);
            eprintln!("{}", census.summary_line());
            census
        };

        // Register bot + oracle systems once. The keyboard modifier state
        // is RESET each run so a previous run's held Shift cannot leak
        // into a fresh scenario's logical-key case mapping.
        app.init_resource::<ScheduledHoldState>();
        app.init_resource::<MouseHoldState>();
        app.init_resource::<GamepadHoldState>();
        app.insert_resource(KeyboardModifierState::default());
        app.insert_resource(CursorInputResource::default());
        // BEI-declared key surface bridge (see [`BeiKeySurface`]).
        #[cfg(feature = "input-readers")]
        app.insert_resource(BeiKeySurface::default());
        app.insert_resource(crate::invariant_eval::ScenarioInvariants(
            scenario.invariants.clone(),
        ));
        // The oracles judged around each frame, in the order their hooks
        // run (see `crate::oracle`); each sets up its own bookkeeping.
        let mut oracles = crate::oracle::oracles(&scenario);
        for oracle in &mut oracles {
            oracle.install(app, &scenario);
        }
        if let Some(books) = carry.oracle_books.take() {
            books.restore(app.world_mut());
        }
        if let Some(mut sweep) = carry.dangling.take() {
            sweep.begin_episode();
            for oracle in &mut oracles {
                if oracle.dangling_sweep().is_some() {
                    oracle.put_dangling_sweep(sweep);
                    break;
                }
            }
        }
        if let Some(recorder) = carry.progress.take() {
            app.insert_resource(recorder);
        }
        if scenario.record_digest {
            // Opt-in per-frame state digest recording. Cheap when present
            // (a few queries + a reflection walk per frame), zero cost when
            // the resource is absent.
            app.insert_resource(crate::digest::StateDigestRecorder::default());
        }

        // Input injection belongs in PreUpdate before Bevy's InputSystems
        // translation (engine systems under InputPlugin, the fallback
        // translators otherwise), so game systems in FixedUpdate and Update
        // observe the same-frame state.
        app.add_systems(
            PreUpdate,
            (
                // While an `ActionQueue` exists it owns the input devices:
                // the bots below stand down, so no two writers share a
                // held button, the cursor or the pad.
                (
                    scripted_bot_system.run_if(is_scripted_bot),
                    scripted_mouse_system,
                    scripted_motion_system,
                    scripted_scroll_system,
                    scripted_gamepad_system,
                )
                    .chain()
                    .run_if(not(resource_exists::<crate::input::deliver::ActionQueue>))
                    // Settle prelude (issue #299): no inputs are emitted
                    // during the unrecorded pre-frame-0 settle updates.
                    .run_if(not(resource_exists::<SettlePreludeActive>)),
                // Passive guard, as in every bot it replaces: the promise
                // is "emit no inputs", release tails included.
                crate::input::deliver::deliver_actions_system
                    .run_if(resource_exists::<crate::input::deliver::ActionQueue>)
                    // Fleets carry no singular bot (`single_bot()` would
                    // panic, and run conditions are all evaluated).
                    .run_if(|scenario: Res<ScenarioResource>| {
                        !scenario.0.bot.as_ref().is_some_and(|bot| bot.passive)
                    })
                    // Settle prelude (issue #299): no input delivery
                    // during the unrecorded pre-frame-0 settle updates.
                    .run_if(not(resource_exists::<SettlePreludeActive>)),
            )
                .before(bevy_input::InputSystems),
        );
        app.add_systems(
            Update,
            (frozen_world_oracle_system,)
                .run_if(not(resource_exists::<ReplayPrefixActive>))
                // Settle prelude (issue #299): no oracle observation
                // or bookkeeping during the unrecorded pre-frame-0
                // settle updates.
                .run_if(not(resource_exists::<SettlePreludeActive>)),
        );

        // Per-frame RECORDERS (state digest) are NOT
        // scheduled systems: they are invoked by the driver loop directly
        // after `app.update()` returns. No schedule placement — not even
        // `Last` — can guarantee ordering relative to the game's OWN
        // systems (a game may register mutating systems in `Last` too),
        // so the only guaranteed end-of-frame observation point is outside
        // all schedules. Recording here means the series capture the fully
        // settled post-update world every frame, including the final frame.
        let record_digest = scenario.record_digest;
        // Delivery trace (B1 cheap tier): the settled trace series.
        let input_trace: Vec<crate::state::InputTraceEntry> = Vec::new();

        // UI liveness watcher must observe this frame's changes BEFORE the
        // oracle consumes them. Registered separately so the whole system
        // (and its bevy_ui dependency) compiles away when the feature is off.
        #[cfg(feature = "takeover")]
        app.add_systems(
            Update,
            ui_liveness_system
                .before(frozen_world_oracle_system)
                // Settle prelude (issue #299): no UI-liveness bookkeeping
                // during the unrecorded pre-frame-0 settle updates.
                .run_if(not(resource_exists::<SettlePreludeActive>)),
        );

        let episode_start_frame = config.frame_base;
        let duration_ticks =
            crate::scenario::seconds_to_ticks_ceil(scenario.duration_s, scenario.tps).ok_or_else(
                || {
                    ScenarioError::Rejected(format!(
                        "duration_s {} cannot be represented as a tick count",
                        scenario.duration_s
                    ))
                },
            )?;
        let mut total_ticks = duration_ticks
            .saturating_sub(episode_start_frame)
            .min(config.end_frame.saturating_sub(episode_start_frame));
        if confirm_phase {
            // Confirmation probes wait out the full match timeout so a
            // non-matching prefix ends as an explicit timeout, not the
            // short scenario budget's Completed.
            total_ticks = MATCH_TIMEOUT_FRAMES + 4;
        }
        // Wall-clock run budget/`wall_time_s` origin. The settle prelude
        // re-bases it after the prelude: settle time must not inflate
        // `wall_time_s` or any wall-budget consumption (r1 D2), and a
        // slow settle must not pre-spend the run's wall-clock patience.
        let start = std::time::Instant::now();
        // Settle-prelude outcome (issue #299), kept on the owned run
        // context so the report can read it after the prelude.
        let settle_outcome: Option<crate::state::SettleOutcome> = None;

        // State trace: recorder systems go into every OnEnter/OnExit/
        // OnTransition schedule BEFORE the first update (so the initial
        // OnEnter is captured); resource change ticks are sampled between
        // frames. Kept on the owned run context so a panicking run still
        // reports the partial trace.
        //
        // Settle runs (issue #299) install AFTER the prelude instead
        // (inside the run closure): the settle window is unrecorded —
        // states entered and resources written during settle must never
        // appear in the trace, and the trace's change-tick baseline must
        // be the settled world.
        let state_trace = (!scenario.settle_assets)
            .then(|| crate::discovery::state_trace::StateTraceRecorder::install(app));

        // Leafwing declared-tier capture + intent-tap (`input-readers`). Runs
        // as a driver-loop recorder (like the digest), never a scheduled
        // system — it must not appear in the game's schedule or the
        // capability census. Declarations are read once the first
        // NON-PAD row exists (pad-only maps keep the poll alive for a
        // keyboard map spawned later — `lw_should_capture`), and held
        // for the whole run; the tap observes every frame.
        #[cfg(feature = "input-readers")]
        let lw_declared: Vec<crate::discovery::lw::LwDeclaration> = Vec::new();
        #[cfg(feature = "input-readers")]
        let lw_tap_stats: Vec<crate::discovery::lw::LwTapStats> = Vec::new();
        // BEI declared tier (`input-readers`): same recorder doctrine as
        // the lw reader above — declarations captured ONCE at the
        // first frame where BEI state exists, taps observed post-
        // update every frame, run evidence absorbed per frame.
        #[cfg(feature = "input-readers")]
        let bei_declared: Vec<crate::discovery::bei::BeiDeclaration> = Vec::new();
        #[cfg(feature = "input-readers")]
        let bei_run_stats: Vec<crate::discovery::bei::BeiRunStat> = Vec::new();

        // Declared UI surface capture (`takeover`). Same recorder
        // doctrine as the lw capture above: invoked from the driver loop,
        // never a scheduled system — it must not appear in the game's
        // schedule or the capability census. FIRST capture on
        // the first settled frame (layout-dependent surfaces need one
        // `app.update()` so ComputedNode/UiStack exist), then RE-CAPTURED
        // periodically (`UiSurfaceTracker::recapture_interval`, ~twice a
        // second) so surfaces spawned mid-run (menus, dialogs, tooltips)
        // join the report snapshot — the snapshot-in-time blind spot this
        // replaces. Each recapture's entity-set deltas are recorded as
        // notes (refusal over silence, bounded — see UiSurfaceTracker).
        #[cfg(feature = "takeover")]
        let ui_surface_tracker = crate::discovery::ui_surface::UiSurfaceTracker::default();
        #[cfg(feature = "takeover")]
        let ui_recapture_interval =
            crate::discovery::ui_surface::UiSurfaceTracker::recapture_interval(tps);
        // Measured entity-to-pixel projection (`takeover`): rides
        // the SAME recapture cadence as `ui_surface_tracker` above —
        // captured on every boundary the enumeration observes, so
        // mid-run spawns join the latest snapshot (informational
        // only; see src/discovery/entities_on_screen.rs).
        #[cfg(feature = "takeover")]
        let entities_on_screen_latest: Option<
            crate::discovery::entities_on_screen::EntitiesOnScreenDump,
        > = None;

        // Screen-liveness capture rig (`screen`): owned by the run context
        // so a panicking run still reports partial captures, gated by render
        // sub-app presence AND the rig's own world-side prerequisites
        // (the `Assets<Image>` store). The rig SPAWNS entities mid-run
        // (probe camera, capture requests, observer) — all
        // marker-tagged, census-invisible — so its tick hook must stay
        // OUTSIDE the App::update call itself: between-tick driver-loop
        // placement only, after all schedules.
        #[cfg(feature = "screen")]
        let capture_rig_attached = crate::discovery::capture_rig::render_sub_app_present(app)
            && crate::discovery::capture_rig::CaptureRig::attachable(app.world());
        #[cfg(feature = "screen")]
        let mut capture_rig = crate::discovery::capture_rig::CaptureRig::new();

        // Walkthrough capture engine (`screen`): one engine
        // per run, ALWAYS constructed when the scenario authors
        // captures — even renderless (the engine-absence boundary is a
        // `capture_unfulfilled` finding, never silence and never a
        // crash: D6a). The engine shares the liveness rig's observer
        // and channel (D2-i: one wire, purpose discrimination at
        // pairing); its own target image is private, so the cadence
        // never blocks it and vice versa (NG-4 precedence by
        // construction). Sticky retry (D2-ii): a due authored request
        // re-attempts every tick until served; adjacency queues, never
        // drops.
        #[cfg(feature = "screen")]
    let capture_engine = (!confirm_phase
        && (!scenario.captures.is_empty() || scenario.explore_captures.is_some()))
    .then(
        || -> Result<crate::discovery::captures::CaptureEngine, crate::scenario::ScenarioError> {
            // on_event load resolution (memo-locked, M1-GENERIC): the
            // short names resolve against registered `Messages<T>`
            // channels BEFORE the engine exists and BEFORE the first
            // tick. Unresolvable (typo/absent/ambiguous) and masked-
            // names failures return a STRUCTURED run-start rejection
            // (load-time honesty: the author learns at run start,
            // never from a silently missing PNG); armed watches print
            // the twinned census arming line (resolved path +
            // detection plan) so feedback is earliest and the census
            // cannot drift from the mechanism.
            // Index-aligned with the specs (None = not an on_event
            // capture; watch_events indexes by spec position).
            let mut event_watches: Vec<Option<crate::discovery::captures::EventWatch>> =
                scenario.captures.iter().map(|_| None).collect();
            // Belt-and-braces (round-3 review): walk the resource
            // table ONLY when an on_event capture needs it — in a
            // masked build, frame/on_transition-only scenarios must
            // not trip the masked-names diagnostic (unreachable from
            // the harness graph itself, which unifies bevy_ecs/debug
            // on, but the boundary belongs at the requirement).
            if scenario.captures.iter().any(|cap| cap.on_event.is_some()) {
                let channels = crate::discovery::captures::registered_message_channels(app.world())
                    .map_err(|why| crate::scenario::ScenarioError::Rejected(why.to_string()))?;
                for (index, cap) in scenario.captures.iter().enumerate() {
                    let Some(short_name) = cap.on_event.as_deref() else {
                        continue;
                    };
                    let watch =
                        crate::discovery::captures::resolve_event_short_name(&channels, short_name)
                            .and_then(|channel| {
                                crate::discovery::captures::arm_event_watch(app.world(), channel)
                            });
                    match watch {
                        Ok(watch) => {
                            eprintln!(
                                "bevy_playtest: on_event '{}': wrapped resource tick-watch on {}",
                                short_name, watch.full_path
                            );
                            event_watches[index] = Some(watch);
                        }
                        Err(why) => {
                            // Structured run-start rejection, naming the
                            // tag: the author may have several on_event
                            // captures and must know WHICH one.
                            return Err(crate::scenario::ScenarioError::Rejected(format!(
                                "capture '{}' — on_event resolution failed: {why}",
                                cap.tag
                            )));
                        }
                    }
                }
            }
            Ok(crate::discovery::captures::CaptureEngine::new(
                &scenario,
                scenario.name.as_deref(),
                event_watches,
            ))
        },
    )
    .transpose()?;
        // (Run-start resolution errors propagate above: an on_event
        // capture with an unresolvable short name rejects the run
        // BEFORE the first tick — load-time honesty.)
        // B1 (round-1 review): the authored-capture wire needs the
        // global ScreenshotCaptured observer REGARDLESS of the 2D
        // cadence gate — Camera3D-only apps never open that gate, and
        // without an observer their authored readbacks fire into a
        // world with no listener and vanish. Demand the observer
        // up-front (idempotent) whenever captures are authored and
        // the rig is attachable; the 2D probe camera stays lazy and
        // cadence-gated.
        #[cfg(feature = "screen")]
        if capture_engine.is_some() && capture_rig_attached {
            capture_rig.ensure_observer(app.world_mut());
        }

        // Run-start ensure resolution (Q5 gate 2): resolve + hydrate
        // EVERY entry against the run's own registry BEFORE the tick
        // loop — union-or-nothing. Any failure rejects the run naming
        // the entry, applying NOTHING (belt-and-braces with lint: the
        // run boot's registry can diverge from lint's warm-up boot,
        // R1-3/R1-8).
        #[cfg(feature = "ensure")]
        let ensure_plan: Option<Vec<crate::ensure::ResolvedEntry>> = match &scenario.ensure {
            Some(ensure) => {
                let registry_arc = app
                    .world()
                    .get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
                    .expect("AppTypeRegistry is seeded by App::new")
                    .clone();
                let registry = registry_arc.read();
                Some(
                    crate::ensure::resolve_entries(ensure, &registry).map_err(|e| {
                        ScenarioError::Rejected(format!("ensure resolution failed: {e}"))
                    })?,
                )
            }
            None => None,
        };
        // T1 seed application state: the flag flips after the i=0
        // iteration applies the plan (between frame 0 and tick 1 —
        // post-Startup, pre-scored-frames, sec. 13.2).
        #[cfg(feature = "ensure")]
        let ensured_echo: Option<crate::state::EnsuredBlock> = None;
        #[cfg(feature = "ensure")]
        let ensure_apply_error: Option<ScenarioError> = None;
        // Explorer v2 place archive (recorder doctrine: driver-side state
        // beside the loop, present only for explorer bot runs).
        let explorer_archive = archive_slot.take().map(Some).unwrap_or_else(|| {
            scenario
                .bot
                .as_ref()
                .is_some_and(|b| b.bot_type == BotType::Explorer && !b.passive)
                .then(crate::input::archive::Archive::default)
        });
        // Kept on the run context so a panicking explorer run still
        // reports the coverage accrued before the crash.
        let coverage_summary: Option<crate::state::CoverageSummary> = None;
        let learned_summary: Option<crate::state::LearnedSummary> = None;
        let replay_phase = matches!(
            config.phase,
            EpisodePhase::Replay { .. } | EpisodePhase::Confirm { .. }
        );
        let snapshot_restored = {
            #[cfg(feature = "snapshot")]
            {
                snapshot_restore_mode
            }
            #[cfg(not(feature = "snapshot"))]
            {
                false
            }
        };
        let trigger_stall = matches!(
            config.phase,
            EpisodePhase::Live {
                trigger_stall: true
            }
        );
        if replay_phase {
            app.insert_resource(ReplayPrefixActive);
        }
        let episode_signal = EpisodeSignal::Completed;
        let stalled_at_budget_end = false;
        let replay_abandoned_at_budget_end = false;
        // Explore auto-captures ISSUED this run are kept beside the loop so
        // the report can read the count even for shots that never landed —
        // no row exists for them.
        let issued_explore_captures = 0u32;
        Ok(RunCtx {
            scenario,
            config,
            confirm_phase,
            #[cfg(feature = "snapshot")]
            snapshot_to_restore,
            #[cfg(feature = "snapshot")]
            snapshot_restore_mode,
            archive_slot,
            carry,
            run_phase,
            tps,
            capability_census,
            oracles,
            record_digest,
            input_trace,
            episode_start_frame,
            total_ticks,
            start,
            settle_outcome,
            state_trace,
            #[cfg(feature = "input-readers")]
            lw_declared,
            #[cfg(feature = "input-readers")]
            lw_tap_stats,
            #[cfg(feature = "input-readers")]
            bei_declared,
            #[cfg(feature = "input-readers")]
            bei_run_stats,
            #[cfg(feature = "takeover")]
            ui_surface_tracker,
            #[cfg(feature = "takeover")]
            ui_recapture_interval,
            #[cfg(feature = "takeover")]
            entities_on_screen_latest,
            #[cfg(feature = "screen")]
            capture_rig_attached,
            #[cfg(feature = "screen")]
            capture_rig,
            #[cfg(feature = "screen")]
            capture_engine,
            #[cfg(feature = "ensure")]
            ensure_plan,
            #[cfg(feature = "ensure")]
            ensured_echo,
            #[cfg(feature = "ensure")]
            ensure_apply_error,
            explorer_archive,
            coverage_summary,
            learned_summary,
            replay_phase,
            snapshot_restored,
            trigger_stall,
            episode_signal,
            stalled_at_budget_end,
            replay_abandoned_at_budget_end,
            issued_explore_captures,
            crash_detected: false,
        })
    }

    /// Run the settle prelude, frame loop, and per-frame observation inside
    /// one panic boundary. An update panic is caught per update inside
    /// [`Self::drive_loop`]; any panic outside that narrow boundary stops
    /// driving and yields the same crash-finalization path as before.
    fn drive(&mut self, app: &mut App) {
        let _panic_owner = sinks::own_panic_output();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.drive_loop(app);
        }));
        if result.is_err() {
            self.crash_detected = true;
        }
    }

    fn init_loop_state(&mut self, app: &mut App) -> LoopState {
        let Self {
            scenario,
            config,
            #[cfg(feature = "snapshot")]
            snapshot_restore_mode,
            episode_start_frame,
            explorer_archive,
            trigger_stall,
            #[cfg(feature = "ensure")]
            ensure_plan,
            ..
        } = self;
        let episode_start_frame = *episode_start_frame;
        #[cfg(feature = "snapshot")]
        let snapshot_restore_mode = *snapshot_restore_mode;
        let trigger_stall = *trigger_stall;
        // Explorer v2 (the scheduler bot): driver-side state, no ECS.
        // The reaction detector and the scheduler sit beside the loop
        // (the recorder doctrine: frame numbers match the driver's),
        // and the bot owns the devices through the ActionQueue from
        // before the first frame — the old bots stand down (their run
        // conditions are false for BotType::Explorer, and the queue
        // exists for the whole run anyway).
        let explorer_bot = scenario
            .bot
            .as_ref()
            .is_some_and(|b| b.bot_type == BotType::Explorer && !b.passive);
        let reaction_detector = crate::input::reaction::ReactionDetector::default();
        let scheduler = crate::input::scheduler::Scheduler::default();
        let mut place_tracker = crate::input::archive::PlaceTracker::default();
        let policy = scenario
            .bot
            .as_ref()
            .map(|b| b.policy)
            .unwrap_or(crate::scenario::BotPolicy::Scheduler);
        let explorer_seed = scenario.bot.as_ref().map(|b| b.seed).unwrap_or_default();
        let learned_policy = (explorer_bot && policy == crate::scenario::BotPolicy::Learned)
            .then(|| crate::input::learned::LearnedPolicy::new(explorer_seed));
        let pending_learned: Option<(
            crate::input::learned::PolicyStateKey,
            String,
            crate::input::surface::Evidence,
        )> = None;
        let ingested = 0usize;
        // Explorer v2 coverage bookkeeping (harness-only; never feeds
        // back into the bot's actions or the reaction detector).
        let explorer_seen: std::collections::BTreeMap<String, crate::input::surface::Evidence> =
            std::collections::BTreeMap::new();
        let explorer_places: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
        let explorer_last_reaction_frame: Option<u64> = None;
        let explorer_last_probe_frame: Option<u64> = None;
        let action_contexts: std::collections::VecDeque<PendingActionContext> =
            std::collections::VecDeque::new();
        // Explorer v2 replay bookkeeping: last frame a new place was
        // archived (stall detection), and the replay prefix state (None
        // outside a replay prefix).
        let last_new_place_frame = episode_start_frame;
        let replay_prefix: Option<ReplayPrefix> = match &config.phase {
            EpisodePhase::Replay {
                target, actions, ..
            } => Some(ReplayPrefix {
                target: *target,
                pre_place: None,
                pre_seen: false,
                #[cfg(feature = "snapshot")]
                actions: if snapshot_restore_mode {
                    std::collections::VecDeque::new()
                } else {
                    std::collections::VecDeque::from(actions.clone())
                },
                #[cfg(not(feature = "snapshot"))]
                actions: std::collections::VecDeque::from(actions.clone()),
                match_streak: 0,
                delivered_frame: None,
                prefix_done_frame: None,
                finished: false,
            }),
            EpisodePhase::Confirm {
                target,
                pre,
                actions,
            } => Some(ReplayPrefix {
                target: *target,
                pre_place: Some(*pre),
                pre_seen: false,
                actions: std::collections::VecDeque::from(actions.clone()),
                match_streak: 0,
                delivered_frame: None,
                prefix_done_frame: None,
                finished: false,
            }),
            EpisodePhase::Live { .. } => None,
        };
        let replay_landed_frame: Option<u64> = None;
        let config_phase_target: Option<crate::input::archive::PlaceKey> = match &config.phase {
            EpisodePhase::Replay { target, .. } | EpisodePhase::Confirm { target, .. } => {
                Some(*target)
            }
            EpisodePhase::Live { .. } => None,
        };
        let allow_stall = trigger_stall
            || matches!(config.phase, EpisodePhase::Replay { .. }) && config_phase_target.is_some();
        // Archetypes whose clicks reacted, for the surface's Learned
        // tier, fed by the scheduler's reaction records.
        let explorer_learned: std::collections::BTreeSet<Vec<usize>> =
            std::collections::BTreeSet::new();
        // Surface inputs, fixed for the run. With a declared raw
        // surface, its keys are the Declared (authored) tier; without
        // one, NOTHING is declared: the generic WASD/arrows backbone
        // goes to the blind tier instead, so the source-scanned Code
        // keys the game really reads keep outranking generic guesses.
        // Mouse buttons default to the three standard ones.
        let declared = scenario.bot.as_ref().and_then(|b| b.raw_surface.as_ref());
        // The source scan runs once, and only when the code tier is
        // used (an explorer without declared keys): its keys, chords
        // and gamepad names all come from this one result.
        let scan = (explorer_bot
            && declared.is_none_or(|s| s.keys.is_none())
            && !source_scan::scan_disabled())
        .then(source_scan::scan_root_from_env)
        .flatten()
        .map(|root| source_scan::scan_from_root(&root));
        let tiers = explorer_tiers(declared, explorer_bot, || {
            scan.as_ref()
                .map(source_scan::ranked_scan_keys)
                .unwrap_or_default()
        });
        let code_chords_pads = scan
            .as_ref()
            .map(explorer_code_chords_pads)
            .unwrap_or_default();
        if explorer_bot {
            let mut queue = crate::input::deliver::ActionQueue::default();
            queue.set_frame_base(episode_start_frame);
            app.insert_resource(queue);
            if explorer_archive.is_none() {
                *explorer_archive = Some(crate::input::archive::Archive::default());
            }
            let known_autonomous = explorer_archive
                .as_ref()
                .map(|archive| archive.autonomous_resources().clone())
                .unwrap_or_default();
            place_tracker = crate::input::archive::PlaceTracker::with_autonomous(known_autonomous);
        }

        LoopState {
            explorer_bot,
            reaction_detector,
            scheduler,
            place_tracker,
            explorer_seed,
            learned_policy,
            pending_learned,
            ingested,
            explorer_seen,
            explorer_places,
            explorer_last_reaction_frame,
            explorer_last_probe_frame,
            action_contexts,
            last_new_place_frame,
            replay_prefix,
            replay_landed_frame,
            config_phase_target,
            allow_stall,
            explorer_learned,
            tiers,
            code_chords_pads,
            settle_abort: false,
            witness_complete_at: None,
            #[cfg(feature = "ensure")]
            ensure_pending: ensure_plan.is_some(),
            #[cfg(feature = "takeover")]
            recapture_next: false,
            #[cfg(feature = "input-readers")]
            lw_declared_captured: false,
            #[cfg(feature = "input-readers")]
            bei_declared_captured: false,
        }
    }

    fn run_prelude(&mut self, app: &mut App, loop_state: &mut LoopState) -> bool {
        let Self {
            scenario,
            #[cfg(feature = "snapshot")]
            snapshot_to_restore,
            run_phase,
            tps,
            episode_start_frame,
            start,
            settle_outcome,
            state_trace,
            #[cfg(feature = "screen")]
            capture_engine,
            #[cfg(feature = "ensure")]
            ensure_plan,
            #[cfg(feature = "ensure")]
            ensured_echo,
            #[cfg(feature = "ensure")]
            ensure_apply_error,
            replay_phase,
            episode_signal,
            crash_detected,
            ..
        } = self;
        let LoopState {
            settle_abort,
            #[cfg(feature = "ensure")]
            ensure_pending,
            ..
        } = loop_state;
        let tps = *tps;
        let episode_start_frame = *episode_start_frame;
        let replay_phase = *replay_phase;
        // ---- Settle prelude (issue #299, settle_assets only) ----
        // The UNRECORDED pre-frame-0 phase: first (Startup) zero-delta
        // update, T1 ensure, replay snapshot restore, then zero-delta
        // settle updates until the game marks PlaytestSettleReady —
        // or the wall-clock deadline expires (GATING violation, never
        // a silent pass). Non-settle scenarios skip ALL of this
        // bit-for-bit.
        run_phase.set(if scenario.settle_assets {
            "prelude"
        } else {
            "run"
        });
        sinks::set_capture_phase(if scenario.settle_assets {
            sinks::CapturePhase::Prelude
        } else {
            sinks::CapturePhase::Run
        });
        if scenario.settle_assets {
            sinks::assert_log_bridge_level();
            sinks::set_current_frame(episode_start_frame);
            // Scheduled harness systems (oracles, bots, delivery,
            // UI liveness) stand down for every prelude update.
            app.insert_resource(SettlePreludeActive);
            // Zero simulated-time delta for every prelude update.
            // Validation guarantees simulated_time, so the strategy to
            // restore afterwards is the scenario's normal driver.
            app.world_mut()
                .insert_resource(TimeUpdateStrategy::ManualDuration(
                    std::time::Duration::ZERO,
                ));
            // First update: Startup + game Update run NORMALLY (game
            // code may observe a partially loaded world — the readiness
            // hook is the game's assertion that this is safe and
            // idempotent under arbitrary zero-delta updates).
            if !catch_update(app) {
                *crash_detected = true;
                return false;
            }
            let mut settle_updates: u64 = 1;
            #[cfg(feature = "screen")]
            if let Some(engine) = capture_engine.as_mut() {
                engine.observe_settle_update(app.world());
            }
            // T1 seed application: same point as the plain loop's
            // `i == 0` branch (after the first update, before tick 1
            // / settle). Rejection aborts the whole episode before
            // any scored frame, exactly like the loop path.
            #[cfg(feature = "ensure")]
            if *ensure_pending {
                *ensure_pending = false;
                match apply_ensure_plan(
                    app,
                    ensure_plan.as_ref().expect("plan present while pending"),
                ) {
                    Ok(echoes) => *ensured_echo = Some(echoes),
                    Err(e) => {
                        *ensure_apply_error = Some(e);
                        *settle_abort = true;
                    }
                }
            }
            // Replay snapshot restore: same point as the plain loop's
            // `i == 0` block (after the first update, before settle).
            // A restore failure hands back to the episode driver
            // (ordinary input-replay fallback) WITHOUT a settle phase:
            // the fallback re-runs and settles there.
            #[cfg(feature = "snapshot")]
            if !*settle_abort {
                let snapshot = snapshot_to_restore.take();
                if snapshot.is_some_and(|s| s.restore_verified(app.world_mut()).is_err()) {
                    *episode_signal = EpisodeSignal::SnapshotFallback;
                    *settle_abort = true;
                }
            }
            if !*settle_abort {
                // The settle loop: hook check, deadline check, another
                // zero-delta update — in that order, every iteration.
                // The deadline is WALL-CLOCK and cooperative (checked
                // between updates; a hang inside one update is not
                // preemptible — documented).
                let deadline_s = scenario.settle_deadline();
                let deadline_at =
                    std::time::Instant::now() + std::time::Duration::from_secs_f64(deadline_s);
                let outcome = loop {
                    let hook_ready = app
                        .world()
                        .get_resource::<PlaytestSettleReady>()
                        .is_some_and(|h| h.is_ready());
                    let hook_failure = app
                        .world()
                        .get_resource::<PlaytestSettleReady>()
                        .and_then(|h| h.failure_reason().map(str::to_string));
                    if hook_ready {
                        // Ready: pre-settle exit. Hook state is per-episode
                        // (a fresh App starts Pending); only a same-episode
                        // snapshot restore can carry `ready` over.
                        break (crate::state::SettleResult::Quiet, true, false);
                    }
                    if let Some(reason) = hook_failure {
                        if let Some(mut v) = app.world_mut().get_resource_mut::<RunViolations>() {
                            v.0.report(
                                Rule::SettleFailed,
                                "settle",
                                format!("the game marked the settle phase failed: {reason}"),
                                episode_start_frame,
                            );
                        }
                        break (crate::state::SettleResult::Failed, true, true);
                    }
                    if std::time::Instant::now() >= deadline_at {
                        if let Some(mut v) = app.world_mut().get_resource_mut::<RunViolations>() {
                            v.0.report(
                                Rule::SettleDeadline,
                                "settle",
                                format!(
                                    "the game never marked PlaytestSettleReady \
                                     ready within settle_deadline_s {deadline_s} \
                                     ({settle_updates} unrecorded settle updates ran \
                                     without readiness); the deadline is a \
                                     cooperative wall-clock guard checked between \
                                     settle updates"
                                ),
                                episode_start_frame,
                            );
                        }
                        break (crate::state::SettleResult::Timeout, false, true);
                    }
                    if !catch_update(app) {
                        *crash_detected = true;
                        return false;
                    }
                    settle_updates += 1;
                    #[cfg(feature = "screen")]
                    if let Some(engine) = capture_engine.as_mut() {
                        engine.observe_settle_update(app.world());
                    }
                };
                let (result, via_hook, failed_now) = outcome;
                *settle_outcome = Some(crate::state::SettleOutcome {
                    ran: true,
                    outcome: result,
                    updates: settle_updates,
                    deadline_s,
                    via_hook,
                });
                *settle_abort |= failed_now;
            }
            // Disarm: restore the simulated-time strategy, stand the
            // scheduled systems back up, resume log capture (unless a
            // replay episode holds its own longer-lived suppression).
            app.world_mut()
                .insert_resource(TimeUpdateStrategy::ManualDuration(
                    std::time::Duration::from_secs_f64(1.0 / tps as f64),
                ));
            app.world_mut().remove_resource::<SettlePreludeActive>();
            if !replay_phase {
                sinks::suppress_capture(false);
            }
            // Settle time must not inflate `wall_time_s` or any
            // wall-budget consumption (r1 D2): re-base the origin.
            *start = std::time::Instant::now();
            // State trace installs AFTER the prelude: states entered
            // and resources written during settle are pre-frame-0
            // history and never appear in the trace.
            *state_trace = Some(crate::discovery::state_trace::StateTraceRecorder::install(
                app,
            ));
        }
        true
    }

    fn step(
        &mut self,
        app: &mut App,
        i: u64,
        frame: u64,
        loop_state: &mut LoopState,
    ) -> StepOutcome<Vec<String>> {
        let Self {
            #[cfg(feature = "snapshot")]
            snapshot_to_restore,
            input_trace,
            state_trace,
            #[cfg(feature = "ensure")]
            ensure_plan,
            #[cfg(feature = "ensure")]
            ensured_echo,
            #[cfg(feature = "ensure")]
            ensure_apply_error,
            episode_signal,
            crash_detected,
            ..
        } = self;
        let LoopState {
            #[cfg(feature = "ensure")]
            ensure_pending,
            ..
        } = loop_state;
        // Defense against a foreign log::set_max_level(Off): the
        // bridge's logger is ours, so re-claim the level each
        // tick. Cost is one atomic store. A ONE-TIME Off blinds
        // at most the remainder of this tick; a persistent
        // per-tick Off is flagged after app.update() below.
        sinks::assert_log_bridge_level();
        sinks::set_current_frame(frame);
        let update_started = std::time::Instant::now();
        if !catch_update(app) {
            *crash_detected = true;
            return StepOutcome::Stop;
        }
        // Non-gating wall time per update (replaces the old
        // simulated-delta frame-timing metric).
        if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
            state
                .frame_timing
                .observe(update_started.elapsed().as_secs_f64() * 1000.0);
        }
        // T1 seed application (sec. 13.2): AFTER the i=0
        // update returns (post-Startup) and BEFORE tick 1 is
        // driven or scored. The one-line control-flow difference
        // between T0 and T1. Patch zero-select is the ONE
        // apply-time rejection (gate 3, world-content): temporal
        // atomicity — the abort lands before any scored frame,
        // and the run rejects without an ensured block (below,
        // the Rejected stub).
        //
        // Settle runs (issue #299) applied the plan EARLIER, in
        // the unrecorded prelude (after its first update, before
        // settle) — so this branch does not fire there, and
        // recorded frame 0 is the first POST-settle tick.
        #[cfg(feature = "ensure")]
        if i == 0 && *ensure_pending {
            *ensure_pending = false;
            match apply_ensure_plan(
                app,
                ensure_plan.as_ref().expect("plan present while pending"),
            ) {
                Ok(echoes) => *ensured_echo = Some(echoes),
                Err(e) => {
                    *ensure_apply_error = Some(e);
                    return StepOutcome::Break;
                }
            }
        }
        #[cfg(feature = "snapshot")]
        if i == 0 {
            if let Some(snapshot) = snapshot_to_restore.as_ref() {
                if snapshot.restore_verified(app.world_mut()).is_err() {
                    *episode_signal = EpisodeSignal::SnapshotFallback;
                    return StepOutcome::Break;
                }
            }
        }
        // Delivery trace: resolve presses injected during this
        // frame's PreUpdate after translation (same frame under
        // InputPlugin and the harness fallback).
        {
            let mut ledger = std::mem::take(
                &mut app
                    .world_mut()
                    .get_resource_mut::<InputDeliveryLedger>()
                    .expect("delivery ledger seeded before loop")
                    .pending,
            );
            // Stamp unstamped entries with the injection tick:
            // the writers run inside app.update() for tick i.
            // Leftovers from earlier ticks keep their stamps —
            // re-stamping would postpone their check forever.
            for p in &mut ledger {
                if p.frame.is_none() {
                    p.frame = Some(frame);
                }
            }
            resolve_input_deliveries(app.world_mut(), &mut ledger, &mut *input_trace, frame);
            app.world_mut()
                .get_resource_mut::<InputDeliveryLedger>()
                .expect("delivery ledger seeded before loop")
                .pending = ledger;
        }
        // Game-side consumption witness: stamp the current frame
        // onto the latest matching unconsumed press. Never
        // inferred from ButtonInput alone.
        let consumed = app
            .world_mut()
            .get_resource_mut::<crate::state::InputConsumptionWitness>()
            .map(|mut witness| witness.drain_consumed())
            .unwrap_or_default();
        for code in consumed {
            if let Some(entry) = input_trace.iter_mut().rev().find(|entry| {
                entry.code == code && entry.consumed_frame.is_none() && entry.frame <= frame
            }) {
                entry.consumed_frame = Some(frame);
            }
        }
        let ran_states = state_trace
            .as_mut()
            .expect("state trace recorder installed before the loop")
            .after_frame(app.world(), frame);
        StepOutcome::Continue(ran_states)
    }

    fn observe(
        &mut self,
        app: &mut App,
        i: u64,
        frame: u64,
        ran_states: Vec<String>,
        loop_state: &mut LoopState,
    ) -> StepOutcome<()> {
        let Self {
            scenario,
            config,
            confirm_phase,
            #[cfg(feature = "snapshot")]
            snapshot_restore_mode,
            carry,
            tps,
            oracles,
            record_digest,
            episode_start_frame,
            total_ticks,
            #[cfg(feature = "input-readers")]
            lw_declared,
            #[cfg(feature = "input-readers")]
            lw_tap_stats,
            #[cfg(feature = "input-readers")]
            bei_declared,
            #[cfg(feature = "input-readers")]
            bei_run_stats,
            #[cfg(feature = "takeover")]
            ui_surface_tracker,
            #[cfg(feature = "takeover")]
            ui_recapture_interval,
            #[cfg(feature = "takeover")]
            entities_on_screen_latest,
            #[cfg(feature = "screen")]
            capture_rig_attached,
            #[cfg(feature = "screen")]
            capture_rig,
            #[cfg(feature = "screen")]
            capture_engine,
            explorer_archive,
            coverage_summary,
            learned_summary,
            snapshot_restored,
            episode_signal,
            stalled_at_budget_end,
            replay_abandoned_at_budget_end,
            #[cfg(feature = "screen")]
            issued_explore_captures,
            ..
        } = self;
        let LoopState {
            explorer_bot,
            reaction_detector,
            scheduler,
            place_tracker,
            explorer_seed,
            learned_policy,
            pending_learned,
            ingested,
            explorer_seen,
            explorer_places,
            explorer_last_reaction_frame,
            explorer_last_probe_frame,
            action_contexts,
            last_new_place_frame,
            replay_prefix,
            replay_landed_frame,
            config_phase_target,
            allow_stall,
            explorer_learned,
            tiers,
            code_chords_pads,
            witness_complete_at,
            #[cfg(feature = "takeover")]
            recapture_next,
            #[cfg(feature = "input-readers")]
            lw_declared_captured,
            #[cfg(feature = "input-readers")]
            bei_declared_captured,
            ..
        } = loop_state;
        let explorer_bot = *explorer_bot;
        let explorer_seed = *explorer_seed;
        let allow_stall = *allow_stall;
        let confirm_phase = *confirm_phase;
        let tps = *tps;
        let episode_start_frame = *episode_start_frame;
        let snapshot_restored = *snapshot_restored;
        let record_digest = *record_digest;
        let total_ticks = *total_ticks;
        #[cfg(feature = "takeover")]
        let ui_recapture_interval = *ui_recapture_interval;
        #[cfg(feature = "screen")]
        let capture_rig_attached = *capture_rig_attached;
        #[cfg(feature = "snapshot")]
        let snapshot_restore_mode = *snapshot_restore_mode;
        // Explorer v2: observe the settled frame, then feed the
        // scheduler — closed reaction records first (learning),
        // then planning and emission when the devices are free.
        if explorer_bot {
            let mut queue_idle = app
                .world()
                .get_resource::<crate::input::deliver::ActionQueue>()
                .is_some_and(|q| q.is_idle());
            // Replay prefix: push the next concrete archived action as
            // the queue drains (replay actions bypass the scheduler).
            let mut replay_action_pushed = false;
            if let Some(prefix) = replay_prefix.as_mut() {
                if queue_idle && !place_tracker.action_response_pending() {
                    if let Some(action) = prefix.actions.pop_front() {
                        if let Some(mut queue) = app
                            .world_mut()
                            .get_resource_mut::<crate::input::deliver::ActionQueue>()
                        {
                            queue.push(action);
                        }
                        queue_idle = false;
                        replay_action_pushed = true;
                    }
                }
            }
            let idle_gap_ok = reaction_detector
                .last_closed_frame()
                .is_none_or(|closed| frame >= closed + EMIT_IDLE_GAP);
            // No emit before the idle warm-up — startup layout and
            // idle animation would otherwise be charged to the first
            // action.
            let warmed = frame >= episode_start_frame + EMIT_WARMUP_FRAMES;
            // The scheduler plans whenever the queue is idle and the
            // detector is ready, on this frame's fresh surface.
            let want_plan = warmed
                && queue_idle
                && replay_prefix.is_none()
                && reaction_detector.is_idle()
                && idle_gap_ok;
            // Declared chords and pads, re-read every frame: the
            // readers' declarations may land mid-run.
            #[cfg(feature = "input-readers")]
            let bound_chords_pads = explorer_bound_chords_pads(lw_declared, bei_declared);
            #[cfg(not(feature = "input-readers"))]
            let bound_chords_pads = ExplorerChordsPads::default();
            let surface = &explorer_observe_frame(
                app.world_mut(),
                &mut *reaction_detector,
                frame,
                &ran_states,
                |world| {
                    explorer_build_surface(
                        world,
                        tiers,
                        code_chords_pads,
                        &bound_chords_pads,
                        explorer_learned,
                    )
                },
            );
            // Place archive: track the state configuration, compute the
            // quantized content digest, and record the place with the
            // delivered action log. Recording does not feed back into
            // the bot's decisions or the reaction detector.
            let place = crate::input::archive::compute_place_key(
                app.world_mut(),
                &mut *place_tracker,
                &ran_states,
                surface.screen,
            );
            let place_key = place.key;
            let place_state_key = place.state_key();
            if let Some(context) = action_contexts.front_mut() {
                if context.target_place.is_none() && place_state_key != context.pre_place {
                    context.target_place = Some(place_state_key);
                }
            }
            let policy_state = learned_policy.as_ref().map(|_| {
                crate::input::learned::policy_state_key(
                    app.world_mut(),
                    &mut *place_tracker,
                    &ran_states,
                    surface.screen,
                )
            });
            if let (Some(policy), Some(state)) = (learned_policy.as_mut(), policy_state) {
                if replay_prefix.is_none() {
                    policy.observe_state(state);
                }
            }
            if replay_action_pushed {
                place_tracker.mark_action();
            }
            let remapped_targets = if !confirm_phase {
                if let Some(archive) = explorer_archive.as_mut() {
                    archive.note_autonomous_resources(place_tracker.autonomous_resources())
                } else {
                    std::collections::BTreeMap::new()
                }
            } else {
                std::collections::BTreeMap::new()
            };
            if let Some(prefix) = replay_prefix.as_mut() {
                update_replay_target(prefix, &remapped_targets);
            }
            if let Some(prefix) = replay_prefix.as_mut() {
                // The replay timeout clock starts once the concrete
                // prefix has finished delivering (queue drained and
                // nothing left to push). It must NOT wait for the
                // post-action response window: that window is part of
                // settling, not of delivering, and delaying the clock
                // would let a dead replay outlive its timeout (and the
                // shared budget).
                if queue_idle && prefix.actions.is_empty() && prefix.delivered_frame.is_none() {
                    prefix.delivered_frame = Some(frame);
                }
                // Match waiting starts once the last action's response
                // window is over too, so delayed writes are already
                // attributed before the target place is compared.
                if queue_idle
                    && !place_tracker.action_response_pending()
                    && prefix.prefix_done_frame.is_none()
                {
                    prefix.prefix_done_frame = Some(frame);
                }
                let compare_key = if confirm_phase {
                    place_state_key
                } else {
                    place_key
                };
                if prefix.prefix_done_frame.is_some() {
                    if let Some(pre) = prefix.pre_place {
                        if compare_key == pre {
                            prefix.pre_seen = true;
                        }
                    }
                    if queue_idle {
                        if compare_key == prefix.target {
                            prefix.match_streak += 1;
                            if prefix.match_streak >= MATCH_SETTLE_FRAMES {
                                *replay_landed_frame = Some(frame);
                                prefix.finished = true;
                            }
                        } else {
                            prefix.match_streak = 0;
                        }
                    } else {
                        prefix.match_streak = 0;
                    }
                    if replay_landed_frame.is_none()
                        && prefix.delivered_frame.is_some_and(|delivered| {
                            frame.saturating_sub(delivered) >= MATCH_TIMEOUT_FRAMES
                        })
                    {
                        prefix.finished = true;
                    }
                }
            }
            if replay_prefix.is_none() {
                if let Some(archive) = explorer_archive.as_mut() {
                    #[cfg(feature = "snapshot")]
                    let is_new_place = if scenario.snapshot_replay {
                        let log_owned: Vec<_> = app
                            .world()
                            .get_resource::<crate::input::deliver::ActionQueue>()
                            .map(|q| q.log.clone())
                            .unwrap_or_default();
                        archive.record_identity_with_snapshot(place, frame, &log_owned, || {
                            crate::snapshot::capture(app.world_mut()).ok()
                        })
                    } else {
                        let empty: &[crate::input::deliver::ActionRecord] = &[];
                        let log = app
                            .world()
                            .get_resource::<crate::input::deliver::ActionQueue>()
                            .map_or(empty, |q| &q.log);
                        archive.record_identity(place, frame, log)
                    };
                    #[cfg(not(feature = "snapshot"))]
                    let is_new_place = {
                        let empty: &[crate::input::deliver::ActionRecord] = &[];
                        let log = app
                            .world()
                            .get_resource::<crate::input::deliver::ActionQueue>()
                            .map_or(empty, |q| &q.log);
                        archive.record_identity(place, frame, log)
                    };
                    if is_new_place {
                        *last_new_place_frame = frame;
                        // Free-walkthrough auto-captures: the
                        // explorer's first reach of a new
                        // place is exactly the "see what the
                        // bot saw" moment; enqueue a shot up
                        // to the authored cap (N). Counting
                        // only NEW places means revisits cost
                        // nothing and the cap bounds the
                        // run's screenshots by exploration
                        // novelty, not visitation.
                        #[cfg(feature = "screen")]
                        if let Some(cap_n) = scenario.explore_captures {
                            if (*issued_explore_captures as usize) < cap_n {
                                *issued_explore_captures += 1;
                                let ordinal = *issued_explore_captures as usize;
                                if let Some(engine) = capture_engine.as_mut() {
                                    engine.request_place_capture(
                                        ordinal,
                                        frame,
                                        EXPLORE_CAPTURE_SETTLE_FRAMES,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            let records: Vec<_> = reaction_detector
                .records()
                .iter()
                .skip(*ingested)
                .cloned()
                .collect();
            for record in &records {
                if let Some(aimed) = scheduler.ingest(record, surface) {
                    if let Some(archetype) = aimed.learnable_archetype() {
                        explorer_learned.insert(archetype.clone());
                    }
                }
                let action_context = action_contexts.pop_front();
                if let Some(candidate_key) = scheduler.take_key_reaction() {
                    if !confirm_phase {
                        if let Some(context) = action_context {
                            if let Some(target) = context.target_place {
                                if target != context.pre_place {
                                    let log: Vec<crate::input::deliver::ActionRecord> = app
                                        .world()
                                        .get_resource::<crate::input::deliver::ActionQueue>()
                                        .map(|q| q.log.clone())
                                        .unwrap_or_default();
                                    let reacting_action = record.action.clone();
                                    let pos = log.iter().rposition(|r| {
                                        r.error.is_none() && r.action == reacting_action
                                    });
                                    let prefix: Vec<_> = match pos {
                                        Some(pos) => log[..pos]
                                            .iter()
                                            .filter(|r| r.error.is_none())
                                            .map(|r| r.action.clone())
                                            .collect(),
                                        None => log
                                            .iter()
                                            .filter(|r| r.error.is_none())
                                            .map(|r| r.action.clone())
                                            .collect(),
                                    };
                                    carry.reaction_claims.push(ReactionClaim {
                                        candidate_key,
                                        epoch: config.epoch,
                                        pre_place: context.pre_place,
                                        target,
                                        prefix,
                                        confirmable: !snapshot_restored,
                                    });
                                }
                            }
                        }
                    }
                }
                if let Some((state, key, evidence)) = pending_learned.take() {
                    if let (Some(policy), Some(result_state)) =
                        (learned_policy.as_mut(), policy_state)
                    {
                        policy.observe_outcome(
                            state,
                            &key,
                            evidence,
                            record.reacted(),
                            result_state,
                            record.end_frame,
                        );
                    }
                }
            }
            *ingested += records.len();
            // Coverage bookkeeping from this frame's fresh surface:
            // every candidate seen, the place it was seen on.
            for (key, candidate) in surface.keyed() {
                explorer_seen
                    .entry(key)
                    .and_modify(|e| {
                        if candidate.evidence < *e {
                            *e = candidate.evidence;
                        }
                    })
                    .or_insert(candidate.evidence);
            }
            explorer_places.insert(surface.screen);
            if records.iter().any(|r| r.reacted()) {
                *explorer_last_reaction_frame = Some(i);
            }
            // Emit only when the detector is idle AND a few idle
            // frames have passed since the last window closed, so
            // the baseline rhythm (BASELINE_LONG_RUN is 3 frames)
            // gets its quiet frames between actions.
            if want_plan {
                scheduler.plan(surface);
                let work = match (learned_policy.as_ref(), policy_state) {
                    (Some(policy), Some(state)) => {
                        let preferences = policy.rank_candidates(
                            state,
                            surface
                                .keyed()
                                .map(|(key, candidate)| (key, candidate.evidence)),
                        );
                        scheduler.emit_with_preference(surface, &preferences)
                    }
                    _ => scheduler.emit(surface),
                };
                if let Some(work) = work {
                    *explorer_last_probe_frame = Some(i);
                    if let Some(policy) = learned_policy.as_mut() {
                        if let (Some(key), Some(state)) = (&work.key, policy_state) {
                            let evidence = surface
                                .by_key(key)
                                .map(|candidate| candidate.evidence)
                                .unwrap_or(crate::input::surface::Evidence::Blind);
                            policy.record_selected(state, key, evidence);
                            *pending_learned = Some((state, key.clone(), evidence));
                        } else {
                            *pending_learned = None;
                        }
                    }
                    let action_frame = frame + 1;
                    reaction_detector.begin_action(action_frame, work.action.clone(), None);
                    if let Some(mut queue) = app
                        .world_mut()
                        .get_resource_mut::<crate::input::deliver::ActionQueue>()
                    {
                        queue.push(work.action);
                    }
                    place_tracker.mark_action();
                    if !confirm_phase {
                        action_contexts.push_back(PendingActionContext {
                            pre_place: place_state_key,
                            target_place: None,
                        });
                    }
                    if replay_prefix.is_none() {
                        if let Some(archive) = explorer_archive.as_mut() {
                            archive.mark_explored(place_key);
                        }
                    }
                }
            }
            // Publish the honest frozen_world signals: untried
            // candidates on the current surface (AFTER this frame's
            // plan/emission so the count reflects what remains) and
            // whether input produced reactions recently. Tagged with
            // frame `i` so the oracle can align a grace crossing with
            // the signal from the crossing frame (driver writes after
            // `app.update()`).
            if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
                let recent_window = state
                    .frozen_grace_frames
                    .saturating_add(FROZEN_RECENT_REACTION_FRAMES);
                state.explorer_signal = Some(ExplorerSignal {
                    frame: i,
                    untried: scheduler.untried_on(surface),
                    recent_reaction: explorer_last_reaction_frame
                        .is_some_and(|frame| i.saturating_sub(frame) <= recent_window),
                    recent_probe: explorer_last_probe_frame
                        .is_some_and(|frame| i.saturating_sub(frame) <= recent_window),
                    last_reaction_frame: *explorer_last_reaction_frame,
                });
            }
            // Resolve a crossing deferred on this frame now that its
            // signal exists — matters when this is the run's last tick.
            app.world_mut()
                .resource_scope(|world, mut state: Mut<RunState>| {
                    if let Some(mut run_violations) = world.get_resource_mut::<RunViolations>() {
                        if state.pending_frozen_crossing.is_some() {
                            super::oracles::resolve_pending_frozen_crossing(
                                &mut state,
                                &mut run_violations,
                            );
                        }
                        if state.pending_phantom_crossing.is_some() {
                            super::oracles::resolve_pending_phantom_crossing(
                                &mut state,
                                &mut run_violations,
                            );
                        }
                    }
                });
            // Publish partial coverage every frame so a mid-run panic
            // still carries the coverage accrued so far.
            *coverage_summary = Some(explorer_coverage(
                explorer_places.len(),
                explorer_seen,
                scheduler.tried_keys(),
                scheduler.reacted_keys(),
                scheduler.tried_kinds(),
                (0, 0, 0),
            ));
            *learned_summary = learned_policy.as_ref().map(|policy| policy.summary());
        }
        // Replay prefix outcome: on a landed place, reset the
        // exploration state fresh and resume live exploration in this
        // same App; on timeout, end the episode as abandoned.
        if replay_prefix.as_ref().is_some_and(|p| p.finished) {
            let landed = replay_landed_frame.is_some();
            let reached_pre = replay_prefix.as_ref().is_some_and(|p| p.pre_seen);
            *replay_prefix = None;
            if confirm_phase {
                if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
                    state.frame += 1;
                }
                *episode_signal = EpisodeSignal::ConfirmFinished {
                    reached_target: landed,
                    reached_pre,
                };
                return StepOutcome::Break;
            }
            if landed {
                if let Some(archive) = explorer_archive.as_mut() {
                    if let Some(prefix) = &config_phase_target {
                        archive.mark_replay_landed(*prefix);
                        #[cfg(feature = "snapshot")]
                        if snapshot_restore_mode {
                            archive.mark_snapshot_used(*prefix);
                        }
                    }
                }
                app.world_mut().remove_resource::<ReplayPrefixActive>();
                sinks::suppress_capture(false);
                *reaction_detector = crate::input::reaction::ReactionDetector::default();
                *scheduler = crate::input::scheduler::Scheduler::default();
                if let Some(policy) = learned_policy.as_mut() {
                    *policy = crate::input::learned::LearnedPolicy::new(explorer_seed);
                    *pending_learned = None;
                }
                explorer_learned.clear();
                *ingested = 0;
                *last_new_place_frame = frame;
            } else {
                if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
                    state.frame += 1;
                }
                *replay_abandoned_at_budget_end = i + 1 >= total_ticks;
                #[cfg(feature = "snapshot")]
                let signal = if snapshot_restore_mode {
                    EpisodeSignal::SnapshotFallback
                } else {
                    EpisodeSignal::ReplayAbandoned
                };
                #[cfg(not(feature = "snapshot"))]
                let signal = EpisodeSignal::ReplayAbandoned;
                *episode_signal = signal;
                return StepOutcome::Break;
            }
        }
        // Live stall: no new place for STALL_WINDOW_FRAMES and an
        // under-explored frontier exists -> hand back to the episode
        // driver for replay.
        if replay_prefix.is_none()
            && allow_stall
            && frame.saturating_sub(*last_new_place_frame) >= STALL_WINDOW_FRAMES
            && explorer_archive.as_ref().is_some_and(|a| a.has_frontier())
        {
            if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
                state.frame += 1;
            }
            *stalled_at_budget_end = i + 1 >= total_ticks;
            *episode_signal = EpisodeSignal::Stalled;
            return StepOutcome::Break;
        }
        // Detection half of the defense: a level still lowered
        // after app.update() means a game system re-blinds every
        // tick — repaired next tick, but each tick's tail was
        // silently lost. Refusal over silence: report it; the
        // count converges to the number of tampered ticks.
        if sinks::log_level_tampered() == Some(true) {
            if let Some(mut v) = app.world_mut().get_resource_mut::<RunViolations>() {
                v.0.report(
                    Rule::LogLevelTampered,
                    "world",
                    "the `log` max level was lowered mid-run while the harness \
                         bridge owned the logger (foreign set_max_level): \
                         log_error/log_warn findings are under-reported for the \
                         affected tick tails"
                        .to_string(),
                    frame,
                );
            }
        }
        #[cfg(feature = "takeover")]
        {
            // A state transition means a new screen: refresh the
            // surface snapshot now and once more next frame (nodes
            // spawned by deferred commands lay out one frame later).
            if !ran_states.is_empty() || *recapture_next {
                ui_surface_tracker.request_recapture();
            }
            *recapture_next = !ran_states.is_empty();
            // Ride the shared boundary predicate the tracker
            // itself uses (recapture_pending): capture the
            // entity projection exactly when the enumeration
            // observes (first snapshot, interval boundaries,
            // forced recaptures after state transitions). Riding
            // the same boundaries keeps the report fields'
            // snapshots in lockstep — same tick, same world.
            let eos_capture_now = ui_surface_tracker
                .recapture_pending(frame, ui_recapture_interval)
                || entities_on_screen_latest.is_none();
            {
                let world = app.world();
                ui_surface_tracker.observe(world, frame, ui_recapture_interval, explorer_learned);
                if eos_capture_now {
                    *entities_on_screen_latest =
                        Some(crate::discovery::entities_on_screen::dump_entities_on_screen(world));
                }
            }
        }
        // Guaranteed end-of-frame recording (see comment above): after
        // ALL schedules (incl. the game's own `Last` systems) ran.
        if record_digest {
            crate::digest::record_digest_system(app.world_mut());
        }
        // Render-liveness sample (`render`): placed AFTER
        // digest recording so the current frame's digest is
        // visible, and reads the CURRENT frame's frozen-world
        // streak (still unreset: `RunState.frame` increments at
        // the end of this block, and `frozen_frames` was last
        // written by this frame's oracle run). Same recorder
        // doctrine as everything above: driver-invoked, never a
        // scheduled system. `sim_active` for this tick: the world
        // produced visible activity this frame
        // (`frozen_frames == 0`), OR the opt-in broadened state
        // digest just changed (visually silent but stepping —
        // the same broadened evidence the frozen_world detail
        // refinement uses). That digest-step signal is computed
        // ONCE per tick below (see `changed_since_last_sample`'s
        // single-call contract: a second call in the same tick
        // would compare current-vs-current and answer `false`,
        // starving the second caller's evidence).
        #[cfg(feature = "render")]
        let _digest_stepped_this_tick = app
            .world_mut()
            .get_resource_mut::<crate::digest::StateDigestRecorder>()
            .is_some_and(|mut r| r.changed_since_last_sample());
        // Screen-liveness tick (`screen`): driver-loop
        // recorder doctrine. Placement: BEFORE the frame
        // counter increments. Spawns (probe camera at the first
        // eligible tick, request entities at cadence ticks) land
        // here, between `app.update()` calls — the extraction of
        // the NEXT frame picks them up; captures land 1–2 ticks
        // later via the game's own ScreenshotPlugin schedule
        // and the rig's global observer.
        #[cfg(feature = "screen")]
        let unowned: Vec<(bevy_ecs::prelude::Entity, bevy_image::Image)> = if capture_rig_attached {
            capture_rig.tick(app.world_mut())
        } else {
            Vec::new()
        };
        // Walkthrough captures: route the rig's UNOWNED sink
        // entries (purpose discrimination — D2-i) to the engine,
        // then tick the engine's own dispatch logic. Placed
        // right after the rig tick so authored landings register
        // BEFORE the engine considers its wire state this tick.
        #[cfg(feature = "screen")]
        if let Some(engine) = capture_engine.as_mut() {
            for (entity, image) in unowned {
                engine.route_landed(entity, image);
            }
            engine.tick(app.world_mut(), frame);
        }
        // Final-state oracles + recorder oracles: observe the
        // settled frame after `app.update()`, from the driver
        // loop rather than as scheduled systems (no schedule
        // placement can order after the game's own `Last`
        // systems; only post-update observation sees the whole
        // frame, including the final one). See `crate::oracle`
        // and the invariant_eval module docs.
        if replay_prefix.is_none() {
            crate::oracles::check_finite_transforms(app.world_mut());
            crate::oracles::report_runaway_bounds(app.world_mut());
            crate::invariant_eval::evaluate_invariants(app.world_mut());
            let ctx = crate::oracle::FrameCtx { frame, tps };
            for oracle in oracles.iter_mut() {
                oracle.record(app, &ctx);
            }
        }
        #[cfg(feature = "input-readers")]
        {
            // Unlatched (nothing kept, or only pad rows): read
            // every frame, so a keyboard map spawned mid-run or
            // bindings inserted in place on a pad-only map are
            // seen the frame they appear. The first read with a
            // keyboard or mouse row latches and ends polling.
            if !*lw_declared_captured {
                let declared = crate::discovery::lw::read_declared(app.world());
                // A fresh read with a NON-PAD row ALWAYS stores
                // before latching — the latching read is
                // keyboard/mouse evidence, and a stale larger
                // pad read must not eat it. See
                // `lw_fresh_read_wins`.
                if lw_fresh_read_wins(lw_declared.len(), &declared) {
                    *lw_declared = declared.clone();
                }
                if lw_should_capture(&declared) {
                    *lw_declared_captured = true;
                }
            }
            let pressed = crate::discovery::lw::pressed_keys_this_frame(app.world());
            let held = crate::discovery::lw::held_inputs_this_frame(app.world());
            crate::discovery::lw::tap_manager_pipeline(
                app.world(),
                &pressed,
                &held,
                &*lw_declared,
                &mut *lw_tap_stats,
            );
        }
        #[cfg(feature = "input-readers")]
        {
            if !*bei_declared_captured {
                let declared = crate::discovery::bei::read_declared(app.world());
                if !declared.is_empty() {
                    *bei_declared = declared;
                    *bei_declared_captured = true;
                    // Publish the key-ELIGIBLE declared names to the
                    // bot's key surface resource — a one-way bridge
                    // from the driver loop to the explorer.
                    if let Some(mut res) = app.world_mut().get_resource_mut::<BeiKeySurface>() {
                        res.keys = crate::discovery::bei::declared_key_pool(&*bei_declared);
                    }
                }
            }
            for row in crate::discovery::bei::tap_manager_pipeline(
                app.world(),
                crate::discovery::bei::pressed_keys_this_frame(app.world()),
            ) {
                row.absorb_into(&mut *bei_run_stats);
            }
        }
        if scenario.end_when_all_witnessed
            && all_required_invariants_witnessed(app.world(), scenario)
            && scheduled_inputs_delivered(scenario, frame)
        {
            let complete_at = *witness_complete_at.get_or_insert(frame);
            let window_frames = crate::scenario::seconds_to_ticks_ceil(
                scenario.observation_window_s.unwrap_or(0.0),
                scenario.tps,
            )
            .unwrap_or(0);
            if frame.saturating_sub(complete_at) >= window_frames {
                if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
                    state.frame += 1;
                }
                return StepOutcome::Break;
            }
        }
        if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
            state.frame += 1;
        }
        StepOutcome::Continue(())
    }

    fn finish_loop(&mut self, loop_state: LoopState) {
        let Self {
            config,
            confirm_phase,
            carry,
            coverage_summary,
            learned_summary,
            ..
        } = self;
        let confirm_phase = *confirm_phase;
        let LoopState {
            explorer_bot,
            scheduler,
            learned_policy,
            explorer_seen,
            explorer_places,
            ..
        } = loop_state;
        if explorer_bot {
            *coverage_summary = Some(explorer_coverage(
                explorer_places.len(),
                &explorer_seen,
                scheduler.tried_keys(),
                scheduler.reacted_keys(),
                scheduler.tried_kinds(),
                (0, 0, 0),
            ));
            *learned_summary = learned_policy.as_ref().map(|policy| policy.summary());
            if !confirm_phase {
                carry.coverage_inputs = Some(CoverageInputs {
                    epoch: config.epoch,
                    places: explorer_places.len(),
                    seen: explorer_seen.clone(),
                    tried: scheduler.tried_keys().clone(),
                    reacted: scheduler.reacted_keys().clone(),
                    tried_kinds: scheduler.tried_kinds().clone(),
                });
            }
        }
    }

    fn drive_loop(&mut self, app: &mut App) {
        let mut loop_state = self.init_loop_state(app);
        if !self.run_prelude(app, &mut loop_state) {
            return;
        }
        // A settle failure ends the episode BEFORE recorded frame 0
        // (the gating violation already fired — never silence); the
        // recorded loop is skipped entirely.
        self.run_phase.set("run");
        sinks::set_capture_phase(sinks::CapturePhase::Run);
        let total_ticks = if loop_state.settle_abort {
            0
        } else {
            self.total_ticks
        };
        for i in 0..total_ticks {
            let frame = self.episode_start_frame + i;
            let ran_states = match self.step(app, i, frame, &mut loop_state) {
                StepOutcome::Continue(states) => states,
                StepOutcome::Break => break,
                StepOutcome::Stop => return,
            };
            match self.observe(app, i, frame, ran_states, &mut loop_state) {
                StepOutcome::Continue(()) => {}
                StepOutcome::Break => break,
                StepOutcome::Stop => unreachable!("observe does not drive the app update"),
            }
        }
        self.finish_loop(loop_state);
    }

    fn finalize(self, app: &mut App) -> Result<(PlaytestReport, EpisodeSignal), ScenarioError> {
        let Self {
            scenario,
            config,
            confirm_phase,
            tps,
            archive_slot,
            carry,
            capability_census,
            mut oracles,
            mut input_trace,
            start,
            settle_outcome,
            state_trace,
            #[cfg(feature = "input-readers")]
            lw_declared,
            #[cfg(feature = "input-readers")]
            lw_tap_stats,
            #[cfg(feature = "input-readers")]
            bei_declared,
            #[cfg(feature = "input-readers")]
            bei_run_stats,
            #[cfg(feature = "takeover")]
            ui_surface_tracker,
            #[cfg(feature = "takeover")]
            entities_on_screen_latest,
            #[cfg(feature = "screen")]
            capture_rig_attached,
            #[cfg(feature = "screen")]
            capture_rig,
            #[cfg(feature = "screen")]
            capture_engine,
            #[cfg(feature = "ensure")]
            ensured_echo,
            #[cfg(feature = "ensure")]
            mut ensure_apply_error,
            explorer_archive,
            coverage_summary,
            learned_summary,
            episode_signal,
            stalled_at_budget_end,
            replay_abandoned_at_budget_end,
            issued_explore_captures,
            crash_detected,
            run_phase,
            ..
        } = self;
        // A caught loop/settle panic keeps the phase that was active when it
        // fired (setup/prelude/run); only a completed loop enters finalize.
        if !crash_detected {
            run_phase.set("finalize");
        }
        sinks::set_capture_phase(sinks::CapturePhase::Finalize);
        app.world_mut().remove_resource::<ReplayPrefixActive>();
        sinks::suppress_capture(false);
        let signal = episode_signal;
        // Run-end audits fire ONLY at the true end of the run: the final
        // episode. Intermediate episodes (a stalled live episode that will be
        // followed by a replay, an abandoned replay, or any episode followed
        // by another) are discarded spans; auditing them with the scenario's
        // full duration would emit false deadline/vacuity misses. Records from
        // intermediate episodes still reach the archive and the merged report,
        // but deadline-style audits are run-scoped judgments over the final
        // episode's span.
        let final_episode = !confirm_phase
            && (crash_detected
                || match signal {
                    EpisodeSignal::Completed => true,
                    EpisodeSignal::ConfirmFinished { .. } => false,
                    EpisodeSignal::Stalled => {
                        stalled_at_budget_end
                            || !explorer_archive.as_ref().is_some_and(|a| a.has_frontier())
                    }
                    EpisodeSignal::ReplayAbandoned => replay_abandoned_at_budget_end,
                    #[cfg(feature = "snapshot")]
                    EpisodeSignal::SnapshotFallback => replay_abandoned_at_budget_end,
                });
        if !final_episode {
            if let Some(recorder) = app
                .world_mut()
                .remove_resource::<crate::progress::ProgressRecorder>()
            {
                let mut carried = carry.progress.take().unwrap_or_else(|| {
                    crate::progress::ProgressRecorder::new(scenario.liveness.progress.clone(), tps)
                });
                let mut recorder = recorder;
                carried.merge_from(&mut recorder);
                carry.progress = Some(carried);
            }
        }
        // The apply-time ensure abort (gate 3, zero-select): the run
        // rejects WITHOUT an ensured block — the echo was never
        // populated. This is the union-or-nothing half that lint can
        // only advise on (world-content, R1-5).
        #[cfg(feature = "ensure")]
        if let Some(err) = ensure_apply_error.take() {
            return Err(err);
        }

        // Delivery trace tail flush (B1 cheap tier): presses injected on
        // the run's last frames never saw their check frame. Also swaps
        // the ledger out of the world so nothing below borrows against it.
        let input_trace_pending = app
            .world_mut()
            .remove_resource::<InputDeliveryLedger>()
            .map(|l| l.pending)
            .unwrap_or_default();
        finalize_input_deliveries(input_trace_pending, &mut input_trace);

        let wall_time_s = start.elapsed().as_secs_f64();

        // Capture-rig finish: the GPU wait-poll + direct channel drain
        // (escape hatch for slow readbacks) feeding the capture engine's
        // landing router. The ATTACHMENT gate stays the sub-app +
        // asset-store gate from construction.
        #[cfg(feature = "screen")]
        let liveness_unowned = if capture_rig_attached {
            capture_rig.finish(app.world_mut())
        } else {
            Vec::new()
        };

        // Walkthrough capture engine FINISH (outside the panic
        // boundary — pre-crash landings persist, T10): GPU wait-poll
        // once (the rig already polled — idempotent), sweep the direct
        // channel for OUR entities (the rig's sweep left them —
        // pairing is by entity, both sweeps coexist), persist PNGs
        // atomically, write the manifest, and emit capture findings
        // into the run's violation list. Runs even when the rig was
        // NOT attached (renderless apps: the engine never ticked, so
        // every authored capture lands in the unfulfilled audit — the
        // D6a engine-absence boundary).
        #[cfg(feature = "screen")]
        let (capture_rows, capture_engine_handle) = match capture_engine {
            Some(engine) => {
                let mut engine = engine;
                for (entity, image) in liveness_unowned {
                    engine.route_landed(entity, image);
                }
                let mut violations = crate::state::Violations::default();
                // finish consumes the engine: persists PNGs + manifest,
                // then audits every non-landed slot into the violations
                // list (D6a).
                let rows = engine.finish(app.world_mut(), &mut violations);
                (rows, Some(violations))
            }
            None => (Vec::new(), None),
        };
        #[cfg(not(feature = "screen"))]
        let capture_rows = Vec::new();

        let state = app
            .world_mut()
            .remove_resource::<RunState>()
            .unwrap_or_default();
        // Run-end drains, oracle by oracle: episodes still open at the
        // last frame are judged on the span they accrued, and run-end
        // misses fire. They report into RunViolations, so they run before
        // it is removed below.
        if final_episode {
            let run_end = crate::oracle::RunEnd {
                invariants: &scenario.invariants,
                last_frame: state.frame,
                tps,
            };
            for oracle in &mut oracles {
                oracle.close(app, &run_end);
            }
        } else {
            // Intermediate episodes still judge any episode still open at
            // this episode's end, so its evidence is not lost. Run-end
            // audits (deadlines, vacuity, drains) stay final-episode-only.
            let world = app.world_mut();
            crate::invariant_eval::close_pairwise_episodes(world);
            crate::invariant_eval::close_tracks_episodes(world);
            // Judge the temporal operators' still-open stretches on this
            // episode's own driver span; the fresh App's machine state is
            // reset in HeldBooks::restore so spans never merge across Apps.
            crate::invariant_eval::close_temporal_episodes(world);
        }
        // Mutated only by the scenario-captures merge below.
        #[cfg_attr(not(feature = "screen"), allow(unused_mut))]
        let run_violations = app
            .world_mut()
            .remove_resource::<RunViolations>()
            .unwrap_or_default();
        let mut violations = run_violations.0;
        let diagnostics = run_violations.1;
        let mut diagnostics_snap = diagnostics.snapshot();
        diagnostics_snap.sort_by(|a, b| {
            (a.first_frame, &a.rule, &a.target).cmp(&(b.first_frame, &b.rule, &b.target))
        });
        // Walkthrough capture findings (scenario-captures): the
        // engine's own violation list (capture_unfulfilled D6a,
        // capture_clear_trap D5 — both GATING via the rules
        // registry) joins the run's violation list. Both lists use
        // the same (rule, target) keying, so merge is collision-safe;
        // findings ride the SAME status computation below (gating
        // count, finding summary) — no separate wiring.
        #[cfg(feature = "screen")]
        if let Some(mut capture_violations) = capture_engine_handle {
            // Capture unfulfilled findings are run-scoped: a capture that
            // lands in any episode satisfies the authored requirement, so
            // an intermediate fresh App must not report the captures it did
            // not reach. The episode driver filters the final episode's
            // unfulfilled findings against the merged landed rows too.
            if !final_episode {
                // Fresh Apps cannot see captures authored for later episodes:
                // suppress misses that never landed here. A capture that DID
                // land but could not persist is a real finding and stays.
                let failed_tags: std::collections::HashSet<&str> = capture_rows
                    .iter()
                    .filter(|c| crate::discovery::captures::row_failed(c.status.as_deref()))
                    .map(|c| c.tag.as_str())
                    .collect();
                let unfulfilled = Rule::CaptureUnfulfilled.name().to_string();
                capture_violations.entries.retain(|(rule, target), _| {
                    *rule != unfulfilled || failed_tags.contains(target.as_str())
                });
            }
            violations.merge(&mut capture_violations);
        }

        // Extract the per-frame state digest series if the scenario opted in.
        let state_digest = app
            .world_mut()
            .remove_resource::<crate::digest::StateDigestRecorder>()
            .map(|r| r.digests)
            .unwrap_or_default();

        let capture_lost = sinks::capture_lost();
        let drained = sinks::drain();
        let captured_panic = drained.iter().find_map(|event| match event {
            crate::sinks::Captured::Panic {
                message, location, ..
            } => Some((message.clone(), location.clone())),
            _ => None,
        });
        let mut snap = violations.snapshot();
        // Drain panics/logs captured during the run (including the one
        // that unwound the loop itself) and merge into the snapshot.
        snap.extend(sinks::to_violation_entries(
            drained,
            scenario.strict_warnings,
        ));

        snap.extend(undelivered_input_findings(&input_trace));
        snap.sort_by(|a, b| {
            (a.first_frame, &a.rule, &a.target).cmp(&(
                b.first_frame,
                &b.rule.clone(),
                &b.target.clone(),
            ))
        });

        // The status is decided once, from the final findings, when the
        // report is built (crate::verdict). Until then, findings only add up.
        let escalation = crate::verdict::Escalation::of(&scenario);

        let mut metrics = state.metrics;
        metrics.frame_count = state.frame;
        metrics.crash_detected = crash_detected;
        metrics.worst_frame_ms = state.frame_timing.worst_ms;

        let entities_observable = state.saw_transform_entity || state.saw_ui_entity;
        carry.entities_observable |= entities_observable;

        // Run-end audits, oracle by oracle: judgments that need the whole
        // run (vacuity, deadlines known only at the end). Like the guards
        // above they may demote a Pass. An audit finding is dropped when a
        // guard above already named the same (rule, target).
        if final_episode {
            vacuity_findings(
                &mut snap,
                carry.entities_observable,
                crash_detected,
                &scenario,
                state.frame,
            );
        }
        if final_episode {
            let run_end = crate::oracle::RunEnd {
                invariants: &scenario.invariants,
                last_frame: state.frame,
                tps,
            };
            for oracle in &mut oracles {
                for entry in oracle.audit(app, &run_end) {
                    if !oracle.dedupe()
                        || !snap
                            .iter()
                            .any(|v| v.rule == entry.rule && v.target == entry.target)
                    {
                        snap.push(entry);
                    }
                }
            }
        }
        // The audits are done: take each family's bookkeeping out of the
        // world for the annotation and the held-invariant evidence below.
        let books = crate::held::HeldBooks::take(app.world_mut());

        // oracle_error recurrence annotation: config-class errors are
        // reported once per distinct error class (invariant_eval), but
        // their entry's first/last frame still spans every frame the
        // mistake was observed. Fold that span into the detail so the
        // once-count is self-explaining: `count: 1` with
        // "recurred across frames 0–299; counted once" — recurrence
        // documented, not inflated. Scope: entries that went through
        // the once-guard (tracked in `oracle_error_seen`) — NOT the
        // NaN-family oracle_errors, which may onset mid-run and already
        // carry their own "later samples" clause. Entries with count > 1
        // carry TWO distinct error classes on one invariant (each
        // counted once); leave their details as-is.
        let was_deduped = |target: &str| {
            books
                .watched_inv
                .oracle_error_seen
                .iter()
                .chain(books.watched.oracle_error_seen.iter())
                .any(|k| k.starts_with(target) && k.as_bytes().get(target.len()) == Some(&1))
        };
        for v in snap.iter_mut() {
            if v.rule == crate::rules::Rule::OracleError.name()
                && v.count == 1
                && was_deduped(&v.target)
            {
                v.detail.push_str(&format!(
                    " (recurred across frames {}\u{2013}{}; counted once)",
                    v.first_frame, v.last_frame
                ));
                v.last_detail.push_str(" (counted once)");
            }
        }

        // Action log: one entry per emitted bot action, so a report's claim
        // of bot activity is auditable. It comes from the ActionQueue's own
        // delivery log — the same entry shape (frame, source, action,
        // details) the report audit trail uses.
        let mut action_log: Vec<crate::state::ActionEntry> = Vec::new();
        if let Some(queue) = app
            .world()
            .get_resource::<crate::input::deliver::ActionQueue>()
        {
            action_log.extend(explorer_action_entries(&queue.log));
        }
        // Log-capture honesty: if the harness's capture subscriber lost the
        // write-once global default (typically DefaultPlugins' LogPlugin
        // installed first), log_error/log_warn findings are under-reported
        // for this process. Surface it as an informational violation +
        // report field rather than letting a green report imply "no errors
        // were logged". Non-gating by design (see Rule::is_informational):
        // the condition is environmental, not a game bug. The report FIELD
        // always records the truth (machine-readable); the VIOLATION entry
        // is additionally silenced by the acknowledgment env var (human-
        // facing noise).
        let log_capture_available = sinks::subscriber_won();
        let log_bridge_available = sinks::bridge_won();
        if !log_capture_available
            && std::env::var_os(sinks::ENV_ALLOW_MISSING_LOG_CAPTURE).is_none()
        {
            snap.push(crate::state::ViolationEntry {
                rule: Rule::LogCaptureLost.into(),
                target: "world".to_string(),
                first_frame: 0,
                last_frame: 0,
                count: 1,
                detail: "log capture was OFF for this process (another tracing \
                     subscriber won the global default): log_error/log_warn \
                     findings are under-reported"
                    .to_string(),
                last_detail: "log capture OFF".to_string(),
                meta: None,
                phase: None,
                issue: None,
                suppressed_by: None,
            });
        }

        // Log-bridge honesty: even when the capture subscriber won the
        // tracing global default, the log→tracing bridge can have lost
        // the `log` crate's write-once logger slot (another LogTracer or
        // custom log backend installed first). Without the bridge, all
        // `log`-crate events — bevy's B000x hierarchy validators, wgpu/
        // naga, asset loaders — bypass the capture layer entirely, so
        // log_error/log_warn under-report. Surface it like
        // log_capture_lost: informational (environmental, not a game
        // bug), machine-readable in the report's violations list.
        if log_capture_available
            && !sinks::bridge_won()
            && std::env::var_os(sinks::ENV_ALLOW_MISSING_LOG_CAPTURE).is_none()
        {
            snap.push(crate::state::ViolationEntry {
                rule: Rule::LogBridgeLost.into(),
                target: "world".to_string(),
                first_frame: 0,
                last_frame: 0,
                count: 1,
                detail: "the log→tracing bridge could not be installed (another \
                     `log` crate logger won the global slot): events emitted \
                     through `log` (bevy B000x hierarchy validators, wgpu/naga, \
                     any log-crate user) do not reach the log_error/log_warn \
                     oracles"
                    .to_string(),
                last_detail: "log bridge OFF".to_string(),
                meta: None,
                phase: None,
                issue: None,
                suppressed_by: None,
            });
        }

        // Deterministic ordering: stats accumulate in registry-walk order,
        // which is registration-stable within a run but sort anyway so
        // byte-stability holds across the double run.
        #[cfg(feature = "input-readers")]
        let lw_tap_stats = {
            let mut s = lw_tap_stats;
            s.sort_by(|a, b| (&a.action_map, &a.action).cmp(&(&b.action_map, &b.action)));
            s.dedup();
            s
        };
        // Leafwing reconcile on EVERY run (lw-reader): declared bindings
        // joined with this run's intent-tap evidence. The alarm channel
        // (`declared_but_dead`: proven-dead wiring) needs no probe data.
        // No independent liveness evidence exists, so no
        // `context_unverified` grade is emitted (it would otherwise flag
        // every working binding).
        #[cfg(feature = "input-readers")]
        let lw_reconciled = if lw_declared.is_empty() && lw_tap_stats.is_empty() {
            None
        } else {
            Some(crate::discovery::lw::reconcile_without_liveness(
                &crate::discovery::lw::LwRunEvidence {
                    declared: lw_declared.clone(),
                    stats: lw_tap_stats.clone(),
                },
            ))
        };
        // BEI reconcile (`input-readers`): declared bindings joined with
        // run tap evidence — DeclaredButDead alarms per the locked
        // six-clause conjunction (memo §3.3), plus chord-class and
        // context-inactive notes.
        #[cfg(feature = "input-readers")]
        let bei_findings = if bei_declared.is_empty() && bei_run_stats.is_empty() {
            None
        } else {
            Some(crate::discovery::bei::reconcile(
                &bei_declared,
                &bei_run_stats,
            ))
        };
        // Held-invariant evidence (passing-invariant trace): collected from the
        // accumulator resource plus the watched bookkeeping AFTER the
        // post-run audits (so `failed` judges against the final, audited
        // violation snapshot — an invariant demoted to Fail by a
        // deadline/vacuity audit must not appear as "held").
        let held_bookkeeping = app
            .world_mut()
            .remove_resource::<crate::held::HeldBookkeeping>()
            .unwrap_or_default();
        let held_invariants = held_bookkeeping.collect(
            &scenario.invariants,
            &books.sources(oracles.iter().find_map(|o| o.dangling_sweep())),
            tps,
            &|name| snap.iter().any(|v| v.target == name),
        );
        let last_input = action_log
            .last()
            .map(|a| {
                let details = a
                    .details
                    .as_deref()
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default();
                format!("{} {} @ frame {}{}", a.source, a.action, a.frame, details)
            })
            .or_else(|| {
                input_trace.last().map(|t| {
                    let status = match t.status {
                        crate::state::InputDeliveryStatus::Delivered => "delivered",
                        crate::state::InputDeliveryStatus::Undelivered => "undelivered",
                        crate::state::InputDeliveryStatus::Unresolved => "unresolved",
                    };
                    format!("{} {} @ frame {} ({status})", t.kind, t.code, t.frame)
                })
            });
        let evidence_lost = capture_lost > 0 || !log_capture_available || !log_bridge_available;
        let inconclusive = settle_outcome
            .as_ref()
            .and_then(|s| {
                (s.outcome == crate::state::SettleResult::Timeout)
                    .then(|| "missing readiness".to_string())
            })
            .or_else(|| evidence_lost.then(|| "evidence lost".to_string()));
        let crash_message = crash_detected.then(|| {
            captured_panic
                .as_ref()
                .map(|(message, _)| message.clone())
                .unwrap_or_else(|| "run loop panicked".to_string())
        });
        let crash_location = if crash_detected {
            captured_panic.and_then(|(_, location)| location)
        } else {
            None
        };
        let outcome_inputs = crate::verdict::OutcomeInputs {
            crashed: crash_detected,
            crash_phase: crash_detected.then(|| run_phase.get().to_string()),
            crash_message: crash_message.clone(),
            crash_location,
            inconclusive,
            tick: state.frame,
            last_input,
            ..Default::default()
        };
        let verdict = crate::verdict::classify(&outcome_inputs, &snap, escalation, None);
        let archive = explorer_archive;
        let archive_summary = archive.as_ref().map(|a| a.summary());
        *archive_slot = archive;
        let mut report = PlaytestReport {
            schema_version: 2,
            status: verdict.status,
            inconclusive_reason: verdict.inconclusive_reason,
            violations: snap,
            diagnostics: diagnostics_snap,
            metrics,
            frame_count: state.frame,
            tps: state.tps,
            simulated_duration_s: state.frame as f64 / state.tps as f64,
            wall_time_s,
            error: crash_message,
            action_log,
            input_trace,
            harness_mode: "in_process".to_string(),
            scenario_source: None,
            effective_params: None,
            log_capture_available: Some(log_capture_available),
            log_bridge_available: Some(log_bridge_available),
            capture_lost,
            schedule_shuffle_seed: scenario.schedule_shuffle_seed,
            // The report-writing code runs in the game's own binary
            // (in-process here, takeover child elsewhere), so the
            // reporting process's profile IS the game's profile.
            game_build_profile: Some(crate::discovery::surface::BuildProfile::current()),
            state_digest,
            // Filled by the progress oracle below.
            progress_samples: Vec::new(),
            held_invariants,
            // Fulfilled walkthrough captures, from the engine (one row
            // per landed occurrence; empty for capture-less scenarios —
            // skip-serializing keeps older-schema reports byte-
            // compatible). Crafted AFTER the run loop: pre-crash
            // landings ride the crash report (T10).
            captures: capture_rows,
            // Explore auto-captures ISSUED (r1 BLOCKER 3 fold): the
            // count survives even when a shot's readback races the
            // run end and no row exists — issued minus landed-rows
            // is the honest lost-to-the-runway disclosure.
            explore_captures_issued: scenario
                .explore_captures
                .is_some()
                .then_some(issued_explore_captures),
            #[cfg(feature = "input-readers")]
            lw_declared,
            #[cfg(feature = "input-readers")]
            lw_tap_stats,
            #[cfg(feature = "input-readers")]
            lw_reconciled,
            #[cfg(feature = "input-readers")]
            bei_declared,
            #[cfg(feature = "input-readers")]
            bei_run_stats,
            #[cfg(feature = "input-readers")]
            bei_findings,
            state_trace: state_trace.map(|recorder| recorder.into_result()),
            settle: settle_outcome,
            randomness: None,
            effective_seeds: Vec::new(),
            battery_report_path: None,
            archive: archive_summary,
            coverage: coverage_summary,
            learned: learned_summary,
            capability_census: Some(capability_census),
            #[cfg(feature = "takeover")]
            ui_surface: ui_surface_tracker.into_result(),
            #[cfg(feature = "takeover")]
            entities_on_screen: entities_on_screen_latest,
            // Stamped by compute_finding_summary below — last, after
            // every row it summarizes is final.
            finding_summary: None,
            // Stamped by compute_finding_summary below — the same call
            // that computes finding_summary, so the stamp can never
            // disagree with the split it classifies.
            escalation_context: Default::default(),
            scenario_name: scenario.name.clone(),
            required_journey: scenario.required,
            // Issue-DB surfaces: stamped by the gate below (after every
            // row is final); None until then — parity with pre-gate
            // reports when no issues file was consulted.
            issue_gate: None,
            minted_issues: None,
            // The seeded-run echo lands ONLY when the scenario carried
            // an ensure section AND every entry applied (an aborted
            // apply produces no report with this key — T-ENSURE-3).
            #[cfg(feature = "ensure")]
            ensured: ensured_echo,
            #[cfg(not(feature = "ensure"))]
            ensured: None,
        };
        for oracle in &mut oracles {
            oracle.contribute(&mut report);
        }
        // Top-level finding summary: computed LAST, after every row it
        // summarizes (violations, held_invariants) is final. Uses the
        // SAME escalation context the verdict used, so the counts can
        // never disagree with the status line.
        if config.finalize {
            report.compute_finding_summary_with_prelude_gate(
                scenario.strict_warnings,
                scenario.liveness.progress.require_surface,
                scenario.prelude_errors_gate,
            );
            // NewOrRegressed gate (memo §2): issue-file load + adjudication
            // computed on the FINAL violation snapshot, at the same choke
            // point as the summary so the gate's classification and the
            // summary's can never disagree. Unmatched/known-open/muted
            // matchables carry on as today; NEW and REOPENED-findings flip
            // the status to Fail; vacuity/panic/infrastructure never look
            // the file up. Every matchable gate-relevant finding stays in
            // the report (presence pin) with its `issue` block attached.
            // Runs WITHOUT an issues file never enter this branch at all —
            // report bytes identical to today (parity doctrine).
            if !scenario.required {
                let mut issues_load =
                    crate::issues::LoadOutcome::resolve(None, scenario.name.as_deref())
                        .map_err(ScenarioError::Rejected)?;
                if !issues_load.by_fingerprint.is_empty()
                    || !issues_load.dropped_notes.is_empty()
                    || !issues_load.entry_drop_notes.is_empty()
                {
                    let key = crate::issues::scenario_key(scenario.name.as_deref());
                    let gate = crate::issues::adjudicate(
                        &report.violations,
                        &mut issues_load,
                        &key,
                        scenario.strict_warnings,
                        scenario.liveness.progress.require_surface,
                        scenario.prelude_errors_gate,
                    );
                    for (v, m) in report.violations.iter_mut().zip(gate.matches.iter()) {
                        v.issue = m.clone();
                    }
                    let reopened = crate::verdict::classify(
                        &outcome_inputs,
                        &report.violations,
                        escalation,
                        Some(&gate),
                    );
                    report.status = reopened.status;
                    report.inconclusive_reason = reopened.inconclusive_reason;
                    report.issue_gate = Some(gate);
                }
                // Mint (memo §2.4): only when the opt-in env var is set — the
                // discover->mint->commit flow. Always leaves the loud witness
                // block, even when it minted/refused nothing. Lint mode refuses
                // (plugin-side); a crash never reaches this tail by construction
                // (review round-1 B2 fold: the mint block below is now GATED on
                // the run not having crashed, making the `crashing runs never
                // reach here` doc in issues.rs empirically true — a crash run
                // mints nothing, updates nothing, refuses nothing).
                if !report.status.is_crash()
                    && std::env::var_os(crate::issues::ENV_UPDATE_ISSUES)
                        .is_some_and(|v| !v.is_empty())
                {
                    if let Some(path) = issues_load.path.as_deref() {
                        let key = crate::issues::scenario_key(scenario.name.as_deref());
                        match crate::issues::mint(
                            path,
                            &report.violations,
                            &key,
                            scenario.strict_warnings,
                            scenario.liveness.progress.require_surface,
                            scenario.prelude_errors_gate,
                            "in_process",
                        ) {
                            Ok(m) => report.minted_issues = Some(m),
                            Err(note) => {
                                // Loud, never silent: a failed mint surfaces on
                                // the report it was meant to witness.
                                report.minted_issues = Some(crate::issues::MintedIssues {
                                    minted: vec![],
                                    updated: vec![],
                                    refused: vec![note],
                                });
                            }
                        }
                    } else {
                        report.minted_issues = Some(crate::issues::MintedIssues {
                            minted: vec![],
                            updated: vec![],
                            refused: vec![format!(
                                "mint refused: no issues file resolvable ({} not set)",
                                crate::issues::ENV_ISSUES_FILE
                            )],
                        });
                    }
                }
            } else {
                refuse_mint_on_required_journey(&mut report);
            }
        }
        if !final_episode {
            carry.oracle_books = Some(books);
            for oracle in &mut oracles {
                if let Some(sweep) = oracle.take_dangling_sweep() {
                    carry.dangling = Some(sweep);
                    break;
                }
            }
        }
        Ok((report, signal))
    }
}

/// Build a Crash report for a panic or readiness/startup failure outside the
/// guarded run catch. The phase is derived from the captured panic event when
/// present, otherwise from the caller's current phase (setup/prelude/run/
/// finalize). Captured panic/log events merge as violations so diagnostics
/// survive and status/violation phases agree.
fn setup_crash_report(
    scenario: &Scenario,
    drained: Vec<crate::sinks::Captured>,
    fallback_message: &str,
    fallback_phase: &str,
) -> PlaytestReport {
    let captured_panic = drained.iter().find_map(|event| match event {
        crate::sinks::Captured::Panic {
            message,
            location,
            phase,
            ..
        } => Some((message.clone(), location.clone(), *phase)),
        _ => None,
    });
    let message = captured_panic
        .as_ref()
        .map(|(message, _, _)| message.clone())
        .unwrap_or_else(|| fallback_message.to_string());
    let location = captured_panic
        .as_ref()
        .and_then(|(_, location, _)| location.clone());
    let phase = captured_panic
        .as_ref()
        .map(|(_, _, phase)| phase.to_string())
        .unwrap_or_else(|| fallback_phase.to_string());
    let mut report = PlaytestReport::crashed_empty();
    report.status = crate::enums::PlaytestStatus::Crash {
        phase,
        message: Some(message.clone()),
        location,
    };
    report.error = Some(message);
    let mut violations = crate::sinks::to_violation_entries(drained, scenario.strict_warnings);
    violations.sort_by(|a, b| {
        (a.first_frame, &a.rule, &a.target).cmp(&(b.first_frame, &b.rule, &b.target))
    });
    report.violations = violations;
    report.metrics.crash_detected = true;
    report.tps = scenario.tps as u64;
    report.log_capture_available = Some(crate::sinks::subscriber_won());
    report.log_bridge_available = Some(crate::sinks::bridge_won());
    report.capture_lost = crate::sinks::capture_lost();
    report.schedule_shuffle_seed = scenario.schedule_shuffle_seed;
    report.scenario_name = scenario.name.clone();
    report.required_journey = scenario.required;
    report.compute_finding_summary_with_prelude_gate(
        scenario.strict_warnings,
        scenario.liveness.progress.require_surface,
        scenario.prelude_errors_gate,
    );
    report
}

/// Required journeys run with the issue system off. A mint opt-in on a
/// required journey is refused loudly rather than silently ignored:
/// the report carries the refusal witness and stderr names it.
fn refuse_mint_on_required_journey(report: &mut PlaytestReport) {
    if std::env::var_os(crate::issues::ENV_UPDATE_ISSUES).is_some_and(|v| !v.is_empty()) {
        let refusal = format!(
            "mint refused: {} is incompatible with required journeys — \
             required journeys run with the issue gate off",
            crate::issues::ENV_UPDATE_ISSUES
        );
        eprintln!("bevy_playtest: {refusal}");
        report.minted_issues = Some(crate::issues::MintedIssues {
            minted: vec![],
            updated: vec![],
            refused: vec![refusal],
        });
    }
}

/// Finalize a merged report against the complete combined violations:
/// recompute the finding summary, load the issue DB, run the gate, and
/// mint when opted in. Mirrors `run_scenario_inner`'s tail so a
/// standalone run and the episode driver share one behavior.
pub(super) fn finalize_merged_report(
    report: &mut PlaytestReport,
    scenario: &Scenario,
    crash_detected: bool,
) -> Result<(), ScenarioError> {
    let escalation = crate::verdict::Escalation::of(scenario);
    report.issue_gate = None;
    report.minted_issues = None;
    for v in report.violations.iter_mut() {
        v.issue = None;
    }
    report.required_journey = scenario.required;
    let evidence_lost = report.capture_lost > 0
        || report.log_capture_available == Some(false)
        || report.log_bridge_available == Some(false);
    let existing_inconclusive = report
        .inconclusive_reason
        .clone()
        .or_else(|| match &report.status {
            PlaytestStatus::Inconclusive { reason } => Some(reason.clone()),
            _ => None,
        })
        .or_else(|| evidence_lost.then(|| "evidence lost".to_string()));
    let (crash_phase, crash_message, crash_location) = match &report.status {
        PlaytestStatus::Crash {
            phase,
            message,
            location,
        } if crash_detected => (Some(phase.clone()), message.clone(), location.clone()),
        _ if crash_detected => (
            Some("run".to_string()),
            report
                .error
                .clone()
                .or_else(|| Some("run loop panicked".to_string())),
            None,
        ),
        _ => (None, None, None),
    };
    let existing_last_input = match &report.status {
        PlaytestStatus::GameFailure {
            last_input: Some(last_input),
            ..
        } => Some(last_input.clone()),
        _ => None,
    };
    let inputs = crate::verdict::OutcomeInputs {
        crashed: crash_detected,
        crash_phase,
        crash_message,
        crash_location,
        inconclusive: existing_inconclusive,
        tick: report.frame_count,
        last_input: report.last_input_text().or(existing_last_input),
        ..Default::default()
    };
    let verdict = crate::verdict::classify(&inputs, &report.violations, escalation, None);
    report.status = verdict.status;
    report.inconclusive_reason = verdict.inconclusive_reason;
    report.compute_finding_summary_with_prelude_gate(
        scenario.strict_warnings,
        scenario.liveness.progress.require_surface,
        scenario.prelude_errors_gate,
    );
    let mut issues_load = if scenario.required {
        None
    } else {
        Some(
            crate::issues::LoadOutcome::resolve(None, scenario.name.as_deref())
                .map_err(ScenarioError::Rejected)?,
        )
    };
    if let Some(issues_load) = issues_load.as_mut() {
        if !issues_load.by_fingerprint.is_empty()
            || !issues_load.dropped_notes.is_empty()
            || !issues_load.entry_drop_notes.is_empty()
        {
            let key = crate::issues::scenario_key(scenario.name.as_deref());
            let gate = crate::issues::adjudicate(
                &report.violations,
                issues_load,
                &key,
                scenario.strict_warnings,
                scenario.liveness.progress.require_surface,
                scenario.prelude_errors_gate,
            );
            for (v, m) in report.violations.iter_mut().zip(gate.matches.iter()) {
                v.issue = m.clone();
            }
            let reopened =
                crate::verdict::classify(&inputs, &report.violations, escalation, Some(&gate));
            report.status = reopened.status;
            report.inconclusive_reason = reopened.inconclusive_reason;
            report.issue_gate = Some(gate);
        }
    }
    if let Some(issues_load) = issues_load.as_ref() {
        if !report.status.is_crash()
            && std::env::var_os(crate::issues::ENV_UPDATE_ISSUES).is_some_and(|v| !v.is_empty())
        {
            if let Some(path) = issues_load.path.as_deref() {
                let key = crate::issues::scenario_key(scenario.name.as_deref());
                match crate::issues::mint(
                    path,
                    &report.violations,
                    &key,
                    scenario.strict_warnings,
                    scenario.liveness.progress.require_surface,
                    scenario.prelude_errors_gate,
                    "in_process",
                ) {
                    Ok(m) => report.minted_issues = Some(m),
                    Err(note) => {
                        report.minted_issues = Some(crate::issues::MintedIssues {
                            minted: vec![],
                            updated: vec![],
                            refused: vec![note],
                        });
                    }
                }
            } else {
                report.minted_issues = Some(crate::issues::MintedIssues {
                    minted: vec![],
                    updated: vec![],
                    refused: vec![format!(
                        "mint refused: no issues file resolvable ({0} not set)",
                        crate::issues::ENV_ISSUES_FILE
                    )],
                });
            }
        }
    }
    if scenario.required {
        refuse_mint_on_required_journey(report);
    }
    Ok(())
}

struct ReplayPrefix {
    target: crate::input::archive::PlaceKey,
    pre_place: Option<crate::input::archive::PlaceKey>,
    pre_seen: bool,
    actions: std::collections::VecDeque<crate::input::action::Action>,
    match_streak: u32,
    delivered_frame: Option<u64>,
    prefix_done_frame: Option<u64>,
    finished: bool,
}

fn update_replay_target(
    prefix: &mut ReplayPrefix,
    remapped: &std::collections::BTreeMap<
        crate::input::archive::PlaceKey,
        crate::input::archive::PlaceKey,
    >,
) {
    if let Some(new_key) = remapped.get(&prefix.target) {
        prefix.target = *new_key;
    }
}
/// The Leafwing declared-tier LATCH rule (`input-readers`): the
/// driver captures once and stops re-reading, so it may latch only
/// on a read worth keeping — one with a NON-PAD row. A pad-only
/// InputMap at boot must NOT latch (a keyboard map spawned later
/// would never be read). While unlatched, the loop still STORES
/// each read (review round 6, item 2): the pad rows are real
/// evidence and must reach `PlaytestReport::lw_declared`.
#[cfg(all(test, feature = "input-readers"))]
mod lw_latch_tests {
    use crate::discovery::lw::LwDeclaration;

    fn row(kind: &str, input: &str) -> LwDeclaration {
        LwDeclaration {
            action: "Jump".to_string(),
            input: input.to_string(),
            input_kind: kind.to_string(),
            chord: false,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        }
    }

    #[test]
    fn a_pad_only_read_never_latches() {
        // Boot with a pad-only InputMap: rows exist (the chord work
        // kept them), but not one is readable as a key/mouse
        // binding — the driver keeps polling instead of latching.
        let pad_only = vec![row("GamepadButton", "south")];
        assert!(
            !super::lw_should_capture(&pad_only),
            "a pad-only map must not latch"
        );
        assert!(
            !super::lw_should_capture(&[]),
            "an empty read never latches"
        );
    }

    #[test]
    fn the_first_non_pad_row_latches() {
        // A mixed read: any keyboard/mouse row is worth keeping.
        let mixed = vec![row("GamepadAxis", "left_stick_x"), row("KeyCode", "KeyW")];
        assert!(
            super::lw_should_capture(&mixed),
            "one non-pad row is enough to latch"
        );
        // A keyboard-only read latches, as it always did.
        let keyboard = vec![row("KeyCode", "KeyW")];
        assert!(super::lw_should_capture(&keyboard));
    }

    /// Review round 9, item 4 (round 10, item 6, corrected): once
    /// rows have been seen, a SMALLER PAD-ONLY read never overwrites
    /// them — a despawning pad-only map (leaving an empty read) does
    /// not erase the evidence already collected; an equal or larger
    /// read does replace.
    #[test]
    fn a_smaller_read_never_overwrites_kept_rows() {
        assert!(super::lw_read_replaces(0, 1), "growth replaces");
        assert!(super::lw_read_replaces(2, 2), "equal replaces");
        assert!(
            !super::lw_read_replaces(2, 0),
            "an empty read after a despawn keeps the seen rows"
        );
        assert!(
            !super::lw_read_replaces(3, 1),
            "a shrinking read keeps the bigger, already-seen evidence"
        );
        assert!(
            super::lw_read_replaces(0, 0),
            "empty kept, empty fresh: replaces (nothing to lose)"
        );
    }

    /// Review round 10, item 6: the STORE decision is decoupled from
    /// the LATCH decision. A latching (non-pad-bearing) read ALWAYS
    /// stores before latching — a 1-row keyboard map after a 3-row
    /// pad map must reach the report, not be eaten by the size rule;
    /// a pad-only fresh read still needs the size rule against the
    /// kept rows.
    #[test]
    fn a_latching_read_always_stores_even_when_smaller() {
        // Kept: a 3-row pad read. Fresh: a 1-row KEYBOARD read —
        // smaller, but it latches, so its rows must be stored.
        let pad_rows = vec![
            row("GamepadButton", "south"),
            row("GamepadButton", "north"),
            row("GamepadButton", "west"),
        ];
        let keyboard_fresh = vec![row("KeyCode", "KeyW")];
        assert!(
            super::lw_fresh_read_wins(pad_rows.len(), &keyboard_fresh),
            "a smaller LATCHING read still stores: keyboard evidence beats the size rule"
        );
        // Pad-only fresh reads keep the size rule: a shrinking pad
        // read must not erase the kept rows.
        let pad_fresh = vec![row("GamepadButton", "south")];
        assert!(
            !super::lw_fresh_read_wins(pad_rows.len(), &pad_fresh),
            "a smaller pad-only read keeps the bigger, already-seen evidence"
        );
        // Equal-size pad read: replaces (monotone).
        assert!(super::lw_fresh_read_wins(pad_rows.len(), &pad_rows.clone()));
        // Empty kept: everything wins.
        assert!(super::lw_fresh_read_wins(0, &pad_fresh));
        assert!(
            super::lw_fresh_read_wins(0, &[]),
            "nothing kept, nothing fresh: a store is a no-op either way"
        );
    }
}

#[cfg(test)]
mod replay_target_rekey_tests {
    use super::*;
    use crate::input::archive::PlaceKey;

    #[test]
    fn active_replay_target_is_updated_by_rekey_mapping() {
        let old = PlaceKey::new(1, 2, 3);
        let new = PlaceKey::new(4, 5, 6);
        let mut prefix = ReplayPrefix {
            target: old,
            pre_place: None,
            pre_seen: false,
            actions: std::collections::VecDeque::new(),
            match_streak: 0,
            delivered_frame: None,
            prefix_done_frame: None,
            finished: false,
        };
        let mut remapped = std::collections::BTreeMap::new();
        remapped.insert(old, new);
        update_replay_target(&mut prefix, &remapped);
        assert_eq!(prefix.target, new);
    }
}

#[cfg(test)]
mod readiness_deadline_tests {
    use super::*;

    struct NeverReady;

    impl bevy_app::Plugin for NeverReady {
        fn build(&self, _app: &mut App) {}
        fn ready(&self, _app: &App) -> bool {
            false
        }
    }

    #[test]
    fn plugin_readiness_spin_respects_wall_deadline() {
        let mut app = App::new();
        app.add_plugins(NeverReady);
        let deadline = std::time::Instant::now();
        let err = crate::driver::finish_plugins_until(&mut app, deadline)
            .expect_err("never-ready plugin must hit the wall deadline");
        assert!(err.contains("readiness deadline"), "{err}");
    }
}

#[cfg(test)]
mod crash_report_phase_tests {
    use super::*;

    #[test]
    fn captured_panic_phase_drives_crash_status_phase() {
        let mut scenario: Scenario = serde_json::from_str(
            r#"{"bot":{"type":"scripted","passive":true},"duration_s":1.0,"tps":60}"#,
        )
        .unwrap();
        scenario.liveness.timeout_s = 1.0;
        let drained = vec![crate::sinks::Captured::Panic {
            message: "post-loop boom".to_string(),
            location: Some("game.rs:1".to_string()),
            frame: 0,
            phase: "finalize",
        }];
        let report = setup_crash_report(&scenario, drained, "fallback", "run");
        match &report.status {
            crate::enums::PlaytestStatus::Crash { phase, .. } => {
                assert_eq!(phase, "finalize");
            }
            other => panic!("expected Crash, got {other:?}"),
        }
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == "panic" && v.phase.as_deref() == Some("finalize")),
            "violation phase must agree with status: {:?}",
            report.violations
        );
    }
}
