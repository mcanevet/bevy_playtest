//! Scenario schema: DTOs, defaults, and load-time validation.
//!
//! Deferred subsystems (golden trajectories, determinism checks,
//! planner goals, ambiguity gates, expert-rule invariants,
//! synthetic-pointer) are absent from the schema entirely
//! rather than accepted-and-ignored. Scenarios carrying those
//! fields are rejected by `deny_unknown_fields` with a clear message.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::enums::{BotType, CheckOp, InvariantRule};

fn default_tps() -> u32 {
    60
}
fn default_true() -> bool {
    true
}

fn is_true_bool(value: &bool) -> bool {
    *value
}
fn default_duration() -> f32 {
    15.0
}
fn default_seed() -> u64 {
    42
}
fn default_hold_frames() -> u64 {
    1
}
fn default_liveness_timeout() -> f32 {
    2.0
}

/// Typed, arm-level bot overrides — the `bot_overrides` clause
/// (roadmap item #13). Applied AFTER scenario deserialization, so
/// it adjusts an otherwise-complete `BotConfig` without the
/// scenario's cooperation: external callers (the battery parent,
/// a sweep, `BEVY_PLAYTEST_PARAMS`) flip the bot passive or change
/// its seed for one member of a fleet. Every field is optional; `None` means "leave the
/// scenario's value" — an absent arm is never a change, and an
/// empty override is a no-op that still rejects unknown fields.
///
/// Precedence (highest first): [`crate::plugin::ENV_SEED`] (the
/// takeover-level repro knob, applied after loading), an
/// EXTERNAL `bot_overrides` ([`crate::params::ENV_PARAMS`] /
/// [`crate::battery::BatteryConfig`]), then the scenario's own
/// `bot.bot` fields. All three stamp the report when they act.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct BotOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Flip the bot passive: an input-free, purely observational
    /// run regardless of what the scenario scripted. The passive
    /// class of bugs (stalls invisible under active input) needs
    /// exactly this lever from outside the scenario file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passive: Option<bool>,
    /// Explorer action-selection policy override: `scheduler` (default)
    /// or `learned`. Applied by the external layer like the other arms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<BotPolicy>,
    /// Removed legacy switch from the deleted exploration bot. Parsed
    /// only so an external parameter layer carrying it can be rejected
    /// with the same migration message as `bot.explore` (pointing at
    /// `"type": "explorer"`) instead of a bare serde unknown-field
    /// error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explore: Option<bool>,
}

impl BotOverrides {
    /// Apply onto a `BotConfig`, arm by arm. `None` arms leave the
    /// config untouched. Serialization-safe (all default), so an
    /// applied override round-trips in the report verbatim.
    pub fn apply(&self, bot: &mut BotConfig) {
        if let Some(seed) = self.seed {
            bot.seed = seed;
        }
        if let Some(passive) = self.passive {
            bot.passive = passive;
        }
        if let Some(policy) = self.policy {
            bot.policy = policy;
        }
    }

    /// Validate a legacy `bot_overrides.explore` payload loudly, with
    /// the same migration message as a scenario-level `bot.explore`.
    pub fn validate(&self) -> Result<(), crate::scenario::ScenarioError> {
        if let Some(explore) = self.explore {
            let msg = if explore {
                "bot_overrides.explore was removed — use \"type\": \"explorer\" \
                 for the exploring bot"
            } else {
                "bot_overrides.explore was removed — the chaos bot is always \
                 uniformly random; remove the field (use \"type\": \"explorer\" \
                 for the exploring bot)"
            };
            return Err(crate::scenario::ScenarioError::Rejected(msg.to_string()));
        }
        Ok(())
    }
}

