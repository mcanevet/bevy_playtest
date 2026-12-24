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
use crate::enums::BotType;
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

/// Driver-side lifecycle metadata for one `input_trace` entry. The
/// active interval is `[entry.frame, end)` where `end` is the known
/// scheduled release frame or the frame on which an explicit release
/// write was observed.
#[derive(Clone, Debug, Default)]
struct PressMeta {
    release_frame: Option<u64>,
    closed_frame: Option<u64>,
}

impl PressMeta {
    fn active_at(&self, frame: u64) -> bool {
        match self.release_frame.or(self.closed_frame) {
            Some(end) => frame < end,
            None => true,
        }
    }
}

/// Attribute a game-side `consume(code)` call to the current command
/// for that code. Only the most recent press emitted at or before
/// `frame` is considered: if it is still active and not yet consumed,
/// stamp it; repeated consumption during the same acknowledged hold,
/// consumption after release/expiry, and consumption of an unknown
/// code are no-ops and never fall back to an older press.
fn attribute_consumption(
    trace: &mut [crate::state::InputTraceEntry],
    meta: &[PressMeta],
    code: &str,
    frame: u64,
) {
    let Some(idx) = trace
        .iter()
        .rposition(|entry| entry.code == code && entry.frame <= frame)
    else {
        return;
    };
    let Some(press_meta) = meta.get(idx) else {
        return;
    };
    if trace[idx].consumed_frame.is_some() || !press_meta.active_at(frame) {
        return;
    }
    trace[idx].consumed_frame = Some(frame);
}

/// Resolves the pending-press ledger each frame, appending the
/// settled trace entries. Called by the driver loop AFTER
/// `app.update()`: injection runs in `PreUpdate` before `InputSystems`,
/// and translation (InputPlugin or the harness fallback) completes in
/// the same frame, so the check observes the injection frame itself.
fn resolve_input_deliveries(
    world: &mut bevy_ecs::world::World,
    pending: &mut Vec<PendingDelivery>,
    trace: &mut Vec<crate::state::InputTraceEntry>,
    meta: &mut Vec<PressMeta>,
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
        meta.push(PressMeta {
            release_frame: p.release_frame,
            closed_frame: None,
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
    meta: &mut Vec<PressMeta>,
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
        meta.push(PressMeta {
            release_frame: p.release_frame,
            closed_frame: None,
        });
    }
}

/// Whether every declared resource/component invariant has a witness
/// within its authored deadline. Validation rejects other rule kinds when
/// `end_when_all_witnessed` is enabled, so this list is exhaustive there.
fn all_required_invariants_witnessed_in_time(
    world: &bevy_ecs::world::World,
    scenario: &Scenario,
) -> bool {
    if scenario.invariants.is_empty() {
        return false;
    }
    let resources = world.get_resource::<crate::invariant_eval::WatchedResources>();
    let components = world.get_resource::<crate::invariant_eval::WatchedInvariants>();
    scenario.invariants.iter().all(|inv| {
        let first_held = match inv.rule {
            crate::enums::InvariantRule::ResourceCheck => {
                resources.and_then(|w| w.first_held_frame.get(&inv.name).copied())
            }
            crate::enums::InvariantRule::ComponentCheck => {
                components.and_then(|w| w.first_held_frame.get(&inv.name).copied())
            }
            _ => return false,
        };
        let Some(frame) = first_held else {
            return false;
        };
        match inv.eventually_s {
            Some(deadline_s) => {
                frame <= crate::invariant_eval::deadline_frame(deadline_s, u64::from(scenario.tps))
            }
            None => true,
        }
    })
}

/// Whether the authored timeline (including hold and repeat tails) has
/// reached its scheduled end by `frame`. This is only the scheduling
/// condition; delivery is checked separately from the input trace.
fn scheduled_input_horizon_reached(scenario: &Scenario, frame: u64) -> bool {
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

/// Whether every scheduled press/click was actually emitted and observed
/// as delivered on the engine channel, and the full scheduled timeline
/// (including hold/repeat tails) has elapsed. Scheduled-but-undelivered
/// inputs must not satisfy early completion.
fn scheduled_inputs_delivered(
    scenario: &Scenario,
    frame: u64,
    trace: &[crate::state::InputTraceEntry],
) -> bool {
    if !scheduled_input_horizon_reached(scenario, frame) {
        return false;
    }
    let mut delivered: std::collections::HashMap<(u64, &'static str, String), usize> =
        std::collections::HashMap::new();
    for entry in trace {
        if entry.status == crate::state::InputDeliveryStatus::Delivered {
            let kind = if entry.kind == "key" {
                "key"
            } else if entry.kind == "mouse_button" {
                "mouse_button"
            } else {
                continue;
            };
            *delivered
                .entry((entry.frame, kind, entry.code.clone()))
                .or_insert(0) += 1;
        }
    }
    let mut consume = |frame: u64, kind: &'static str, code: String| -> bool {
        let Some(count) = delivered.get_mut(&(frame, kind, code)) else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        true
    };
    for bot in scenario.effective_bots() {
        for kp in &bot.key_presses {
            let Some(canonical) = crate::scenario::normalize_key_name(&kp.key) else {
                return false;
            };
            let Some(code) = keycode_from_canonical(canonical) else {
                return false;
            };
            if !consume(kp.frame, "key", format!("{code:?}")) {
                return false;
            }
        }
        for click in &bot.mouse_clicks {
            let Some(button) = mouse_button_from_canonical(&click.button) else {
                continue;
            };
            let code = format!("{button:?}").to_ascii_lowercase();
            if !consume(click.frame, "mouse_button", code) {
                return false;
            }
        }
    }
    true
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

/// Frozen-world grace derived from the scenario's liveness timeout:
/// one source of truth, honoring `liveness.timeout_s`.
fn derive_frozen_grace_frames(scenario: &Scenario) -> Result<u64, ScenarioError> {
    crate::scenario::seconds_to_ticks_ceil(scenario.liveness.timeout_s, scenario.tps)
        .map(|ticks| ticks.max(1))
        .ok_or_else(|| {
            ScenarioError::Rejected(format!(
                "liveness.timeout_s {} cannot be represented as a tick count",
                scenario.liveness.timeout_s
            ))
        })
}

/// Total recorded ticks derived from `duration_s` and `tps`.
fn derive_total_ticks(scenario: &Scenario) -> Result<u64, ScenarioError> {
    crate::scenario::seconds_to_ticks_ceil(scenario.duration_s, scenario.tps).ok_or_else(|| {
        ScenarioError::Rejected(format!(
            "duration_s {} cannot be represented as a tick count",
            scenario.duration_s
        ))
    })
}

/// Whether the observation window after early completion has elapsed.
fn early_completion_window_elapsed(scenario: &Scenario, frame: u64, complete_at: u64) -> bool {
    let window_frames = crate::scenario::seconds_to_ticks_ceil(
        scenario.observation_window_s.unwrap_or(0.0),
        scenario.tps,
    )
    .unwrap_or(0);
    frame.saturating_sub(complete_at) >= window_frames
}

/// Informational findings for unavailable log evidence. The report fields
/// always record availability; these entries surface the loss unless the
/// caller acknowledged it via the environment escape hatch.
fn log_availability_findings(
    log_capture_available: bool,
    log_bridge_available: bool,
    acknowledged: bool,
) -> Vec<crate::state::ViolationEntry> {
    let mut findings = Vec::new();
    if acknowledged {
        return findings;
    }
    if !log_capture_available {
        findings.push(crate::state::ViolationEntry {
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
            suppressed_by: None,
        });
    } else if !log_bridge_available {
        findings.push(crate::state::ViolationEntry {
            rule: Rule::LogBridgeLost.into(),
            target: "world".to_string(),
            first_frame: 0,
            last_frame: 0,
            count: 1,
            detail: "the log\u{2192}tracing bridge could not be installed (another \
                 `log` crate logger won the global slot): events emitted \
                 through `log` (bevy B000x hierarchy validators, wgpu/naga, \
                 any log-crate user) do not reach the log_error/log_warn \
                 oracles"
                .to_string(),
            last_detail: "log bridge OFF".to_string(),
            meta: None,
            phase: None,
            suppressed_by: None,
        });
    }
    findings
}

/// Report-visible inconclusive reason derived from settle outcome and
/// evidence availability.
fn derive_inconclusive_reason(
    settle_outcome: Option<&crate::state::SettleOutcome>,
    evidence_lost: bool,
) -> Option<String> {
    settle_outcome
        .and_then(|s| {
            (s.outcome == crate::state::SettleResult::Timeout)
                .then(|| "missing readiness".to_string())
        })
        .or_else(|| evidence_lost.then(|| "evidence lost".to_string()))
}

/// Explore auto-captures: frames between the bot's first reach of
/// a new milestone and the shot firing. The 2-frame default gives
/// transient visuals (flashes, wipes, the move's own landing shake)
/// time to drain before the PNG freezes the moment.
/// Auto shots ride the same one-in-flight readback wire as authored
/// captures; when a
/// DUE authored capture appears during an in-flight auto readback
/// the authored retry wins the NEXT slot (index order favors
/// authored specs), but a readback already in flight cannot be
/// preempted. In the razor-thin end-of-run race this can cost an
/// authored capture its runway — an authored `capture_unfulfilled`
/// induced by auto traffic. The window is bounded by one readback
/// latency at run end; yielding the wire to authored specs over
/// the last N frames was judged not worth the added scheduler
/// state at this ceiling.
#[cfg(feature = "screen")]
pub(super) const EXPLORE_CAPTURE_SETTLE_FRAMES: u64 = 2;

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

/// Marker recording that an `App` has been consumed by a run.
#[derive(Resource)]
struct RunConsumed;

/// Run one scenario against an already-built `App`.
///
/// Returns a structured report with violations, metrics, and action log.
///
/// The app is consumed: the driver registers systems and installs
/// harness resources on it. Each scenario requires a fresh `App`; a
/// second call on the same app is rejected with
/// [`ScenarioError::Rejected`]. Build a new app for every run (a factory
/// function is usually simplest).
pub fn run_scenario(app: &mut App, scenario: &Scenario) -> Result<PlaytestReport, ScenarioError> {
    if app.world().get_resource::<RunConsumed>().is_some() {
        return Err(ScenarioError::Rejected(
            "run_scenario requires a fresh App: this app was already used by a previous \
             run_scenario call (build a new App for each scenario)"
                .into(),
        ));
    }
    run_scenario_inner(app, scenario)
}

/// Apply the resolved ensure plan at the seed instant. Shared by
/// the plain loop's
/// `i == 0` branch and the settle prelude's pre-settle point — both
/// apply at the SAME semantic instant (after the first update, before
/// the next tick is driven or scored). Patch zero-select stays the
/// ONE apply-time rejection; the caller turns the error into the
/// Rejected stub.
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

fn run_scenario_inner(app: &mut App, scenario: &Scenario) -> Result<PlaytestReport, ScenarioError> {
    validate_scenario(scenario)?;

    // Settle runs insert the pass-labelled resource before the first
    // update (before Startup). Non-settle plain runs deliberately do
    // NOT insert it: a resource entity would shift entity IDs and
    // progress counts relative to pre-settle reports, breaking the
    // bit-for-bit unchanged contract (absence means pass A).
    if scenario.settle_assets && app.world().get_resource::<ReplayPass>().is_none() {
        app.insert_resource(ReplayPass(Pass::A));
    }
    // Readiness hook: harness-installed and Pending before the first
    // update of settle-enabled runs. Insert-if-absent, so a
    // game that re-marks readiness keeps a ready hook. Inert in
    // non-settle runs (the driver never reads it; game calls insert
    // on demand).
    if scenario.settle_assets {
        PlaytestSettleReady::insert_marked(app.world_mut());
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
    let _run_guard = sinks::try_acquire_run().map_err(ScenarioError::Rejected)?;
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
        app.world_mut().insert_resource(RunConsumed);
        return Ok(setup_crash_report(&scenario, drained, &msg, "setup"));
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
            run_scenario_guarded(app, scenario, &run_phase)
        }))
    };
    crate::system_error::restore(app, restoration);
    let result = match guarded_result {
        Ok(result) => result,
        Err(_) => {
            let drained = sinks::drain();
            let phase = run_phase.get();
            Ok(setup_crash_report(
                &crash_scenario,
                drained,
                &format!("{phase} panicked"),
                phase,
            ))
        }
    };
    app.world_mut().insert_resource(RunConsumed);
    result
}