/// A playtest scenario.
#[derive(Serialize, Clone, Debug)]
pub struct Scenario {
    /// Stable scenario name. Optional for plain playtests; required when
    /// a report needs to be attributable to a named case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The scenario's single bot. SINGULAR, DEPRECATED in the schema
    /// prose (retained for byte-compatibility with every existing
    /// scenario): prefer `bots`. Mutually exclusive with a non-empty
    /// `bots` (validated at load — declaring both rejects). Absent
    /// plus empty/absent `bots` rejects ("declare a bot or a bots");
    /// absent with a non-empty `bots` is the multi-bot run.
    ///
    /// `Option` (not a defaulted `BotConfig`) is the only honest
    /// presence carrier: `BotConfig`'s own serde defaults would
    /// make an authored bot indistinguishable from a minted
    /// default, breaking the mutual-exclusion contract in the
    /// silent-rule direction the house forbids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotConfig>,
    /// The scenario's bots — the co-op form: each entry is one
    /// scripted player, with its OWN keyboard timeline
    /// (independent frame indices, no cross-bot arbitration).
    /// v1 restricts entries to `scripted` bots with
    /// keyboard-only input (no `mouse_clicks`/`mouse_motion`),
    /// validated at load naming the entry index. Non-empty AND a
    /// singular `bot` rejects; the singular form stays valid
    /// alone (byte-identical behavior, pinned by twins).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bots: Vec<BotConfig>,
    /// Simulation ticks per second. Each `app.update()` advances simulated
    /// time by exactly 1/tps when `simulated_time` is true.
    #[serde(default = "default_tps")]
    pub tps: u32,
    /// Drive `Time` with a fixed delta of 1/tps (deterministic, the
    /// default) instead of the wall clock. Turn off only for soak tests
    /// that want real-time behaviour.
    #[serde(default = "default_true")]
    pub simulated_time: bool,
    /// Run every schedule on Bevy's SingleThreadedExecutor (deterministic
    /// system order for a given schedule graph). Default true: playtests
    /// value reproducibility over throughput.
    #[serde(default = "default_true")]
    pub single_threaded: bool,
    /// Escalate warning-class violations (log_warn) to gating
    /// severity. Default false: headless runs routinely trip
    /// render/audio warnings that are benign without a GPU.
    #[serde(default)]
    pub strict_warnings: bool,
    /// Whether ERROR logs captured during the settle `prelude` phase gate
    /// the run. Default true; when false they are still reported with
    /// `phase: "prelude"` but are informational.
    #[serde(default = "default_true", skip_serializing_if = "is_true_bool")]
    pub prelude_errors_gate: bool,
    /// Mark this scenario as a required journey. Required journeys run
    /// with the issue gate disabled: open/muted issues can never turn a
    /// failing journey into a pass. Default false (ordinary scenarios
    /// retain the issue-gate behavior).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// End a passing run as soon as every declared resource_check /
    /// component_check invariant has been witnessed, every scheduled
    /// scripted input has been delivered, and `observation_window_s` has
    /// elapsed after both. Validation rejects any other invariant rule
    /// kind alongside this knob. Expected-failure runs never satisfy the
    /// witness condition and always run to the last deadline. Default
    /// false (full `duration_s`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub end_when_all_witnessed: bool,
    /// Observation window (seconds) that must elapse after all witnesses
    /// and scripted inputs are complete before `end_when_all_witnessed`
    /// may end the run. Default 0.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_window_s: Option<f32>,
    #[serde(default = "default_duration")]
    pub duration_s: f32,
    #[serde(default)]
    pub invariants: Vec<Invariant>,
    /// Scenario-authored screenshot captures (the walkthrough duty):
    /// zero by default; every entry declares one capture via exactly
    /// one trigger form (`frame`, `on_event`, `on_transition`), a
    /// scenario-unique tag (also the PNG filename stem), an optional
    /// `settle_frames` delay, an optional `caption`, and an optional
    /// `expect_clear` tripwire opt-out. Validated by
    /// [`validate_scenario`]: missing/duplicate/colliding tags and
    /// past-run-end trigger frames reject at load. Capture DIGESTS
    /// never join the pass/fail verdict (verdict-isolation
    /// doctrine). Additive: absence means today's behavior,
    /// byte-compatible reports.
    #[serde(default)]
    pub captures: Vec<CaptureSpec>,
    /// The walkthrough outdir ROOT (OQ5 ruling: a scenario field,
    /// never an env var — the battery strips every
    /// `BEVY_PLAYTEST_*` variable from the child, so an env
    /// surface would die in battery runs). Absolute or relative
    /// path, applied verbatim as the parent of
    /// `<scenario>/<n>/` run directories; absent means the
    /// harness-managed default root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captures_root: Option<String>,
    /// Capture resolution `[width, height]` (D3c): the offscreen
    /// capture target's size — the capture camera retargets the
    /// game camera to an image of these dimensions. Default
    /// 1280x720 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captures_resolution: Option<(u32, u32)>,
    /// Typed-oracle selection. None = run ALL registered typed oracles;
    /// Some(names) restricts to the listed ones. Unknown names reject at
    /// load time.
    #[serde(default)]
    pub oracles: Option<Vec<String>>,
    /// Liveness configuration (default 2s timeout, real-time mode).
    #[serde(default)]
    pub liveness: LivenessConfig,
    /// Withdrawn: two-pass replay certification was removed because it
    /// could report verified runs without comparing anything. Setting
    /// this to true is rejected by validation; see
    /// `docs/how-to/how-to-prove-a-scenario-is-deterministic.md`.
    #[serde(default)]
    pub verify_replay: bool,
    /// World-state seeding (the ensure surface, design memo sec. 13):
    /// spawn entities, insert resources, and patch components on
    /// existing entities — all applied at the SAME instant (the T1
    /// ruling: between the first `app.update()` and tick 1, reported
    /// as `seed_frame: 1`). Union-or-nothing: ANY entry failure
    /// (lint, run-start, or apply-time zero-select) rejects the whole
    /// scenario, applying nothing. Patch selects by EXACT `Name` and
    /// patches every collision. Absence = no seeding, byte-identical
    /// reports (additive-field doctrine).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ensure: Option<EnsureSpec>,
    /// Explorer-driven auto-captures: when N is set and the run's
    /// bot set includes the explorer, each NEW place the explorer
    /// first reaches enqueues an automatic screenshot capture
    /// (auto tag `explore_<k>`, auto caption naming the place
    /// ordinal and frame), up to N total. Pure presentation
    /// evidence: auto-capture DIGESTS never gate (verdict-isolation
    /// doctrine), and a late new-place whose capture cannot land
    /// before run end is informational, never a `capture_unfulfilled`
    /// failure (the bot DID reach the place; the shutter ran out of
    /// runway). Absent = off, byte-identical behavior (additive-
    /// field doctrine). Non-explorer scenarios that set it reject
    /// at lint. The built-in battery scenario carries a two-phase
    /// token so the battery parent can enable it without any
    /// scenario file (see `params`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explore_captures: Option<usize>,
    /// Broadened state digest recording: when true, record a u64
    /// per-frame digest covering entity/archetype counts, Transform/
    /// UiTransform translations, and reflected game resources, and
    /// attach the series to the report as `state_digest`. Default
    /// false (zero-cost opt-in). This is an observation only; it does
    /// not certify determinism.
    #[serde(default)]
    pub record_digest: bool,
    /// Opt-in DynamicWorld snapshot replay (explorer archive replay path).
    /// When true, reflect-complete archived places are snapshotted during
    /// live exploration and restored (verified against state/content digests)
    /// in replay episodes; any unreflected state, capture refusal, or
    /// verification mismatch falls back to the existing input replay. Default
    /// false: default behavior and reports are byte-identical. Non-explorer or
    /// non-applicable runs are a no-op.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snapshot_replay: bool,
    /// Low-level deterministic schedule-order knob: when set, every
    /// Bevy schedule is built with
    /// `ScheduleBuildSettings::shuffle_seed = Some(seed)`, shuffling
    /// systems whose relative order is unconstrained by `before`/
    /// `after`/`.chain()` while preserving declared ordering edges.
    /// Requires `single_threaded: true` (the executor must respect
    /// the shuffled topological order) and is applied before the
    /// first frame. Absent = no shuffle (byte-identical default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_shuffle_seed: Option<u64>,
    /// Opt-in replay-settle prelude (issue #299): when true, the driver
    /// runs an UNRECORDED pre-frame-0 phase before the recorded tick
    /// loop — the first (Startup) `app.update()` with zero simulated
    /// delta, the T1 `ensure` application, the replay snapshot restore,
    /// then further zero-delta updates until the game marks
    /// `PlaytestSettleReady` (a gating deadline hard-fails a game that
    /// never marks). Recorded frame 0 is then the first post-settle
    /// tick with full oracle/capture observation. Requires
    /// `simulated_time` (the zero-delta prelude is meaningless against
    /// a wall-clock soak); incompatible with `schedule_shuffle_seed`
    /// (its digest comparison spans the settle window); combinable
    /// with `ensure`, `captures`,
    /// `record_digest`, snapshots and normal bots. Absent = off
    /// (byte-identical default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settle_assets: bool,
    /// Settle deadline in WALL-CLOCK seconds (cooperative: checked
    /// between settle updates — an infinite hang inside one
    /// `app.update()` is not preemptible). Default 30 when
    /// `settle_assets` is true; hard-rejected when `settle_assets` is
    /// false, non-finite, <= 0, or above 300 (the deadline is a
    /// runaway guard, never a soak budget).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_deadline_s: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLivenessConfig {
    #[serde(default)]
    mode: LivenessMode,
    #[serde(default)]
    timeout_s: Option<f32>,
    #[serde(default)]
    progress: ProgressConfig,
}

/// Raw wire shape for [`Scenario`], used to normalize an OMITTED liveness
/// timeout to the effective default (`min(default_timeout, duration_s)`).
/// Explicit `timeout_s` values are carried verbatim so validation can reject
/// values greater than `duration_s`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioRaw {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    bot: Option<BotConfig>,
    #[serde(default)]
    bots: Vec<BotConfig>,
    #[serde(default = "default_tps")]
    tps: u32,
    #[serde(default = "default_true")]
    simulated_time: bool,
    #[serde(default = "default_true")]
    single_threaded: bool,
    #[serde(default)]
    strict_warnings: bool,
    #[serde(default = "default_true")]
    prelude_errors_gate: bool,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    end_when_all_witnessed: bool,
    #[serde(default)]
    observation_window_s: Option<f32>,
    #[serde(default = "default_duration")]
    duration_s: f32,
    #[serde(default)]
    invariants: Vec<Invariant>,
    #[serde(default)]
    captures: Vec<CaptureSpec>,
    #[serde(default)]
    captures_root: Option<String>,
    #[serde(default)]
    captures_resolution: Option<(u32, u32)>,
    #[serde(default)]
    oracles: Option<Vec<String>>,
    #[serde(default)]
    liveness: Option<RawLivenessConfig>,
    #[serde(default)]
    verify_replay: bool,
    #[serde(default)]
    ensure: Option<EnsureSpec>,
    #[serde(default)]
    explore_captures: Option<usize>,
    #[serde(default)]
    record_digest: bool,
    #[serde(default)]
    snapshot_replay: bool,
    #[serde(default)]
    schedule_shuffle_seed: Option<u64>,
    #[serde(default)]
    settle_assets: bool,
    #[serde(default)]
    settle_deadline_s: Option<f64>,
}

impl<'de> Deserialize<'de> for Scenario {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = ScenarioRaw::deserialize(deserializer)?;
        let liveness = match raw.liveness {
            Some(raw_liveness) => {
                let mut liveness = LivenessConfig {
                    mode: raw_liveness.mode,
                    timeout_s: raw_liveness
                        .timeout_s
                        .unwrap_or_else(default_liveness_timeout),
                    progress: raw_liveness.progress,
                };
                if raw_liveness.timeout_s.is_none() {
                    normalize_default_timeout(&mut liveness, raw.duration_s);
                }
                liveness
            }
            None => {
                let mut liveness = LivenessConfig::default();
                normalize_default_timeout(&mut liveness, raw.duration_s);
                liveness
            }
        };
        Ok(Self {
            name: raw.name,
            bot: raw.bot,
            bots: raw.bots,
            tps: raw.tps,
            simulated_time: raw.simulated_time,
            single_threaded: raw.single_threaded,
            strict_warnings: raw.strict_warnings,
            prelude_errors_gate: raw.prelude_errors_gate,
            required: raw.required,
            end_when_all_witnessed: raw.end_when_all_witnessed,
            observation_window_s: raw.observation_window_s,
            duration_s: raw.duration_s,
            invariants: raw.invariants,
            captures: raw.captures,
            captures_root: raw.captures_root,
            captures_resolution: raw.captures_resolution,
            oracles: raw.oracles,
            liveness,
            verify_replay: raw.verify_replay,
            ensure: raw.ensure,
            explore_captures: raw.explore_captures,
            record_digest: raw.record_digest,
            snapshot_replay: raw.snapshot_replay,
            schedule_shuffle_seed: raw.schedule_shuffle_seed,
            settle_assets: raw.settle_assets,
            settle_deadline_s: raw.settle_deadline_s,
        })
    }
}

fn normalize_default_timeout(liveness: &mut LivenessConfig, duration_s: f32) {
    if duration_s.is_finite() && duration_s > 0.0 {
        liveness.timeout_s = liveness.timeout_s.min(duration_s);
    }
}

impl Scenario {
    /// The EFFECTIVE settle deadline in wall-clock seconds: the
    /// authored `settle_deadline_s`, or the 30 s default when
    /// `settle_assets` is enabled and the field is absent. Callers
    /// only consult this when `settle_assets` is true (validation
    /// rejects a deadline on a non-settle scenario).
    pub fn settle_deadline(&self) -> f64 {
        self.settle_deadline_s
            .unwrap_or(crate::settle::DEFAULT_SETTLE_DEADLINE_S)
    }
}

/// One authored screenshot capture (the walkthrough grammar).
///
/// Exactly ONE trigger form per entry: `frame` (absolute tick,
/// the frame-scripted storyboard form), `on_transition` (fires
/// when a reflected resource transitions `from` -> `to`), or
/// `on_event` (fires when the named message type — final path
/// segment, resolved against registered `Messages<T>` channels
/// at run start — is written; poll-detected, no Reflect needed
/// on the event type).
/// `settle_frames` delays the actual capture N frames after the
/// trigger — VFX-peak timing (particles at full throw) and
/// render-latency (a state change takes frames to appear on
/// screen) are BOTH honored by the same modifier.
///
/// `tag` is the PNG filename stem: it must be scenario-unique and
/// path-safe (validated). `expect_clear: true` opts this capture
/// out of the black-capture tripwire (legitimate fade-to-black
/// moments). `caption` rides the manifest verbatim (app-side
/// prose, harness-owned ordering).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CaptureSpec {
    /// Absolute frame index (0-based, driver ticks) at which the
    /// capture triggers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    /// Fire whenever the named message type is written. The
    /// value is the message type's SHORT NAME (final path
    /// segment, e.g. `ObjectiveWon` for
    /// `my_game::events::ObjectiveWon`); it is resolved at run
    /// start against registered `Messages<T>` channels — a typo
    /// or a masked-names build rejects loudly before the first
    /// tick, and detection is a per-frame change-tick poll on
    /// the wrapper resource (NO Reflect on the event type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_event: Option<String>,
    /// Fire when the reflected resource's state field transitions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_transition: Option<CaptureTransition>,
    /// Frames to wait AFTER the trigger before capturing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_frames: Option<u64>,
    /// Scenario-unique, path-safe tag (the PNG filename stem).
    pub tag: String,
    /// Optional manifest caption (prose, app-authored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Opt OUT of the black-capture tripwire for this capture
    /// (a legitimate fade-to-black moment; probe-source
    /// tripwire is otherwise GATING).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_clear: Option<bool>,
}

/// The `on_transition` trigger payload: fires when the
/// resource named `resource` (short-name resolution) shows a
/// state/field transition `from` -> `to` (reflect-compared
/// values; both sides optional — an absent side matches any
/// change).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CaptureTransition {
    pub resource: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The world-state seeding section (design memo sec. 13.1 grammar).
/// `entries` is length >= 1 (a present-but-empty ensure is a typo
/// signal: the marker-union empty-list posture — rejected at
/// lint/validate, never silently accepted) and applies in AUTHORED
/// order at T1. Overlapping entries (spawn-then-patch the same
/// entity, two resource writes) are legal and apply in order.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct EnsureSpec {
    pub entries: Vec<EnsureEntry>,
}