fn run_scenario_guarded(
    app: &mut App,
    scenario: Scenario,
    run_phase: &std::cell::Cell<&'static str>,
) -> Result<PlaytestReport, ScenarioError> {
    let mut ctx = RunCtx::setup(app, scenario, run_phase)?;
    ctx.drive(app);
    ctx.finalize(app)
}

/// Loop-local bookkeeping owned alongside the run context between
/// setup and finalization.
struct LoopState {
    explorer_bot: bool,
    reaction_detector: crate::input::reaction::ReactionDetector,
    scheduler: crate::input::scheduler::Scheduler,
    ingested: usize,
    explorer_seen: std::collections::BTreeMap<String, crate::input::surface::Evidence>,
    visited_milestones: std::collections::BTreeSet<u64>,
    explorer_last_reaction_frame: Option<u64>,
    explorer_last_probe_frame: Option<u64>,
    explorer_learned: std::collections::BTreeSet<Vec<usize>>,
    tiers: super::explorer::ExplorerTiers,
    code_chords_pads: super::explorer::ExplorerChordsPads,
    settle_abort: bool,
    app_exited: bool,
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
    run_phase: &'a std::cell::Cell<&'static str>,
    tps: u64,
    capability_census: crate::discovery::census::CapabilityCensus,
    oracles: Vec<Box<dyn crate::oracle::Oracle>>,
    record_digest: bool,
    input_trace: Vec<crate::state::InputTraceEntry>,
    press_meta: Vec<PressMeta>,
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
    coverage_summary: Option<crate::state::CoverageSummary>,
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

/// Observe and record a Bevy `AppExit` request after an app update.
/// Clean exits are informational and stop the driver; error exits gate
/// the run (`app_exit_error`) so they cannot end in a misleading Pass.
fn record_app_exit(app: &mut App, exit: bevy_app::AppExit, frame: u64) {
    let Some(mut violations) = app.world_mut().get_resource_mut::<RunViolations>() else {
        return;
    };
    match exit {
        bevy_app::AppExit::Success => violations.0.report(
            Rule::AppExit,
            "app",
            format!(
                "the game requested a clean application exit (AppExit::Success) at frame {frame}; the driver stopped updating the app"
            ),
            frame,
        ),
        bevy_app::AppExit::Error(code) => violations.0.report(
            Rule::AppExitError,
            "app",
            format!(
                "the game requested an error application exit (AppExit::Error({})) at frame {frame}; the driver stopped updating the app",
                code.get()
            ),
            frame,
        ),
    }
}

#[cfg(feature = "screen")]
fn start_capture_engine(
    app: &mut App,
    scenario: &Scenario,
) -> Result<Option<crate::discovery::captures::CaptureEngine>, ScenarioError> {
    if scenario.captures.is_empty() && scenario.explore_captures.is_none() {
        return Ok(None);
    }
    let mut event_watches: Vec<Option<crate::discovery::captures::EventWatch>> =
        scenario.captures.iter().map(|_| None).collect();
    if scenario.captures.iter().any(|cap| cap.on_event.is_some()) {
        let channels = crate::discovery::captures::registered_message_channels(app.world())
            .map_err(|why| ScenarioError::Rejected(why.to_string()))?;
        for (index, cap) in scenario.captures.iter().enumerate() {
            let Some(short_name) = cap.on_event.as_deref() else {
                continue;
            };
            let watch = crate::discovery::captures::resolve_event_short_name(&channels, short_name)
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
                    return Err(ScenarioError::Rejected(format!(
                        "capture '{}' — on_event resolution failed: {why}",
                        cap.tag
                    )));
                }
            }
        }
    }
    Ok(Some(crate::discovery::captures::CaptureEngine::new(
        scenario,
        scenario.name.as_deref(),
        event_watches,
    )))
}

/// Register the driver's scheduled systems: input injection before Bevy's
/// `InputSystems` and the frozen-world oracle in `Update`. UI-liveness
/// observation is registered separately by the run setup under `takeover`.
fn install_driver_systems(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            (
                scripted_bot_system.run_if(is_scripted_bot),
                scripted_mouse_system,
                scripted_motion_system,
                scripted_scroll_system,
                scripted_gamepad_system,
            )
                .chain()
                .run_if(not(resource_exists::<crate::input::deliver::ActionQueue>))
                .run_if(not(resource_exists::<SettlePreludeActive>)),
            crate::input::deliver::deliver_actions_system
                .run_if(resource_exists::<crate::input::deliver::ActionQueue>)
                .run_if(|scenario: Res<ScenarioResource>| {
                    !scenario.0.bot.as_ref().is_some_and(|bot| bot.passive)
                })
                .run_if(not(resource_exists::<SettlePreludeActive>)),
        )
            .before(bevy_input::InputSystems),
    );
    app.add_systems(
        Update,
        (frozen_world_oracle_system,).run_if(not(resource_exists::<SettlePreludeActive>)),
    );
}