/// One ensure entry: a scenario-unique stable key (`name`, Q4
/// day-one requirement — duplicates reject naming BOTH entries)
/// plus exactly one operation.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct EnsureEntry {
    /// Scenario-unique stable key (duplicated names reject).
    pub name: String,
    /// Exactly one op form (serde-tagged `op`).
    pub op: EnsureOp,
}

/// The three op kinds (sec. 13.1), EXTERNALLY TAGGED (serde's
/// default enum representation): the wire form is `"op":
/// {"spawn": {"components": …}}` — one op per entry, the tag
/// is the op kind. Component values are ONE FLAT map
/// name -> JSON value: hydrating multiple components per
/// entry is the common case (pose = Transform + ...).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum EnsureOp {
    /// Spawn a fresh entity carrying the named components.
    Spawn {
        components: std::collections::BTreeMap<String, serde_json::Value>,
    },
    /// Insert/overwrite a reflected resource.
    Resource {
        resource: String,
        value: serde_json::Value,
    },
    /// Patch components on EXISTING entities selected by EXACT
    /// `Name` string. Selecting zero entities rejects (gate 3,
    /// union-or-nothing); Name collisions are ALLOWED and every
    /// match is patched — the report discloses the count.
    Patch {
        select: String,
        components: std::collections::BTreeMap<String, serde_json::Value>,
    },
}

/// Explorer action-selection policy. `Scheduler` is the default and
/// preserves the existing scheduler byte-for-byte; `Learned` opts into
/// the tabular novelty policy. Validated as an explorer-only knob.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BotPolicy {
    /// The fixed evidence-ranked scheduler (default).
    #[default]
    Scheduler,
    /// The deterministic count-based learned novelty policy.
    Learned,
}

impl BotPolicy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Scheduler => "scheduler",
            Self::Learned => "learned",
        }
    }

    fn is_scheduler(&self) -> bool {
        *self == Self::Scheduler
    }
}

impl std::fmt::Display for BotPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for BotPolicy {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "scheduler" => Ok(Self::Scheduler),
            "learned" => Ok(Self::Learned),
            other => Err(format!(
                "unknown bot policy '{other}' (expected 'scheduler' or 'learned')"
            )),
        }
    }
}

/// Bot configuration.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BotConfig {
    #[serde(rename = "type")]
    pub bot_type: BotType,
    #[serde(default = "default_seed")]
    pub seed: u64,
    /// scripted: frame-indexed raw key presses.
    #[serde(default)]
    pub key_presses: Vec<KeyPressInput>,
    /// Frame-indexed scripted mouse clicks (any bot).
    #[serde(default)]
    pub mouse_clicks: Vec<MouseClickInput>,
    /// Frame-indexed scripted mouse motion (any bot), orthogonal to
    /// clicks and keys: apply `(dx, dy)` per frame for
    /// `repeat_frames` frames.
    #[serde(default)]
    pub mouse_motion: Vec<MotionInput>,
    /// Frame-indexed scripted scroll-wheel input (any bot),
    /// orthogonal to clicks/motion: emit wheel deltas `(dx, dy)` in
    /// `MouseScrollUnit` units at `frame`. Wrote BOTH the raw
    /// `bevy_input::mouse::MouseWheel` form (feeds
    /// `AccumulatedMouseScroll`, the canonical zoom-reader API) and the
    /// wrapped `bevy_window::WindowEvent::MouseWheel` (the only form
    /// bevy_picking's mouse backend reads). Scroll never moves the
    /// cursor: motion stays a separate channel, winit parity.
    #[serde(default)]
    pub mouse_scrolls: Vec<ScrollInput>,
    /// Frame-indexed scripted gamepad connects (the backend-role
    /// bot): spawn a pad entity + engine `GamepadConnectionEvent`.
    /// Any bot type, orthogonal to every other list. See
    /// [`GamepadConnectInput`].
    #[serde(default)]
    pub gamepad_connects: Vec<GamepadConnectInput>,
    /// Frame-indexed scripted gamepad button presses (any bot,
    /// orthogonal): drive the first declared pad. See
    /// [`GamepadButtonInput`].
    #[serde(default)]
    pub gamepad_buttons: Vec<GamepadButtonInput>,
    /// Frame-indexed scripted gamepad axis writes (any bot,
    /// orthogonal): drive the first declared pad. See
    /// [`GamepadAxisInput`].
    #[serde(default)]
    pub gamepad_axes: Vec<GamepadAxisInput>,
    /// Input surface for the explorer bot: which keys/buttons/pads it may try.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_surface: Option<RawSurface>,
    /// Explorer action-selection policy (default `scheduler`). An
    /// explicit non-default policy is rejected on non-explorer bots.
    #[serde(default, skip_serializing_if = "BotPolicy::is_scheduler")]
    pub policy: BotPolicy,
    /// Removed legacy switch from the deleted exploration bot. Parsed
    /// only so validation can reject it with a message pointing at
    /// `"type": "explorer"` instead of a bare serde unknown-field error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explore: Option<bool>,
    /// Opt in to an input-free run: the bot emits NO inputs, making
    /// the scenario purely observational. Without this flag an empty
    /// scripted input list is rejected at load (a bot that never acts
    /// is usually an authoring slip — a typo'd list, a dropped key),
    /// so observe-only scenarios were unexpressible. Explicit opt-in
    /// keeps the guard for the accidental case while making
    /// intentional observation expressible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passive: bool,
}

/// A scripted mouse click: position + button + hold, frame-indexed.
///
/// Position is optional since the cursor-teleport slice (roundtable
/// v0.25, B2): with `x`/`y` ABSENT the click fires **in place**, at
/// whatever position the harness cursor currently holds — no
/// `CursorMoved`, no `MouseMotion`, exactly the message set a real
/// OS click without a preceding move produces. With `x`/`y` PRESENT
/// the legacy teleport behavior is preserved (cursor jumps to
/// `(x, y)` first), but any synthesized frame delta is disclosed as
/// an informational `cursor_teleport` finding in the report — the
/// compensating-motion hazard (a motion-reader game reacting to the
/// jump as if the player dragged) is loud, never silent. Mixing
/// (one of `x`/`y` present, the other absent) is rejected at load.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MouseClickInput {
    pub frame: u64,
    /// Window-space cursor position in logical pixels. Optional
    /// since the cursor-teleport slice: absent = click in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    /// See [`Self::x`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// Button name: "left", "right", "middle", "back", "forward".
    #[serde(default = "default_click_button")]
    pub button: String,
    /// Hold the button for N frames (default 1, mirroring key_presses).
    #[serde(default = "default_hold_frames")]
    pub hold_frames: u64,
}

fn default_click_button() -> String {
    "left".into()
}

/// A scripted mouse-motion delta: apply `(dx, dy)` every frame for
/// `repeat_frames` frames starting at `frame`. Orthogonal to the bot
/// type like `mouse_clicks`; the driver advances the cursor position
/// by the delta each frame and writes BOTH the raw `MouseMotion`
/// and the wrapped `WindowEvent::CursorMoved` (winit parity — real
/// winit sources them from different event streams; the takeover
/// synthesizes both from one position stream).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MotionInput {
    // Frame index the motion starts at.
    pub frame: u64,
    // Raw form: logical-pixel delta applied to the cursor each
    // frame. Mutually exclusive with `turn_to`/`aim_at_point`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dx: Option<f32>,
    // See [`Self::dx`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dy: Option<f32>,
    // Steering form A: sweep to an absolute yaw over
    // `repeat_frames` frames (compiled to a linear ramp of raw
    // deltas using the declared `radians_per_pixel`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_to: Option<TurnToProgram>,
    // Steering form B: compute the yaw that faces `to` from
    // `from` (given the declared conventions), then sweep to it
    // exactly like [`Self::turn_to`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_at_point: Option<AimAtPointProgram>,
    // Apply the delta for N frames (default 1; 0 is rejected — a
    // zero-repeat motion writes nothing and would silently no-op).
    #[serde(default = "default_repeat_frames")]
    pub repeat_frames: u64,
}

/// `turn_to`: sweep the accumulated yaw to `yaw_radians` (absolute,
/// relative to the yaw-zero state — see [`AimAtPointProgram::
/// yaw_zero_radians`]) over `repeat_frames` frames, ending exactly
/// at the target. The sweep accounts for all PRIOR motion entries'
/// accumulated dx (each scaled by ITS OWN `radians_per_pixel`), so
/// an authored chain of turns composes; authored prior turns must
/// appear earlier in the same `mouse_motion` list.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TurnToProgram {
    // Absolute target yaw, radians, relative to yaw-zero.
    pub yaw_radians: f32,
    // The game's look sensitivity: accumulated cursor dx (px)
    // times this yields yaw (radians). REQUIRED and nonzero — a
    // guessed default sensitivity would silently aim wrong (the
    // repeat_frames:0 doctrine: reject what would silently no-op
    // or silently mislead).
    pub radians_per_pixel: f32,
}

/// `aim_at_point`: face a world point. Pure authored geometry —
/// the compiler computes `target_yaw = atan2(to.x - from.x,
/// to.z - from.z) + yaw_zero_radians` and hands it to the same
/// sweep path as [`TurnToProgram`]. The harness never reads game
/// state at compile time (position/heading conventions are the
/// author's to declare; nothing is guessed).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AimAtPointProgram {
    // Actor position at the entry's start frame `[x, z]`.
    pub from: [f32; 2],
    // Point to face `[x, z]`. Must differ from `from` (a
    // coincident aim has no defined heading — rejected).
    pub to: [f32; 2],
    // World-space heading the actor faces at yaw-zero, radians,
    // in the SAME atan2(x, z) convention as the computed target
    // (heading is measured atan2(x, z); an actor spawning facing
    // -Z with yaw-zero declares yaw_zero_radians = pi, one facing
    // +Z declares 0, +X declares pi/2, -X declares -pi/2).
    pub yaw_zero_radians: f32,
    // See [`TurnToProgram::radians_per_pixel`].
    pub radians_per_pixel: f32,
}

fn default_repeat_frames() -> u64 {
    1
}

/// A scripted scroll-wheel delta: emit `(dx, dy)` at `frame`, in
/// `MouseScrollUnit` units. Units: "line" (the OS wheel-notch unit —
/// one notch ≈ one line; the default, matching a real mouse wheel
/// under winit on desktop platforms) or "pixel" (trackpad/smooth-
/// scroll events deliver pixel-unit deltas). A third unit would be
/// rejected by bevy_input itself, so validation mirrors the two-unit
/// enum exactly.
///
/// Scroll, unlike `mouse_motion`, moves no cursor and holds nothing —
/// it is a pure per-frame message pair, so there is no
/// `repeat_frames` (one entry = one emission; repeat by authoring more
/// entries) and no held state to refcount. Zero deltas are rejected
/// at load (a zero-delta scroll writes a message nothing reacts to —
/// the same silent-no-op doctrine as `repeat_frames: 0`).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScrollInput {
    /// Frame index the scroll fires at.
    pub frame: u64,
    /// Optional window-space cursor position (logical pixels) the
    /// harness teleports to BEFORE firing the wheel on the same frame.
    /// Absent leaves the cursor where it was (the legacy scroll-only
    /// behavior). Both present or both absent, like `mouse_clicks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    /// See [`Self::x`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// Horizontal scroll amount (positive = right).
    pub dx: f32,
    /// Vertical scroll amount (positive = up, winit's convention).
    pub dy: f32,
    /// Scroll unit: "line" (default, mouse-wheel notches) or
    /// "pixel" (trackpad/smooth scroll).
    #[serde(default = "default_scroll_unit")]
    pub unit: String,
}

fn default_scroll_unit() -> String {
    "line".into()
}

/// Frame-indexed scripted gamepad CONNECT (the backend-role bot).
/// At `frame` the bot does exactly what `bevy_gilrs` does in a live
/// run (`gilrs_system.rs`): spawn the pad entity and write the
/// `GamepadConnectionEvent` the engine's `gamepad_connection_system`
/// consumes (`gamepad.rs:1511` — it inserts `Name` + `Gamepad` on the
/// referenced entity; `GamepadSettings` arrives via `Gamepad`'s
/// `require`). The bot injects in `PreUpdate` before `InputSystems`, so
/// the engine consumes the connection in that same frame and the pad is
/// observable to `Update`/`FixedUpdate` immediately.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GamepadConnectInput {
    /// Frame index the connect fires at.
    pub frame: u64,
    /// Pad name, inserted as the entity's `Name` exactly as an OS
    /// backend would report it. Default "bevy-playtest pad".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// USB vendor id (bevy's `Gamepad::vendor_id`). Informational —
    /// nothing in the engine branches on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_id: Option<u16>,
    /// USB product id (bevy's `Gamepad::product_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<u16>,
}

pub fn default_pad_name() -> String {
    "bevy-playtest pad".into()
}