fn report_log_level_tamper(app: &mut App, frame: u64) {
    if sinks::log_level_tampered() != Some(true) {
        return;
    }
    if let Some(mut violations) = app.world_mut().get_resource_mut::<RunViolations>() {
        violations.0.report(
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

#[cfg(feature = "input-readers")]
fn observe_leafwing(
    app: &mut App,
    declared_state: &mut Vec<crate::discovery::lw::LwDeclaration>,
    tap_stats: &mut Vec<crate::discovery::lw::LwTapStats>,
    captured: &mut bool,
) {
    if !*captured {
        let declared = crate::discovery::lw::read_declared(app.world());
        if lw_fresh_read_wins(declared_state.len(), &declared) {
            *declared_state = declared.clone();
        }
        if lw_should_capture(&declared) {
            *captured = true;
        }
    }
    let pressed = crate::discovery::lw::pressed_keys_this_frame(app.world());
    let held = crate::discovery::lw::held_inputs_this_frame(app.world());
    crate::discovery::lw::tap_manager_pipeline(
        app.world(),
        &pressed,
        &held,
        declared_state,
        tap_stats,
    );
}

#[cfg(feature = "input-readers")]
fn observe_bei(
    app: &mut App,
    declared_state: &mut Vec<crate::discovery::bei::BeiDeclaration>,
    run_stats: &mut Vec<crate::discovery::bei::BeiRunStat>,
    captured: &mut bool,
) {
    if !*captured {
        let declared = crate::discovery::bei::read_declared(app.world());
        if !declared.is_empty() {
            *declared_state = declared;
            *captured = true;
            if let Some(mut res) = app.world_mut().get_resource_mut::<BeiKeySurface>() {
                res.keys = crate::discovery::bei::declared_key_pool(declared_state);
            }
        }
    }
    for row in crate::discovery::bei::tap_manager_pipeline(
        app.world(),
        crate::discovery::bei::pressed_keys_this_frame(app.world()),
    ) {
        row.absorb_into(run_stats);
    }
}

#[cfg(feature = "takeover")]
fn observe_ui_surface(
    world: &mut bevy_ecs::world::World,
    frame: u64,
    recapture_interval: u64,
    ran_states: &[String],
    tracker: &mut crate::discovery::ui_surface::UiSurfaceTracker,
    (recapture_next, explorer_learned): (&mut bool, &std::collections::BTreeSet<Vec<usize>>),
    entities_on_screen_latest: &mut Option<
        crate::discovery::entities_on_screen::EntitiesOnScreenDump,
    >,
) {
    if !ran_states.is_empty() || *recapture_next {
        tracker.request_recapture();
    }
    *recapture_next = !ran_states.is_empty();
    let eos_capture_now =
        tracker.recapture_pending(frame, recapture_interval) || entities_on_screen_latest.is_none();
    tracker.observe(world, frame, recapture_interval, explorer_learned);
    if eos_capture_now {
        *entities_on_screen_latest =
            Some(crate::discovery::entities_on_screen::dump_entities_on_screen(world));
    }
}

#[cfg(feature = "screen")]
fn observe_screen_captures(
    app: &mut App,
    frame: u64,
    capture_rig_attached: bool,
    capture_rig: &mut crate::discovery::capture_rig::CaptureRig,
    capture_engine: &mut Option<crate::discovery::captures::CaptureEngine>,
) {
    let unowned: Vec<(bevy_ecs::prelude::Entity, bevy_image::Image)> = if capture_rig_attached {
        capture_rig.tick(app.world_mut())
    } else {
        Vec::new()
    };
    if let Some(engine) = capture_engine.as_mut() {
        for (entity, image) in unowned {
            engine.route_landed(entity, image);
        }
        engine.tick(app.world_mut(), frame);
    }
}

impl<'a> RunCtx<'a> {
    fn setup(
        app: &mut App,
        scenario: Scenario,
        run_phase: &'a std::cell::Cell<&'static str>,
    ) -> Result<RunCtx<'a>, ScenarioError> {
        if let Some(seed) = scenario.schedule_shuffle_seed {
            apply_schedule_shuffle_seed(app, seed)?;
        }
        if scenario.single_threaded {
            force_single_threaded(app)?;
        }

        let tps = scenario.tps as u64;
        // Checked conversion; validation already bounds timeout_s.
        let frozen_grace_frames = derive_frozen_grace_frames(&scenario)?;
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
            frame: 0,
            epoch: 0,
            tps,
            frozen_grace_frames,
            phantom_grace_intervals,
            runaway_extent_x: runaway_x,
            runaway_extent_y: runaway_y,
            runaway_extent_z: runaway_z,
            ..Default::default()
        });
        app.insert_resource(RunViolations::default());
        // Delivery-trace ledger: seeded like RunViolations, drained by
        // the driver loop.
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
        let capability_census = {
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
        if scenario.record_digest {
            // Opt-in per-frame state digest recording. Cheap when present
            // (a few queries + a reflection walk per frame), zero cost when
            // the resource is absent.
            app.insert_resource(crate::digest::StateDigestRecorder::default());
        }

        install_driver_systems(app);

        // Per-frame RECORDERS (state digest) are NOT
        // scheduled systems: they are invoked by the driver loop directly
        // after `app.update()` returns. No schedule placement — not even
        // `Last` — can guarantee ordering relative to the game's OWN
        // systems (a game may register mutating systems in `Last` too),
        // so the only guaranteed end-of-frame observation point is outside
        // all schedules. Recording here means the series capture the fully
        // settled post-update world every frame, including the final frame.
        let record_digest = scenario.record_digest;
        // Delivery trace: the settled trace series.
        let input_trace: Vec<crate::state::InputTraceEntry> = Vec::new();
        let press_meta: Vec<PressMeta> = Vec::new();

        // UI liveness watcher must observe this frame's changes BEFORE the
        // oracle consumes them. Registered separately so the whole system
        // (and its bevy_ui dependency) compiles away when the feature is off.
        #[cfg(feature = "takeover")]
        app.add_systems(
            Update,
            ui_liveness_system
                .before(frozen_world_oracle_system)
                // No UI-liveness bookkeeping during the unrecorded
                // pre-frame-0 settle updates.
                .run_if(not(resource_exists::<SettlePreludeActive>)),
        );

        let total_ticks = derive_total_ticks(&scenario)?;
        // Wall-clock run budget/`wall_time_s` origin. The settle prelude
        // re-bases it after the prelude: settle time must not inflate
        // `wall_time_s` or any wall-budget consumption, and a slow settle
        // must not pre-spend the run's wall-clock patience.
        let start = std::time::Instant::now();
        // Settle-prelude outcome, kept on the owned run context so the
        // report can read it after the prelude.
        let settle_outcome: Option<crate::state::SettleOutcome> = None;

        // State trace: recorder systems go into every OnEnter/OnExit/
        // OnTransition schedule BEFORE the first update (so the initial
        // OnEnter is captured); resource change ticks are sampled between
        // frames. Kept on the owned run context so a panicking run still
        // reports the partial trace.
        //
        // Settle runs install AFTER the prelude instead: the settle window
        // is unrecorded —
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

        #[cfg(feature = "screen")]
        let capture_engine = start_capture_engine(app, &scenario)?;

        // (Run-start resolution errors propagate above: an on_event
        // capture with an unresolvable short name rejects the run
        // BEFORE the first tick — load-time honesty.)
        // The authored-capture wire needs the global ScreenshotCaptured
        // observer regardless of the 2D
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

        // Resolve and hydrate every ensure entry against the run's own
        // registry before the tick loop — union-or-nothing. Any failure
        // rejects the run naming the entry, applying nothing. The run
        // boot's registry can diverge from lint's warm-up boot.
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
        // Seed application state: the flag flips after the i=0 iteration
        // applies the plan (between frame 0 and tick 1 — post-Startup,
        // pre-scored-frames).
        #[cfg(feature = "ensure")]
        let ensured_echo: Option<crate::state::EnsuredBlock> = None;
        #[cfg(feature = "ensure")]
        let ensure_apply_error: Option<ScenarioError> = None;
        // Kept on the run context so a panicking explorer run still
        // reports the coverage accrued before the crash.
        let coverage_summary: Option<crate::state::CoverageSummary> = None;
        // Explore auto-captures ISSUED this run are kept beside the loop so
        // the report can read the count even for shots that never landed —
        // no row exists for them.
        let issued_explore_captures = 0u32;
        Ok(RunCtx {
            scenario,
            run_phase,
            tps,
            capability_census,
            oracles,
            record_digest,
            input_trace,
            press_meta,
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
            coverage_summary,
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
            #[cfg(feature = "ensure")]
            ensure_plan,
            ..
        } = self;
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
        let ingested = 0usize;
        // Explorer v2 coverage bookkeeping (harness-only; never feeds
        // back into the bot's actions or the reaction detector).
        let explorer_seen: std::collections::BTreeMap<String, crate::input::surface::Evidence> =
            std::collections::BTreeMap::new();
        let visited_milestones: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
        let explorer_last_reaction_frame: Option<u64> = None;
        let explorer_last_probe_frame: Option<u64> = None;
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
            let queue = crate::input::deliver::ActionQueue::default();
            app.insert_resource(queue);
        }

        LoopState {
            explorer_bot,
            reaction_detector,
            scheduler,
            ingested,
            explorer_seen,
            visited_milestones,
            explorer_last_reaction_frame,
            explorer_last_probe_frame,
            explorer_learned,
            tiers,
            code_chords_pads,
            settle_abort: false,
            app_exited: false,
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
            run_phase,
            tps,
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
        // ---- Settle prelude (settle_assets only) ----
        // The unrecorded pre-frame-0 phase: first (Startup) zero-delta
        // update, ensure application, then zero-delta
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
            sinks::set_current_frame(0);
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
            let mut exited = false;
            if let Some(exit) = app.should_exit() {
                record_app_exit(app, exit, 0);
                exited = true;
            }
            // Seed application: same point as the plain loop's
            // `i == 0` branch (after the first update, before tick 1
            // / settle). Rejection aborts the whole episode before
            // any scored frame, exactly like the loop path.
            #[cfg(feature = "ensure")]
            if *ensure_pending && !exited {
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
            let deadline_s = scenario.settle_deadline();
            if exited {
                *settle_outcome = Some(crate::state::SettleOutcome {
                    ran: true,
                    outcome: crate::state::SettleResult::Exited,
                    updates: settle_updates,
                    deadline_s,
                    via_hook: false,
                });
                *settle_abort = true;
            } else if !*settle_abort {
                // The settle loop: hook check, deadline check, another
                // zero-delta update — in that order, every iteration.
                // The deadline is WALL-CLOCK and cooperative (checked
                // between updates; a hang inside one update is not
                // preemptible — documented).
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
                        // Ready: pre-settle exit. Hook state starts Pending
                        // and is insert-if-absent, so a game that re-marks
                        // readiness keeps a ready hook.
                        break (crate::state::SettleResult::Quiet, true, false);
                    }
                    if let Some(reason) = hook_failure {
                        if let Some(mut v) = app.world_mut().get_resource_mut::<RunViolations>() {
                            v.0.report(
                                Rule::SettleFailed,
                                "settle",
                                format!("the game marked the settle phase failed: {reason}"),
                                0,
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
                                0,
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
                    if let Some(exit) = app.should_exit() {
                        record_app_exit(app, exit, 0);
                        break (crate::state::SettleResult::Exited, false, true);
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
            // Disarm: restore the simulated-time strategy and stand the
            // scheduled systems back up.
            app.world_mut()
                .insert_resource(TimeUpdateStrategy::ManualDuration(
                    std::time::Duration::from_secs_f64(1.0 / tps as f64),
                ));
            app.world_mut().remove_resource::<SettlePreludeActive>();
            // Settle time must not inflate `wall_time_s` or any
            // wall-budget consumption: re-base the origin.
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
        #[cfg_attr(not(feature = "ensure"), allow(unused_variables))] i: u64,
        frame: u64,
        loop_state: &mut LoopState,
    ) -> StepOutcome<Vec<String>> {
        let Self {
            input_trace,
            press_meta,
            state_trace,
            #[cfg(feature = "ensure")]
            ensure_plan,
            #[cfg(feature = "ensure")]
            ensured_echo,
            #[cfg(feature = "ensure")]
            ensure_apply_error,
            crash_detected,
            ..
        } = self;
        let LoopState {
            app_exited,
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
        if let Some(exit) = app.should_exit() {
            record_app_exit(app, exit, frame);
            *app_exited = true;
        }
        // Non-gating wall time per update (replaces the old
        // simulated-delta frame-timing metric).
        if let Some(mut state) = app.world_mut().get_resource_mut::<RunState>() {
            state
                .frame_timing
                .observe(update_started.elapsed().as_secs_f64() * 1000.0);
        }
        #[cfg(not(feature = "ensure"))]
        let _ = i;
        // Seed application: AFTER the i=0 update returns (post-Startup)
        // and BEFORE tick 1 is driven or scored. This is the one-line
        // control-flow difference between frame 0 and tick 1. Skipped
        // when frame 0 observed an AppExit (the driver stops instead
        // of mutating the world after exit, matching the prelude). Patch
        // zero-select is the ONE
        // apply-time rejection: temporal
        // atomicity — the abort lands before any scored frame,
        // and the run rejects without an ensured block (below,
        // the Rejected stub).
        //
        // Settle runs applied the plan earlier, in
        // the unrecorded prelude (after its first update, before
        // settle) — so this branch does not fire there, and
        // recorded frame 0 is the first POST-settle tick.
        #[cfg(feature = "ensure")]
        if i == 0 && *ensure_pending && !*app_exited {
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
            resolve_input_deliveries(
                app.world_mut(),
                &mut ledger,
                &mut *input_trace,
                press_meta,
                frame,
            );
            app.world_mut()
                .get_resource_mut::<InputDeliveryLedger>()
                .expect("delivery ledger seeded before loop")
                .pending = ledger;
        }
        // Explicit releases for generic writers (e.g. ActionQueue)
        // close their press's active interval before consumption is
        // attributed on this frame.
        let releases = app
            .world_mut()
            .get_resource_mut::<InputDeliveryLedger>()
            .map(|mut ledger| std::mem::take(&mut ledger.releases))
            .unwrap_or_default();
        for release in releases {
            let release_frame = release.frame.unwrap_or(frame);
            if let Some(idx) = (0..input_trace.len()).rev().find(|&idx| {
                input_trace[idx].code == release.code
                    && input_trace[idx].frame <= release_frame
                    && press_meta[idx].release_frame.is_none()
                    && press_meta[idx].closed_frame.is_none()
            }) {
                press_meta[idx].closed_frame = Some(release_frame);
            }
        }
        // Game-side consumption witness: attribute each call to the
        // current active command for its code. Never inferred from
        // ButtonInput alone.
        let consumed = app
            .world_mut()
            .get_resource_mut::<crate::state::InputConsumptionWitness>()
            .map(|mut witness| witness.drain_consumed())
            .unwrap_or_default();
        for code in consumed {
            attribute_consumption(input_trace, press_meta, &code, frame);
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
            tps,
            oracles,
            record_digest,
            input_trace,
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
            coverage_summary,
            #[cfg(feature = "screen")]
            issued_explore_captures,
            ..
        } = self;
        let LoopState {
            explorer_bot,
            reaction_detector,
            scheduler,
            ingested,
            explorer_seen,
            visited_milestones,
            explorer_last_reaction_frame,
            explorer_last_probe_frame,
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
        let tps = *tps;
        let record_digest = *record_digest;
        #[cfg(feature = "takeover")]
        let ui_recapture_interval = *ui_recapture_interval;
        #[cfg(feature = "screen")]
        let capture_rig_attached = *capture_rig_attached;
        // Explorer v2: observe the settled frame, then feed the
        // scheduler — closed reaction records first (learning),
        // then planning and emission when the devices are free.
        if explorer_bot {
            let queue_idle = app
                .world()
                .get_resource::<crate::input::deliver::ActionQueue>()
                .is_some_and(|q| q.is_idle());
            let idle_gap_ok = reaction_detector
                .last_closed_frame()
                .is_none_or(|closed| frame >= closed + EMIT_IDLE_GAP);
            // No emit before the idle warm-up — startup layout and
            // idle animation would otherwise be charged to the first
            // action.
            let warmed = frame >= EMIT_WARMUP_FRAMES;
            // The scheduler plans whenever the queue is idle and the
            // detector is ready, on this frame's fresh surface.
            let want_plan = warmed && queue_idle && reaction_detector.is_idle() && idle_gap_ok;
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
            // Visited-milestones novelty: a fresh screen key is the
            // "see what the bot saw" moment for auto-captures.
            if visited_milestones.insert(surface.screen) {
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
            if records.iter().any(|r| r.reacted()) {
                *explorer_last_reaction_frame = Some(i);
            }
            // Emit only when the detector is idle AND a few idle
            // frames have passed since the last window closed, so
            // the baseline rhythm (BASELINE_LONG_RUN is 3 frames)
            // gets its quiet frames between actions.
            if want_plan {
                scheduler.plan(surface);
                if let Some(work) = scheduler.emit(surface) {
                    *explorer_last_probe_frame = Some(i);
                    let action_frame = frame + 1;
                    reaction_detector.begin_action(action_frame, work.action.clone(), None);
                    if let Some(mut queue) = app
                        .world_mut()
                        .get_resource_mut::<crate::input::deliver::ActionQueue>()
                    {
                        queue.push(work.action);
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
                visited_milestones.len(),
                explorer_seen,
                scheduler.tried_keys(),
                scheduler.reacted_keys(),
                scheduler.tried_kinds(),
            ));
        }
        report_log_level_tamper(app, frame);
        #[cfg(feature = "takeover")]
        observe_ui_surface(
            app.world_mut(),
            frame,
            ui_recapture_interval,
            &ran_states,
            ui_surface_tracker,
            (recapture_next, explorer_learned),
            entities_on_screen_latest,
        );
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
        #[cfg(feature = "screen")]
        observe_screen_captures(
            app,
            frame,
            capture_rig_attached,
            capture_rig,
            capture_engine,
        );
        // Final-state oracles + recorder oracles: observe the
        // settled frame after `app.update()`, from the driver
        // loop rather than as scheduled systems (no schedule
        // placement can order after the game's own `Last`
        // systems; only post-update observation sees the whole
        // frame, including the final one). See `crate::oracle`
        // and the invariant_eval module docs.
        crate::oracles::check_finite_transforms(app.world_mut());
        crate::oracles::report_runaway_bounds(app.world_mut());
        crate::invariant_eval::evaluate_invariants(app.world_mut());
        let ctx = crate::oracle::FrameCtx { frame, tps };
        for oracle in oracles.iter_mut() {
            oracle.record(app, &ctx);
        }
        #[cfg(feature = "input-readers")]
        observe_leafwing(app, lw_declared, lw_tap_stats, lw_declared_captured);
        #[cfg(feature = "input-readers")]
        observe_bei(app, bei_declared, bei_run_stats, bei_declared_captured);
        if scenario.end_when_all_witnessed
            && all_required_invariants_witnessed_in_time(app.world(), scenario)
            && scheduled_inputs_delivered(scenario, frame, input_trace)
        {
            let complete_at = *witness_complete_at.get_or_insert(frame);
            if early_completion_window_elapsed(scenario, frame, complete_at) {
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
            coverage_summary, ..
        } = self;
        let LoopState {
            explorer_bot,
            scheduler,
            explorer_seen,
            visited_milestones,
            ..
        } = loop_state;
        if explorer_bot {
            *coverage_summary = Some(explorer_coverage(
                visited_milestones.len(),
                &explorer_seen,
                scheduler.tried_keys(),
                scheduler.reacted_keys(),
                scheduler.tried_kinds(),
            ));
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
            let frame = i;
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
            if loop_state.app_exited {
                break;
            }
        }
        self.finish_loop(loop_state);
    }

    fn finalize(self, app: &mut App) -> Result<PlaytestReport, ScenarioError> {
        let Self {
            scenario,
            tps,
            capability_census,
            mut oracles,
            mut input_trace,
            mut press_meta,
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
            coverage_summary,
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
        // The apply-time ensure abort: the run rejects without an ensured
        // block — the echo was never populated. This is the
        // union-or-nothing half that lint can only advise on.
        #[cfg(feature = "ensure")]
        if let Some(err) = ensure_apply_error.take() {
            return Err(err);
        }

        // Delivery trace tail flush: presses injected on
        // the run's last frames never saw their check frame. Also swaps
        // the ledger out of the world so nothing below borrows against it.
        let input_trace_pending = app
            .world_mut()
            .remove_resource::<InputDeliveryLedger>()
            .map(|l| l.pending)
            .unwrap_or_default();
        finalize_input_deliveries(input_trace_pending, &mut input_trace, &mut press_meta);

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
        // boundary — pre-crash landings persist): GPU wait-poll
        // once (the rig already polled — idempotent), sweep the direct
        // channel for OUR entities (the rig's sweep left them —
        // pairing is by entity, both sweeps coexist), persist PNGs
        // atomically, write the manifest, and emit capture findings
        // into the run's violation list. Runs even when the rig was
        // NOT attached (renderless apps: the engine never ticked, so
        // every authored capture lands in the unfulfilled audit — the
        // engine-absence boundary).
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
                // list.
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
        let run_end = crate::oracle::RunEnd {
            invariants: &scenario.invariants,
            last_frame: state.frame,
            tps,
        };
        for oracle in &mut oracles {
            oracle.close(app, &run_end);
        }
        let run_violations = app
            .world_mut()
            .remove_resource::<RunViolations>()
            .unwrap_or_default();
        // Mutated only by the scenario-captures merge below.
        #[cfg_attr(not(feature = "screen"), allow(unused_mut))]
        let mut violations = run_violations.0;
        let diagnostics = run_violations.1;
        let mut diagnostics_snap = diagnostics.snapshot();
        diagnostics_snap.sort_by(|a, b| {
            (a.first_frame, &a.rule, &a.target).cmp(&(b.first_frame, &b.rule, &b.target))
        });
        // Walkthrough capture findings (scenario-captures): the
        // engine's own violation list (capture_unfulfilled and
        // capture_clear_trap — both gating via the rules
        // registry) joins the run's violation list. Both lists use
        // the same (rule, target) keying, so merge is collision-safe;
        // findings ride the SAME status computation below (gating
        // count, finding summary) — no separate wiring.
        #[cfg(feature = "screen")]
        if let Some(mut capture_violations) = capture_engine_handle {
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

        // The status is decided once, from the final findings, when the
        // report is built (crate::verdict). Until then, findings only add up.
        let escalation = crate::verdict::Escalation::of(&scenario);

        let mut metrics = state.metrics;
        metrics.frame_count = state.frame;
        metrics.crash_detected = crash_detected;
        metrics.worst_frame_ms = state.frame_timing.worst_ms;

        let entities_observable = state.saw_transform_entity || state.saw_ui_entity;

        // Run-end audits, oracle by oracle: judgments that need the whole
        // run (vacuity, deadlines known only at the end). Like the guards
        // above they may demote a Pass. An audit finding is dropped when a
        // guard above already named the same (rule, target).
        vacuity_findings(
            &mut snap,
            entities_observable,
            crash_detected,
            escalation,
            state.frame,
        );
        {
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

        annotate_deduped_oracle_errors(&mut snap, |target| {
            books
                .watched_inv
                .oracle_error_seen
                .iter()
                .chain(books.watched.oracle_error_seen.iter())
                .any(|k| k.starts_with(target) && k.as_bytes().get(target.len()) == Some(&1))
        });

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
        // Log-capture and log-bridge honesty: report unavailable evidence as
        // non-gating findings unless the environment acknowledgment silences
        // the human-facing entry. The report fields always record the truth.
        let log_capture_available = sinks::subscriber_won();
        let log_bridge_available = sinks::bridge_won();
        let acknowledged = std::env::var_os(sinks::ENV_ALLOW_MISSING_LOG_CAPTURE).is_some();
        snap.extend(log_availability_findings(
            log_capture_available,
            log_bridge_available,
            acknowledged,
        ));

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
        // six-clause conjunction, plus chord-class and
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
        let last_input = last_input_description(&action_log, &input_trace);
        let evidence_lost = capture_lost > 0 || !log_capture_available || !log_bridge_available;
        let inconclusive = derive_inconclusive_reason(settle_outcome.as_ref(), evidence_lost);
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
        // Order every finding only after all run-end audits and guards have
        // contributed, so the classifier sees true failure-established order.
        snap.sort_by(crate::state::compare_findings);
        let verdict = crate::verdict::classify(&outcome_inputs, &snap, escalation);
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
            // landings ride the crash report.
            captures: capture_rows,
            // Explore auto-captures ISSUED: the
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
            coverage: coverage_summary,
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
            // The seeded-run echo lands ONLY when the scenario carried
            // an ensure section AND every entry applied (an aborted
            // apply produces no report with this key).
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
        {
            report.compute_finding_summary_with_prelude_gate(
                scenario.strict_warnings,
                scenario.liveness.progress.require_surface,
                scenario.prelude_errors_gate,
            );
        }
        Ok(report)
    }
}

fn annotate_deduped_oracle_errors(
    snap: &mut [crate::state::ViolationEntry],
    was_deduped: impl Fn(&str) -> bool,
) {
    for v in snap.iter_mut() {
        if v.rule == crate::rules::Rule::OracleError.name()
            && v.count == 1
            && was_deduped(&v.target)
        {
            v.detail.push_str(&format!(
                " (recurred across frames {}–{}; counted once)",
                v.first_frame, v.last_frame
            ));
            v.last_detail.push_str(" (counted once)");
        }
    }
}

fn last_input_description(
    action_log: &[crate::state::ActionEntry],
    input_trace: &[crate::state::InputTraceEntry],
) -> Option<String> {
    action_log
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
        })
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
    violations.sort_by(crate::state::compare_findings);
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

/// The Leafwing declared-tier LATCH rule (`input-readers`): the
/// driver captures once and stops re-reading, so it may latch only
/// on a read worth keeping — one with a NON-PAD row. A pad-only
/// InputMap at boot must NOT latch (a keyboard map spawned later
/// would never be read). While unlatched, the loop still STORES
/// each read: the pad rows are real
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

    /// Once rows have been seen, a smaller pad-only read never overwrites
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

    /// The store decision is decoupled from the latch decision. A latching (non-pad-bearing) read ALWAYS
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

#[cfg(test)]
mod extracted_helpers_tests {
    use super::*;

    fn scenario(json: &str) -> Scenario {
        serde_json::from_str(json).unwrap()
    }

    fn basic_scenario() -> Scenario {
        scenario(r#"{"bot":{"type":"scripted","passive":true},"duration_s":1.0,"tps":60}"#)
    }

    #[test]
    fn derived_ticks_and_grace_use_checked_ceil_conversion() {
        let mut s = basic_scenario();
        s.duration_s = 1.01;
        s.tps = 60;
        s.liveness.timeout_s = 0.0;
        assert_eq!(derive_total_ticks(&s).unwrap(), 61);
        assert_eq!(derive_frozen_grace_frames(&s).unwrap(), 1);

        s.liveness.timeout_s = 0.51;
        assert_eq!(derive_frozen_grace_frames(&s).unwrap(), 31);

        s.liveness.timeout_s = f32::NAN;
        assert!(derive_frozen_grace_frames(&s).is_err());
        s.duration_s = f32::INFINITY;
        assert!(derive_total_ticks(&s).is_err());
    }

    #[test]
    fn early_completion_waits_for_the_observation_window() {
        let mut s = basic_scenario();
        s.tps = 10;
        s.observation_window_s = Some(0.5);
        assert!(!early_completion_window_elapsed(&s, 4, 0));
        assert!(early_completion_window_elapsed(&s, 5, 0));
        assert!(early_completion_window_elapsed(&s, 10, 5));

        s.observation_window_s = None;
        assert!(early_completion_window_elapsed(&s, 5, 5));
    }

    #[test]
    fn log_availability_findings_report_loss_once_unless_acknowledged() {
        assert!(log_availability_findings(true, true, false).is_empty());
        assert!(log_availability_findings(false, false, true).is_empty());

        let capture_lost = log_availability_findings(false, false, false);
        assert_eq!(capture_lost.len(), 1);
        assert_eq!(capture_lost[0].rule, Rule::LogCaptureLost);

        let bridge_lost = log_availability_findings(true, false, false);
        assert_eq!(bridge_lost.len(), 1);
        assert_eq!(bridge_lost[0].rule, Rule::LogBridgeLost);
    }

    #[test]
    fn inconclusive_reason_prefers_missing_readiness_then_evidence_loss() {
        assert_eq!(derive_inconclusive_reason(None, false), None);
        assert_eq!(
            derive_inconclusive_reason(None, true).as_deref(),
            Some("evidence lost")
        );
        let timeout = crate::state::SettleOutcome {
            outcome: crate::state::SettleResult::Timeout,
            ..Default::default()
        };
        assert_eq!(
            derive_inconclusive_reason(Some(&timeout), true).as_deref(),
            Some("missing readiness")
        );
        let quiet = crate::state::SettleOutcome::default();
        assert_eq!(
            derive_inconclusive_reason(Some(&quiet), true).as_deref(),
            Some("evidence lost")
        );
    }

    #[test]
    fn deduped_oracle_error_annotates_span_only_for_tracked_targets() {
        let entry = |target: &str, count: u64| crate::state::ViolationEntry {
            rule: Rule::OracleError.into(),
            target: target.to_string(),
            first_frame: 0,
            last_frame: 299,
            count,
            detail: "boom".to_string(),
            last_detail: "boom".to_string(),
            meta: None,
            phase: None,
            suppressed_by: None,
        };
        let mut snap = vec![
            entry("resource:foo", 1),
            entry("resource:bar", 1),
            entry("resource:baz", 1),
        ];
        annotate_deduped_oracle_errors(&mut snap, |t| t == "resource:foo" || t == "resource:baz");
        assert!(snap[0]
            .detail
            .contains("recurred across frames 0–299; counted once"));
        assert_eq!(snap[1].detail, "boom");
        assert!(snap[2].detail.contains("recurred"));
    }

    #[test]
    fn last_input_prefers_action_log_then_falls_back_to_trace() {
        let action = crate::state::ActionEntry {
            frame: 7,
            source: "explorer".to_string(),
            action: "KeyW".to_string(),
            details: Some("press".to_string()),
        };
        let trace = crate::state::InputTraceEntry {
            frame: 3,
            kind: "key".to_string(),
            code: "KeyQ".to_string(),
            status: crate::state::InputDeliveryStatus::Undelivered,
            translated_frame: None,
            consumed_frame: None,
            detail: None,
        };
        assert_eq!(
            last_input_description(std::slice::from_ref(&action), std::slice::from_ref(&trace))
                .as_deref(),
            Some("explorer KeyW @ frame 7 (press)")
        );
        assert_eq!(
            last_input_description(&[], std::slice::from_ref(&trace)).as_deref(),
            Some("key KeyQ @ frame 3 (undelivered)")
        );
        assert_eq!(last_input_description(&[], &[]), None);
    }
}