/// Frame-indexed scripted gamepad BUTTON press. Mirrors
/// `mouse_clicks`/`key_presses`: a press writes the raw analog
/// value 1.0 at `frame` and a release 0.0 at `frame + hold_frames`
/// through BOTH raw channels a backend fills (`RawGamepadEvent` +
/// `RawGamepadButtonChangedEvent`, bevy_gilrs parity); the engine's
/// `gamepad_event_processing_system` folds them into the `Gamepad`
/// component's digital state (pressed when raw >= 0.75, released
/// when raw <= 0.65 — `ButtonSettings` defaults, `gamepad.rs:889-898`;
/// the boundaries are INCLUSIVE: 0.75 exactly IS a press, 0.65
/// exactly IS a release) and emits the
/// derived `GamepadButtonStateChangedEvent`/`GamepadButtonChangedEvent`
/// streams. Digital state persists across the hold window (no
/// per-frame repeats). v1: buttons drive the FIRST declared pad
/// (see `GamepadConnectInput`; a scenario may connect more than
/// one pad — extra pads exist for the game to see, but the script
/// drives pad 0 only).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GamepadButtonInput {
    /// Frame index the press fires at. Must be at least one frame
    /// AFTER the first `gamepad_connects` frame (injection runs in
    /// `PreUpdate` before `InputSystems`; validation keeps the
    /// stricter authored timeline so the connection frame cannot race
    /// the component insert — rejected at load, loud over silent).
    pub frame: u64,
    /// Button name: "south", "east", "north", "west", "c", "z",
    /// "left_trigger", "left_trigger2", "right_trigger",
    /// "right_trigger2", "select", "start", "mode", "left_thumb",
    /// "right_thumb", "dpad_up", "dpad_down", "dpad_left",
    /// "dpad_right" (bevy's `GamepadButton` variants, snake_case).
    pub button: String,
    /// Hold the button for N frames (default 1, mirroring
    /// key_presses/mouse_clicks).
    #[serde(default = "default_hold_frames")]
    pub hold_frames: u64,
}

/// Frame-indexed scripted gamepad AXIS write: set `axis` to the
/// authored `value` on `frame`, once (analog buttons — triggers —
/// are written as digital presses; see `GamepadButtonInput`).
/// Delivered through BOTH raw channels (`RawGamepadEvent` +
/// `RawGamepadAxisChangedEvent`, bevy_gilrs parity); the engine
/// filters through the pad's `AxisSettings` (defaults: deadzone
/// +/-0.05 folds to 0, livezone +/-1.0 saturates, changes smaller
/// than the 0.01 threshold vs the stored value are SWALLOWED) and
/// stores the RAW authored value verbatim in the `Gamepad`
/// component (`filtered_value.raw`, `gamepad.rs:1627`) while the
/// derived `GamepadAxisChangedEvent` carries the SCALED
/// deadzone-remapped value. Authored values outside [-1.0, 1.0]
/// are clamped by the engine itself — NOT at write time
/// (`Axis::set` stores the value verbatim, `axis.rs:48-50`), but at
/// READ time (`Axis::get` clamps to `[Axis::MIN, Axis::MAX]`,
/// `axis.rs:52-59`) — so authored numbers in range arrive verbatim
/// while out-of-range ones read back clamped; author in range.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GamepadAxisInput {
    /// Frame index the write fires at. Same connect-relative rule
    /// as `GamepadButtonInput::frame`.
    pub frame: u64,
    /// Axis name: "left_stick_x", "left_stick_y", "left_z",
    /// "right_stick_x", "right_stick_y", "right_z" (bevy's
    /// `GamepadAxis` variants, snake_case).
    pub axis: String,
    /// Analog value in [-1.0, 1.0]. Finite (NaN/inf reject at load);
    /// out-of-range values are engine-clamped, not rejected.
    pub value: f32,
}

/// Liveness configuration.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LivenessConfig {
    #[serde(default)]
    pub mode: LivenessMode,
    #[serde(default = "default_liveness_timeout")]
    pub timeout_s: f32,
    /// Progress-liveness oracle configuration (default: auto mode,
    /// 8.0s window, 0.25s samples). See [`ProgressConfig`].
    #[serde(default, skip_serializing_if = "progress_is_default")]
    pub progress: ProgressConfig,
}

fn progress_is_default(p: &ProgressConfig) -> bool {
    *p == ProgressConfig::default()
}

fn default_liveness_timeout_impl() -> f32 {
    default_liveness_timeout()
}

impl Default for LivenessConfig {
    fn default() -> Self {
        Self {
            mode: LivenessMode::default(),
            timeout_s: default_liveness_timeout_impl(),
            progress: ProgressConfig::default(),
        }
    }
}

/// Liveness mode.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LivenessMode {
    /// Real-time: violation if no liveness signal for timeout_s.
    #[default]
    RealTime,
    /// Disable the liveness oracle (loud: recorded in report warnings).
    Off,
}

// ---------------------------------------------------------------------------
// Progress-liveness configuration
// ---------------------------------------------------------------------------

fn default_progress_window() -> f32 {
    8.0
}

fn default_progress_sample() -> f32 {
    0.25
}

/// What the progress oracle treats as the observable game-state surface.
///
/// - `auto`: counts-only breadth (entity count, archetype count,
///   reflected component-type counts) ∪ marker values ∪
///   `include_paths`-scoped resource values. The counts-only core
///   covers structural progress (spawns, archetype changes,
///   component add/remove) without reflection requirements; the
///   value-bearing parts are additive.
/// - `markers`: only the named markers (see [`ProgressConfig`]).
///   Narrowest and cheapest; requires the game to name its signals.
/// - `off`: the progress oracle does not run at all.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProgressMode {
    #[default]
    Auto,
    Markers,
    Off,
}

/// Progress-liveness configuration: distinguishes a churning-but-dead
/// world (frames keep ticking, no game state evolves) from one that is
/// actually progressing.
///
/// Sampling: the recorder samples the progress surface every
/// `sample_s` seconds of simulated time and evaluates one window every
/// `window_s` seconds (per-window recompute; no cross-window state).
/// Both periods are quantized to whole frames and the window to a
/// whole number of sample intervals (see `ProgressRecorder::new`);
/// authored configs off that grid are rejected by validation.
///
/// Suppression of heartbeat/ticker values: any marker (or, in `auto`,
/// include_paths resource) whose value changes in ≥90% of a window's
/// samples is treated as a ticker for that window and does not count
/// as progress evidence.
///
/// Violation: a stall is a window where the run was churning
/// (frozen-world saw zero changes) at every sampled frame AND no
/// non-ticker surface change occurred. It gates as `stalled_progress`
/// only when the config declares what progress means (`markers`,
/// `include_paths`, mode `markers`, or `require_surface`); an
/// undeclared scenario is SILENT (rules-audit demote: the counts-only
/// auto core cannot tell a dead game from a quiet stretch).
///
/// An empty surface (nothing verifiable at all) yields the warn-only
/// `progress_surface_empty` for a declared scenario, and nothing for
/// an undeclared one. Neither progress advisory can ever gate a run.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProgressConfig {
    /// Surface selection mode (default `auto`).
    #[serde(default)]
    pub mode: ProgressMode,
    /// Named reflected RESOURCES whose values are hashed into the
    /// surface (full type path or short name, resolved like invariant
    /// targets). These are the game's declared progress markers —
    /// score, lap counters, phase enums, objective states.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    /// Extra resource type paths whose VALUES are hashed into the
    /// surface in `auto` mode. Entries ending in `::` act as path
    /// PREFIXES matching every reflected resource under that module
    /// path (e.g. `"mygame::"` watches `mygame::sim::Score` and
    /// `mygame::clock::Clock` alike); other entries resolve as exact
    /// full type paths or unambiguous short names, failing loudly on
    /// typos or ambiguity. Without this, `auto` covers counts only
    /// for resources — resource values require explicit scoping to
    /// avoid hashing volatile engine-adjacent state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include_paths: Vec<String>,
    /// Resource type paths (full-path prefix match) to exclude from
    /// the surface — e.g. known tickers or third-party cache types
    /// that would fake progress. Subtracts everywhere, in every mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Window length in seconds: one progress verdict per window.
    #[serde(default = "default_progress_window")]
    pub window_s: f32,
    /// Sampling period in seconds within a window.
    #[serde(default = "default_progress_sample")]
    pub sample_s: f32,
    /// Declare progress: opts the scenario into the progress oracle's
    /// findings — a stall on the counts-only surface gates as
    /// `stalled_progress`, and an empty surface is reported under the
    /// warn-only `progress_surface_empty` (reported, never gating).
    /// Without it the progress oracle is silent about stalls and empty
    /// surfaces (rules-audit demote). Set when the scenario's
    /// purpose REQUIRES verifiable progress (regression gateways);
    /// leave off for exploratory playtests.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_surface: bool,
}

impl Default for ProgressConfig {
    fn default() -> Self {
        Self {
            mode: ProgressMode::default(),
            markers: Vec::new(),
            include_paths: Vec::new(),
            exclude: Vec::new(),
            window_s: default_progress_window(),
            sample_s: default_progress_sample(),
            require_surface: false,
        }
    }
}

/// Raw input surface declaration: defines what raw inputs are available
/// for the explorer bot to try.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSurface {
    /// Explicit key allowlist. `None` leaves the explorer's code/bound/
    /// blind tiers intact; `Some([])` narrows keys to none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    /// Mouse buttons for explorer sampling. Default: all three primary
    /// buttons; an explicitly empty list opts out of mouse clicks.
    #[serde(default = "default_mouse_buttons")]
    pub mouse_buttons: Vec<String>,
    /// Gamepad button/axis names the explorer may use. `None` keeps the
    /// explorer's scanned and bound pad candidates; an explicit list
    /// (even empty) narrows pad candidates to those names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<Vec<String>>,
}

fn default_mouse_buttons() -> Vec<String> {
    vec!["Left".into(), "Right".into(), "Middle".into()]
}

/// The default blind keyboard backbone: WASD + arrows. Movement keys
/// reward repetition (position integration compounds), so this is
/// the FALLBACK surface — what the explorer samples when no better
/// information exists: no source scan, a failed/empty scan, or a
/// scan yielding no usable keys.
pub const BACKBONE_KEYS: &[&str] = &[
    "KeyW",
    "KeyA",
    "KeyS",
    "KeyD",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
];

impl Default for RawSurface {
    fn default() -> Self {
        Self {
            keys: None,
            mouse_buttons: default_mouse_buttons(),
            pads: None,
        }
    }
}

/// scripted: press+release a key at a given frame, through the
/// real keyboard input chain.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct KeyPressInput {
    pub frame: u64,
    /// Key name: "space", "enter", "escape", "tab", "backspace",
    /// "up"/"down"/"left"/"right", single letters a-z, digits 0-9.
    pub key: String,
    /// Hold the key for N frames (default 1).
    #[serde(default = "default_hold_frames")]
    pub hold_frames: u64,
}

/// A scenario invariant.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Invariant {
    pub name: String,
    pub rule: InvariantRule,
    // nodes_in_bounds
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_z: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_z: Option<f32>,
    /// Target selector. `all` (zero-annotation) applies
    /// `nodes_in_bounds` to every entity with a Transform;
    /// `with_component` names a registered component type for
    /// `component_check` (see `TargetSelector`).
    #[serde(default)]
    pub target_selector: Option<crate::enums::TargetSelector>,
    /// Threshold compared against by `component_check` (numeric).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// Reflect path to the numeric leaf `component_check` compares
    /// (e.g. `translation.z`, `hp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Comparison operator for `component_check`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckOp>,
    /// Registered resource type name (`resource_check` /
    /// `stagnant_resource`): the full registered type path, or an
    /// unambiguous short path (same resolution rules as
    /// `target_selector.with_component`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Rate-form (`stagnant_resource` only): reflect path to the
    /// numeric DRIVER leaf that must strictly advance while the
    /// watched leaf stays constant (e.g. a match clock). Defaults to
    /// the same resource as `resource`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_resource: Option<String>,
    /// Rate-form (`stagnant_resource` only): reflect path to the
    /// numeric driver leaf (on `driver_resource`, default
    /// `resource`) that must strictly advance for the window to
    /// accumulate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_path: Option<String>,
    /// Rate-form (`stagnant_resource` only): the watched leaf must
    /// stay constant for at most this many **driver-leaf units** of
    /// advance before the invariant fires — NOT seconds unless the
    /// driver literally counts seconds (a tick counter advancing
    /// +1 per FixedUpdate tick consumes the window in ticks; a
    /// 300-unit window at 20 ticks/s elapses in 15 wall seconds).
    /// The budget is consumed in the driver's own unit; the author's
    /// mental unit is the driver's unit. On the soak-family rules
    /// (`pairwise_separation`, `tracks`) it is the fly-by soak:
    /// episodes shorter than the window are discarded as
    /// transients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_s: Option<f32>,
    /// Rate-form (`stagnant_resource` only): optional declaration of
    /// the driver leaf's advance rate, in driver units per wall
    /// second. Enables load-time fit validation: with the rate
    /// declared, `window_s / rate` must fit inside `duration_s`, so
    /// an unelidable window is caught at load with a numerically
    /// true message instead of a rejected-by-assumption one. When
    /// omitted, no duration-coupled rejection applies and the
    /// post-run elision audit (`window_unelapsed`) is the only
    /// judge. Doubles as documentation of the driver's unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_units_per_second: Option<f32>,
    /// Eventually mode (`component_check` and `resource_check`): the
    /// predicate must hold for all selected entities (component) /
    /// for the resource leaf (resource) at least once within this
    /// deadline (seconds). Without it, the predicate must hold on
    /// every frame where the selector matched anything / the
    /// resource was present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eventually_s: Option<f32>,
    /// Minimum allowed distance between any two selected entities
    /// (`pairwise_separation` only): ε semantics — this is
    /// "coincident bodies", NOT "personal space". The threshold
    /// must sit BELOW gameplay-speed closing distances or
    /// legitimate fly-bys false-positive; the rule's soak
    /// (`window_s`) discards the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_distance: Option<f32>,
    /// Which transform the enumeration reads per selected entity
    /// (`pairwise_separation` only): `local` (default — the
    /// historical behavior, additive-safe for every existing
    /// root-scoped pin) reads `Transform.translation()`;
    /// `global` reads the composed `GlobalTransform.translation()`
    /// — the parented-bodies tier. World-space coincidence among
    /// parented bodies is invisible to the local read (their
    /// locals differ), and coincident locals under differently-
    /// posed parents are not world overlap at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_frame: Option<crate::enums::SpatialFrame>,
    /// CROSS-POPULATION-ONLY pairs (`pairwise_separation` only,
    /// kickflip's form): judge ONLY pairs whose two entities carry
    /// DIFFERENT union member markers (a mobile rider vs many
    /// static props — prop-prop pairs are pure noise, firing by
    /// construction). Valid ONLY alongside a `with_component_any`
    /// target_selector (rejected otherwise at validation — there
    /// are no populations to cross in the single-name or `all`
    /// forms). Dual-marker (intersection) entities are in every
    /// set they match and therefore pair with EVERYONE, including
    /// same-other-population members — intersection entities are
    /// never excluded from pairing. Default false: all pairs in
    /// the union (the four-seat majority form — guest-guest and
    /// staff-staff interpenetration are real bugs too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_population_only: Option<bool>,
    /// Numerical agreement band (`tracks` only): the absolute
    /// slack between the follower leaf and its leader leaf —
    /// REQUIRED, finite >= 0; any default would silently author
    /// a band the game never chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f32>,
    /// Arming threshold (`response` only): the watched leaf RISES
    /// above this value to arm the service obligation — armed
    /// demand must fall by at least `drop` within `window_s` of
    /// driver advance. Required, finite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm_above: Option<f64>,
    /// Service magnitude (`response` only): once armed (the watched
    /// leaf rises above `arm_above`), the leaf must fall by at
    /// least this amount within `window_s` of driver advance — in
    /// LEAF units, measured from the armed value. Required,
    /// finite > 0.
    #[serde(default, rename = "drop", skip_serializing_if = "Option::is_none")]
    pub drop_amount: Option<f64>,
    /// Leader selector (`tracks` only): a `with_component`
    /// selector naming the REFERENCE entities whose leaf the
    /// followers must agree with. REQUIRED; `all` is not
    /// offered (an unbounded leader set is a cost hole and a
    /// vacuity trap). Multiple leaders mean closest-leader
    /// pooling: a follower disagrees only when it disagrees
    /// with EVERY leader (agreeing with any leader is
    /// agreeing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_selector: Option<crate::enums::TargetSelector>,
    /// Follower selector (`tracks` only): the selector for the
    /// JUDGED entities. REQUIRED; `all` is allowed — "every
    /// Transform-carrying entity must track the leader" is a
    /// legitimate wide demand (the pile discriminator
    /// authored broad). The follower and leader sets may
    /// OVERLAP or coincide: the self-pair form (the same
    /// entity judged through two different leaves) is
    /// first-class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follower_selector: Option<crate::enums::TargetSelector>,
    /// Numeric reflect path to the LEADER leaf (`tracks` only):
    /// resolved per leader entity via the generic entity path
    /// (selector-component first, Transform fallback) — e.g.
    /// `translation.x` on the leader's Transform.
    /// REQUIRED, non-empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_path: Option<String>,
    /// Numeric reflect path to the FOLLOWER leaf (`tracks`
    /// only): resolved per follower entity the same way.
    /// REQUIRED, non-empty. On the self-pair pile form the
    /// follower path addresses the composed axis (e.g.
    /// `0.translation.x` on GlobalTransform) while the leader
    /// path addresses the local axis (`translation.x`).
    /// REQUIRED, non-empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follower_path: Option<String>,
}

impl Scenario {
    /// The scenario's EFFECTIVE bot set — the ONE accessor every
    /// consumer funnels through (the `component_names()` lesson:
    /// no consumer re-derives the effective set). Yields `bots`
    /// when non-empty, else the singular `bot` as a one-item
    /// (possibly empty) iterator. A scenario reaching the driver
    /// is guaranteed non-empty by validation (rule 4: neither
    /// present rejects), so consumers may treat empty as
    /// unreachable defense.
    pub fn effective_bots(&self) -> impl Iterator<Item = &BotConfig> {
        if !self.bots.is_empty() {
            Either::Left(self.bots.iter())
        } else {
            Either::Right(self.bot.as_ref().into_iter())
        }
    }

    /// Whether the run is multi-bot (a non-empty `bots` list). The
    /// singular `bot` is exactly today's behavior, so this is the
    /// flag for surfaces that need the v1 multi-bot restrictions
    /// (e.g. minimize's loud REJECT).
    pub fn is_multi_bot(&self) -> bool {
        !self.bots.is_empty()
    }

    /// The SINGULAR bot, for the single-owner systems (scripted
    /// mouse, scripted motion). Validation guarantees a scenario
    /// reaching the driver has at least one effective bot (lint
    /// rule 4), and every mouse-armed bot is singular in v1 (lint
    /// rules 6/7 reject multi-bot mouse inputs), so a validated
    /// scenario never hits the
    /// `expect` here. Loud panic over silent no-op (the
    /// component-names lesson: silent holes are the enemy).
    /// Multi-bot consumers must NOT use this — they iterate
    /// [`Scenario::effective_bots`].
    pub fn single_bot(&self) -> &BotConfig {
        self.bot
            .as_ref()
            .expect("validated scenarios carry a singular bot for single-owner systems")
    }
}

/// The two-iterator `Either` the accessor needs (avoids boxing);
/// private to the scenario module.
enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L, R> Iterator for Either<L, R>
where
    L: Iterator,
    R: Iterator<Item = L::Item>,
{
    type Item = L::Item;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Either::Left(l) => l.next(),
            Either::Right(r) => r.next(),
        }
    }
}

// ---------------------------------------------------------------------------
// Submodules, re-exported so every pre-split `scenario::X` path
// (and downstream `bevy_playtest::scenario::X`) resolves unchanged.
// ---------------------------------------------------------------------------

mod fields;
mod keys;
mod validate;

pub use crate::motion_compile::compile_into_deltas;
pub use crate::params::*;
pub use crate::settle::{
    Pass, PlaytestSettleReady, ReplayPass, DEFAULT_SETTLE_DEADLINE_S, MAX_SETTLE_DEADLINE_S,
};
pub use keys::*;
pub(crate) use validate::seconds_to_ticks_ceil;
pub use validate::*;
