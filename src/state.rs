//! Runtime state resources: violations and metrics.

use crate::rules::Rule;
use serde::{Deserialize, Serialize};

pub use crate::input::learned::LearnedSummary;
use std::collections::BTreeMap;

/// The type of [`PlaytestReport::progress_samples`], public here
/// because the progress module itself is crate-private.
pub use crate::progress::ProgressSample;

// ---------------------------------------------------------------------------
// Violations — dedup by (rule, target), ordered by first_frame
// ---------------------------------------------------------------------------

/// Canonicalize a violation target for FINGERPRINTING purposes
/// (the sweep's known-bugs DB and the issue DB share this).
/// Relocated from `sweep.rs` (always-compiled home): both the
/// take over-gated sweep and the core `issues` module call it,
/// so it must exist in every feature combination (B1 fold:
/// `cargo check --no-default-features --features in-process`
/// had the issues module reaching into a takeover-gated module).
/// Behavior is byte-for-byte the pre-relocation sweep function.
///
/// Collapses Bevy's per-ENTITY debug targets (`"3v1"` —
/// `{index}v{generation}`) of the two GLOBAL entity oracles
/// (`nodes_in_bounds` / `finite_transforms`) to the literal
/// `"entity"` (indices/generations vary across seeds — the RAW
/// target would fragment one bug into N fingerprints); every
/// other rule keeps its trimmed target verbatim (authored
/// invariants NAME a rule but choose free-form targets).
/// Extend conservatively: a wrong collapse merges two different
/// findings, which breaks every fingerprint gate's core promise.
pub fn canonical_target(rule: &str, target: &str) -> String {
    let trimmed = target.trim();
    // Restrict the collapse to the two GLOBAL oracles that report
    // per-ENTITY targets (`oracles.rs`: `format!("{entity:?}")` for
    // nodes_in_bounds / finite_transforms). Authored invariants
    // NAME a rule but choose free-form targets (the invariant name
    // is the target in `invariant_eval`) — scenario validation
    // REJECTS entity-shaped or `entity`-named nodes_in_bounds
    // invariants precisely so this collapse can never swallow them
    // (see `validate_scenario`): a game-defined target that merely
    // LOOKS entity-like cannot reach this code for those rules.
    if rule != Rule::NodesInBounds.name() && rule != Rule::FiniteTransforms.name() {
        return trimmed.to_string();
    }
    // Bevy's Entity debug format (bevy_ecs 0.20):
    // "{index}v{generation}", e.g. `3v1` (index: u32,
    // generation: u32 — no `#bits` suffix; PLACEHOLDER only in
    // sparse-set debug builds). Both halves must be non-empty
    // ASCII digits. Exact shape match, so near-miss targets never
    // collapse.
    let is_entity_debug = trimmed.split_once('v').is_some_and(|(idx, gen)| {
        !idx.is_empty()
            && !gen.is_empty()
            && idx.bytes().all(|b| b.is_ascii_digit())
            && gen.bytes().all(|b| b.is_ascii_digit())
    });
    if is_entity_debug {
        "entity".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `harness_mode` marker for lint-mode reports. Relocated from
/// `plugin.rs` (always-compiled home): the issues module's mint
/// refuses lint mode by comparing against this constant, and the
/// issues module is core in every feature combination (B1 fold —
/// same seam as [`canonical_target`]). Distinct from
/// `"takeover"` (a real driven run) and `"in_process"` (library
/// API): a lint report is a config-coherence artifact about a
/// scenario — a crash-marked lint report means the GAME crashed
/// at boot, not that the scenario was executed.
pub const HARNESS_MODE_LINT: &str = "lint";

/// A single violation occurrence.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ViolationEntry {
    pub rule: crate::rules::FindingRule,
    pub target: String,
    pub first_frame: u64,
    pub last_frame: u64,
    pub count: u64,
    /// Detail + intent context at FIRST occurrence (reproduction anchor).
    pub detail: String,
    /// Detail at the most recent occurrence (trend/debug).
    pub last_detail: String,
    /// Structured annotation (serialized as `_meta`), present when
    /// the oracle has machine-readable evidence for this finding (e.g.
    /// frozen-world `stepping`). Sits NEXT TO the verbatim
    /// `detail` — never inside it — so consumers parsing details as
    /// raw text are unaffected.
    #[serde(rename = "_meta", skip_serializing_if = "Option::is_none", default)]
    pub meta: Option<crate::discovery::surface::ViolationMeta>,
    /// Capture phase for sink-captured findings (panic/log/system_error):
    /// one of `setup`, `prelude`, `run`, `finalize`. Absent on findings
    /// produced by the driver oracles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The issue-DB adjudication block (`{id, status}`, additive:
    /// present only when this finding matched a fingerprint in the
    /// run's issues file — open/muted => reported-but-not-gating;
    /// resolved => REOPENED, gating). NEVER suppresses the
    /// finding — annotate-only (memo §2.5). Absent on pre-field
    /// reports and never-matched findings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<crate::issues::IssueMatch>,
    /// Name of an earlier invariant whose missed deadline makes this
    /// miss a dependent consequence rather than an independent finding.
    /// Suppressed entries stay in the report for evidence but do not
    /// select `first_unmet` or add a second failure reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_by: Option<String>,
}

/// Runtime violation tracker.
#[derive(Clone, Debug, Default)]
pub struct Violations {
    pub entries: BTreeMap<(String, String), ViolationEntry>,
}

impl ViolationEntry {
    /// The issue-DB adjudication block the gate attached to this
    /// violation, if any: `matches("<id>", "<status>")` mirrors
    /// the twins' assertion seam. `None` = no issue matched.
    pub fn issue_matches(&self, id: &str, status: &str) -> bool {
        self.issue
            .as_ref()
            .is_some_and(|m| m.id == id && crate::issues::status_name(&m.status) == status)
    }

    /// Whether this violation's matched issue was a RESOLVED
    /// issue re-sighting (REOPENED — the regression alarm; gates).
    pub fn status_is_reopened(&self) -> bool {
        self.issue
            .as_ref()
            .is_some_and(|m| m.status == crate::issues::IssueStatus::Resolved)
    }
}

impl Violations {
    /// Merge another violation list into this one (post-run
    /// aggregation — e.g. the capture engine's findings joining
    /// the run's list). Takes the donor's entries (draining it);
    /// same-key collisions follow the `report` convention (count
    /// + last-frame/detail extend the existing entry).
    pub fn merge(&mut self, donor: &mut Self) {
        let donor_entries = std::mem::take(&mut donor.entries);
        for ((rule, target), entry) in donor_entries {
            let key = (rule.clone(), target.clone());
            match self.entries.get_mut(&key) {
                Some(existing) => {
                    existing.count += entry.count;
                    existing.last_frame = existing.last_frame.max(entry.last_frame);
                    if existing.last_detail.len() < entry.last_detail.len() {
                        existing.last_detail = entry.last_detail;
                    }
                }
                None => {
                    self.entries.insert(key, entry);
                }
            }
        }
    }

    pub fn report(&mut self, rule: crate::rules::Rule, target: &str, detail: String, frame: u64) {
        let key = (rule.name().to_string(), target.to_string());
        // Details are reported verbatim: consumers (JUnit renderers,
        // dashboards) parse them as raw text.
        let prefixed = detail;
        let entry = self.entries.entry(key).or_insert_with(|| ViolationEntry {
            rule: rule.into(),
            target: target.to_string(),
            first_frame: frame,
            last_frame: frame,
            count: 0,
            detail: prefixed.clone(),
            last_detail: prefixed.clone(),
            meta: None,
            phase: None,
            issue: None,
            suppressed_by: None,
        });
        entry.count += 1;
        entry.last_frame = frame;
        entry.last_detail = prefixed;
    }

    /// Snapshot sorted by first_frame.
    pub fn snapshot(&self) -> Vec<ViolationEntry> {
        let mut v: Vec<ViolationEntry> = self.entries.values().cloned().collect();
        v.sort_by(|a, b| {
            (a.first_frame, &a.rule, &a.target).cmp(&(b.first_frame, &b.rule, &b.target))
        });
        v
    }
}

// ---------------------------------------------------------------------------
// Runtime state resources
// ---------------------------------------------------------------------------

/// Metrics exported in reports.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub input_count: u64,
    pub frame_count: u64,
    pub worst_frame_ms: f64,
    pub crash_detected: bool,
}

/// Audit-trail action entry.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionEntry {
    pub frame: u64,
    pub source: String,
    pub action: String,
    pub details: Option<String>,
}

/// One per-injected-input DELIVERY trace entry (B1, roundtable
/// v0.25, cheap tier): whether each injected press registered on
/// the engine channel the harness seeds. `Delivered` = the frame
/// after injection, `ButtonInput` showed `just_pressed` or
/// Outcome of the settle prelude (`settle_assets: true`, issue #299).
/// Attached to every settle-enabled run's report as
/// `PlaytestReport::settle`; absent (`None`) for non-settle runs and
/// crash stubs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SettleOutcome {
    /// Whether the settle phase executed. Always true when this
    /// outcome is attached (the field exists so a partial report can
    /// distinguish "did not run" from "ran" without a None fork in
    /// future producers).
    pub ran: bool,
    /// How the settle phase ended.
    pub outcome: SettleResult,
    /// Number of settle-phase `app.update()` calls, INCLUDING the
    /// first (Startup) update of the prelude. Unrecorded updates;
    /// they consume no frame budget.
    pub updates: u64,
    /// The EFFECTIVE wall-clock deadline (seconds): the authored
    /// `settle_deadline_s` or the 30 s default.
    pub deadline_s: f64,
    /// Whether completion was signaled by the game's readiness hook
    /// (quiet, or hook-signaled failed). `false` for deadline
    /// timeouts.
    pub via_hook: bool,
}

/// How the settle phase ended. `timeout` and `failed` are GATING
/// (they emit `settle_deadline` / `settle_failed` findings and fail
/// the run); `quiet` is the healthy case and never gates.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SettleResult {
    /// The game marked readiness; the run proceeds to recorded frame 0.
    Quiet,
    /// The deadline expired before readiness: gating
    /// `settle_deadline` finding, no recorded frames.
    Timeout,
    /// The game marked the settle failed: gating `settle_failed`
    /// finding, no recorded frames.
    Failed,
}

/// `ran: true` is the only attached shape today.
impl Default for SettleOutcome {
    fn default() -> Self {
        Self {
            ran: true,
            outcome: SettleResult::Quiet,
            updates: 0,
            deadline_s: crate::settle::DEFAULT_SETTLE_DEADLINE_S,
            via_hook: true,
        }
    }
}

/// `pressed` for the code. `Undelivered` = neither (the press
/// went blind between harness and ButtonInput-reading game code).
/// `Unresolved` = the run ended before the entry could be resolved.
/// Statuses about the ENGINE CHANNEL only — a game reading raw
/// messages (a chat console) never appears here as anything but
/// a delivered-to-engine fact; per-reader attribution is the
/// polish tier, deliberately not built.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InputDeliveryStatus {
    /// `ButtonInput` showed the code after translation on the injection frame.
    Delivered,
    /// Neither `just_pressed` nor `pressed` on the same-frame check.
    Undelivered,
    /// Run ended before the entry could be resolved.
    Unresolved,
}

/// Game-side witness for consumed input commands. A game system calls
/// [`Self::consume`] from the system that actually consumes a command
/// (not from `ButtonInput` alone); the harness stamps the current frame
/// onto the matching `input_trace` entry as `consumed_frame`.
#[derive(bevy_ecs::prelude::Resource, Default, Debug)]
pub struct InputConsumptionWitness {
    consumed: Vec<String>,
}

impl InputConsumptionWitness {
    /// Record that the calling game system consumed the input identified
    /// by `code` (for example `"KeyD"` or `"left"`) this frame.
    pub fn consume(&mut self, code: impl Into<String>) {
        self.consumed.push(code.into());
    }

    pub(crate) fn drain_consumed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.consumed)
    }
}

/// Per-injected-press delivery trace entry.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InputTraceEntry {
    /// Frame the press was INJECTED on.
    pub frame: u64,
    /// `key` or `mouse_button`.
    pub kind: String,
    /// Canonical code name as authored/bot-labeled (e.g. `KeyW`,
    /// `left`).
    pub code: String,
    /// Delivery status against the harness-seeded engine channel.
    pub status: InputDeliveryStatus,
    /// Frame on which the engine channel showed the translated press
    /// (`ButtonInput::just_pressed` after `app.update()`). This is the
    /// translation tick, distinct from the emitted tick in `frame`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translated_frame: Option<u64>,
    /// Frame on which a game-side witness consumed the command. Never
    /// inferred from `ButtonInput` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumed_frame: Option<u64>,
    /// Human-facing elaboration; `None` on plain `delivered`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Explorer v2 per-run coverage summary (harness bookkeeping only):
/// what the bot saw, tried and got a reaction from. Places are distinct
/// `ActionSurface::screen` keys seen during the run (the place signature
/// is not available on this branch; see `docs/reference/report.md`).
/// Candidate counts are keyed by stable surface candidate keys, sorted
/// for deterministic reports. Never-tried keys are capped
/// ([`COVERAGE_NEVER_TRIED_CAP`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverageSummary {
    /// Distinct place identities (screens) reached.
    pub places_reached: usize,
    /// Distinct candidates seen on any surface.
    pub candidates_seen: usize,
    /// Candidates emitted at least once.
    pub candidates_tried: usize,
    /// Candidates whose action ever produced a reaction.
    pub candidates_reacted: usize,
    /// Candidates seen but never emitted.
    pub candidates_never_tried: usize,
    /// Per-evidence-tier counts, in fixed tier order.
    pub by_evidence: Vec<EvidenceCoverage>,
    /// Bounded, sorted sample of never-tried candidate keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub never_tried: Vec<String>,
    /// Input kinds emitted at least once, in stable report order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_kinds_exercised: Vec<String>,
    /// Input kinds the action language can express but the bot never
    /// emitted, in stable report order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_kinds_never_exercised: Vec<String>,
    /// Key/chord reaction credits whose fresh-App replay confirmed the
    /// key was necessary (archive episode driver only).
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub key_reactions_confirmed: usize,
    /// Key/chord reaction credits rejected because the target place was
    /// reached without the reacting action (timed transition).
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub key_reactions_rejected: usize,
    /// Key/chord reaction credits left unconfirmed (cap, snapshot
    /// restore, replay failure/crash, or reconstruction mismatch); their
    /// credit is kept and disclosed here.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub key_reactions_unconfirmed: usize,
}

fn is_zero_count(n: &usize) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// Per-evidence-tier candidate counts.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceCoverage {
    /// Evidence tier name (`declared`, `code`, `learned`, `hittable`,
    /// `blind`).
    pub evidence: String,
    pub seen: usize,
    pub tried: usize,
    pub reacted: usize,
    pub never_tried: usize,
}

/// Cap on the never-tried key list carried in the report.
pub const COVERAGE_NEVER_TRIED_CAP: usize = 32;

/// Reflected state-variant coverage (harness bookkeeping only): which
/// declared variants of each reflected `States` enum were actually
/// entered during the run. Only states whose `State<S>` resource is
/// registered with reflection are visible here; absence means "not
/// enumerable through reflection", never "no states exist".
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StateCoverage {
    /// One row per reflected state enums discovered in the type registry.
    pub by_state: Vec<StateTypeCoverage>,
    /// Honest caveats (e.g. a reflected state with no enum metadata).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Coverage for one reflected `States` enum.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StateTypeCoverage {
    /// The state enum's full type path.
    pub state_type: String,
    /// Every variant declared on the reflected enum, in declaration order.
    pub declared_variants: Vec<String>,
    /// Variants observed as the current state at least once, sorted.
    pub entered_variants: Vec<String>,
    /// Declared variants never observed, sorted (or declaration order).
    pub never_entered: Vec<String>,
}

/// Playtest report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlaytestReport {
    pub schema_version: u32,
    pub status: crate::enums::PlaytestStatus,
    /// Lower-precedence evidence-loss signal retained even when a higher
    /// outcome (Crash, ConfigRejected) wins precedence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inconclusive_reason: Option<String>,
    pub violations: Vec<ViolationEntry>,
    /// Advisory diagnostics: world-scale heuristics (runaway geometry,
    /// frozen world) and explorer coverage notes. They never gate the
    /// verdict and are kept separate from `violations` so a diagnostic
    /// can never look like a failing gate. Absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<ViolationEntry>,
    pub metrics: Metrics,
    pub frame_count: u64,
    pub tps: u64,
    pub simulated_duration_s: f64,
    pub wall_time_s: f64,
    pub error: Option<String>,
    pub action_log: Vec<ActionEntry>,
    /// Per-injected-press delivery trace (B1, roundtable v0.25,
    /// cheap tier): one entry per injected key/mouse-button press,
    /// resolved after translation on the injection frame against the
    /// harness-seeded `ButtonInput` channels. See [`InputTraceEntry`].
    ///
    /// `default`: reports written by pre-0.25 artifacts (an older
    /// installed game binary behind the battery) parse cleanly with
    /// an empty trace — absence means "not traced", never
    /// "all delivered".
    #[serde(default)]
    pub input_trace: Vec<InputTraceEntry>,
    /// Mode that produced this report.
    pub harness_mode: String,
    /// Provenance of the executed scenario: `"file"`, `"builtin_smoke"`, or
    /// `"builtin_battery"` (the zero-config battery literal). Absent for
    /// report stubs that never executed a sourced scenario.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scenario_source: Option<String>,
    /// Effective parameterization of a parameterized run (preset
    /// name, merged params with per-key layer provenance, applied
    /// bot overrides). Present ONLY when parameterization was
    /// actually involved — absence means "not parameterized",
    /// never "empty parameters" (this field remains additive, though
    /// the overall report schema is version 2 after the structured
    /// outcome-model change).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub effective_params: Option<crate::params::EffectiveParams>,
    /// Whether log capture was active for the producing process.
    /// `Some(false)` = another tracing subscriber won the write-once
    /// global default (typically DefaultPlugins' LogPlugin), so
    /// log_error/log_warn findings are under-reported. The run also
    /// carries a `log_capture_lost` violation and fails closed as
    /// Inconclusive (unless Crash wins precedence).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub log_capture_available: Option<bool>,
    /// Whether the log→tracing bridge (log crate → global tracing
    /// subscriber) was active for the producing process. `Some(false)`
    /// = another `log` crate logger owned the write-once slot, so
    /// `log`-crate events (bevy's B000x hierarchy validators,
    /// wgpu/naga, any log-crate user) are invisible to
    /// log_error/log_warn even though `log_capture_available` may be
    /// `true`. Distinguishes the compound-lost case from
    /// subscriber-loss alone; false also fails closed as Inconclusive.
    /// Absent on stubs and pre-field reports.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub log_bridge_available: Option<bool>,
    /// Number of capture events dropped during this run (buffer cap,
    /// lock contention, suppression drops). Sticky: any non-zero value
    /// means evidence was lost and a log/panic-gated run becomes
    /// `Inconclusive`. Absent means zero.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub capture_lost: u32,
    /// The deterministic schedule shuffle seed actually applied to
    /// this single run (`schedule_shuffle_seed` scenario knob), if
    /// any. Absent = canonical schedule order (no shuffle).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub schedule_shuffle_seed: Option<u64>,
    /// The settle prelude's outcome (issue #299, `settle_assets: true`):
    /// whether it ran, how it ended (quiet / timeout / failed), how
    /// many unrecorded zero-delta updates it consumed, the effective
    /// wall-clock deadline, and whether completion was signaled by the
    /// game's readiness hook. `None` = no settle phase (non-settle
    /// scenarios and crash stubs); additive field — older v2 reports
    /// deserialize with None.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub settle: Option<SettleOutcome>,
    /// Per-frame broadened state digests (opt-in via `record_digest: true`).
    /// Covers entity/archetype counts, Transform/UiTransform translations,
    /// and reflected game resources. Skipped when empty to keep reports
    /// compact for runs that didn't record.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub state_digest: Vec<crate::digest::StateDigest>,
    /// Per-sample progress-liveness series (frame, whole-surface hash,
    /// churn, channel count) recorded when the scenario's
    /// liveness.progress mode is not `off`. Evidence behind every
    /// progress verdict; comparable across runs.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub progress_samples: Vec<ProgressSample>,
    /// Per-invariant pass-side evidence (passing-invariant trace): one
    /// compact object per PASSING resource_check/stagnant_resource
    /// invariant — observed extrema, the margin frame, frames
    /// matched, and eventually/stagnant timing. The pass-side mirror
    /// of the violations list: a comfortable `ge 0` and a
    /// deadline-met-at-frame-299 previously left NO trace on a
    /// passing report. Constant size (no per-frame arrays), default
    /// one entry per passing invariant. Skipped when empty (runs
    /// without resource-tier invariants); additive field — older v2
    /// readers deserialize it as empty.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub held_invariants: Vec<crate::held::HeldInvariant>,
    /// Fulfilled authored captures (the walkthrough duty): one entry per
    /// capture that landed, ordered by the REQUESTED (settled)
    /// frame — the sort key the scenario determines; the landed
    /// frame is a per-entry field, never the sort order (a GPU-slow
    /// run may land captures out of request order, and ordering
    /// must not vary with it). Absent (empty) on capture-less
    /// runs — the additive-field doctrine; absence means "no
    /// captures authored or none landed", which the run's
    /// violations (if any) distinguish. Capture digests are
    /// INFORMATIONAL ONLY (never verdict input; see
    /// [`ReportCapture`]). Pre-0.30 v2 reports deserialize with an
    /// empty list.
    ///
    /// Attested rows: each entry carries its honest persistence
    /// outcome (`status`), image dimensions, PNG file name, and
    /// — when the run recorded them — the state digest at the
    /// capture's requested frame; see [`ReportCapture`] for the
    /// full attestation contract.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub captures: Vec<ReportCapture>,
    /// Explore auto-captures ISSUED this run (the informational
    /// twin of the landed rows): every shot the new-place hook
    /// enqueued under the `explore_captures` cap. A shot whose
    /// readback races the run end produces NO row and NO finding
    /// (auto shots are evidence, never duty) — this count is the
    /// disclosure that makes the loss visible: landed rows with
    /// `tag: "explore_<k>"` plus this number reconstruct the
    /// whole story (`issued - landed` = lost to the runway).
    /// Absent (None) = the knob was off; `Some(k)` = k issued.
    /// Additive-field doctrine: pre-field reports read as None.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub explore_captures_issued: Option<u32>,
    /// Build profile of the GAME binary that produced this report.
    /// In-process and takeover runs alike stamp the reporting
    /// process's own `cfg!(debug_assertions)` — the report-writing
    /// code lives in the game's binary in both modes, so this is
    /// the game's profile, not the harness library's (cfg-gated
    /// code makes dev-profile behavior differ from release).
    /// Additive, default `None` (absent on stubs and pre-field
    /// reports).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub game_build_profile: Option<crate::discovery::surface::BuildProfile>,
    /// Leafwing declared bindings read from the game's `InputMap`s
    /// during this run (`input-readers` feature; `None` when the
    /// feature is off or the game spawns no Leafwing state).
    /// Additive honesty field: lets a report consumer distinguish
    /// "nothing declared" from "reader not compiled in".
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub lw_declared: Vec<crate::discovery::lw::LwDeclaration>,
    /// Leafwing intent-tap statistics accumulated across this run
    /// (`input-readers` feature). Same additive contract as
    /// [`Self::lw_declared`].
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub lw_tap_stats: Vec<crate::discovery::lw::LwTapStats>,
    /// Leafwing reconcile of [`Self::lw_declared`] against
    /// [`Self::lw_tap_stats`] (`input-readers` feature): declared entries
    /// graded `Declared` / `ManagerPipelineOk`, plus `declared_but_dead`
    /// alarms for proven-dead wiring and `context_unverified` notes.
    /// `None` when the game has no Leafwing state or the feature is off.
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lw_reconciled: Option<crate::discovery::lw::ReconciledLw>,
    /// BEI declared bindings (context, action) rows read from the
    /// game's BSN graph during this run (`input-readers` feature;
    /// skipped when the game spawns no BEI state). Same additive
    /// honesty contract as [`Self::lw_declared`].
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub bei_declared: Vec<crate::discovery::bei::BeiDeclaration>,
    /// BEI intent-tap statistics accumulated across this run
    /// (`input-readers` feature). Same additive contract.
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub bei_run_stats: Vec<crate::discovery::bei::BeiRunStat>,
    /// BEI reconcile: `DeclaredButDead` alarms and note grades per
    /// the locked memo (§3.3). `None` when the game has no BEI
    /// state or the feature is off.
    #[cfg(feature = "input-readers")]
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub bei_findings: Option<Vec<crate::discovery::bei::BeiFinding>>,
    /// What the game did during the run, observed generically: state
    /// schedules that ran (and those that never did) and game
    /// resources that changed. `None` on crash stubs and pre-field
    /// reports. See [`crate::discovery::StateTrace`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub state_trace: Option<crate::discovery::state_trace::StateTrace>,
    /// Whether the battery made OS-seeded randomness deterministic for
    /// this run, and how or why not (e.g. "intercepted getrandom()
    /// (LD_PRELOAD), seed 42" / "not intercepted: n/a: host is macos (LD_PRELOAD interception is Linux-only)"). Stamped
    /// by the battery parent; `None` for in-process runs (the process
    /// already started, so nothing could be intercepted) and old reports.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub randomness: Option<String>,
    /// Effective bot seed(s) for this battery run after applying the
    /// documented precedence (seed_override > external
    /// bot_overrides.seed > scenario/builtin seed). Stamped by the
    /// battery parent; omitted on in-process/pre-field reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effective_seeds: Vec<u64>,
    /// Stable path of this battery run's full JSON report artifact, when
    /// the parent persisted one. Omitted when summary output is opted
    /// out or the write failed; the summary never points at a missing
    /// path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_report_path: Option<String>,
    /// Place archive summary (`BotType::Explorer` runs only): coarse place
    /// signatures seen and how many have a first-reaching action sequence
    /// archived. `None` for non-explorer runs.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub archive: Option<ArchiveSummary>,
    /// Explorer v2 per-run input coverage: places reached and the
    /// candidates seen/tried/reacted/never-tried, broken down by
    /// evidence tier. `None` for non-explorer runs (additive field,
    /// skipped when absent so other reports stay byte-identical).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub coverage: Option<CoverageSummary>,
    /// Learned novelty policy statistics (`bot.policy = "learned"`
    /// explorer runs only): distinct policy states seen/visited, updates,
    /// candidates tried, table size and eviction count. `None` for the
    /// default scheduler policy and non-explorer runs (additive field,
    /// skipped when absent so scheduler reports stay byte-identical).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub learned: Option<crate::input::learned::LearnedSummary>,
    /// Load-time capability census rows captured during
    /// `run_scenario` startup, before bot/oracle registration
    /// (present whenever
    /// [`crate::driver::run_scenario`] executed). Additive
    /// default-`None` field: absent on crash stubs and pre-field
    /// reports; older reports without the field deserialize as
    /// `None`, so consumers must treat absence as "no census",
    /// never "empty census".
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub capability_census: Option<crate::discovery::census::CapabilityCensus>,
    /// Declared UI/interactable surface: captured after the first
    /// simulated frame and RE-CAPTURED periodically (fixed tick
    /// interval, ~twice a second) so mid-run surfaces (menus,
    /// dialogs) join it; the field carries the LATEST snapshot plus
    /// bounded delta notes (`takeover` feature; `None` when the
    /// feature is off or the run ended before capture). Same
    /// additive-honesty contract as
    /// [`Self::capability_census`]: absence never means "no UI".
    /// See [`crate::discovery::UiSurfaceResult`].
    #[cfg(feature = "takeover")]
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ui_surface: Option<crate::discovery::ui_surface::UiSurfaceResult>,
    /// Measured entity-to-pixel projection: every interactive-
    /// world entity (Sprite/Text2d/Mesh2d/Mesh3d carrier) with
    /// its screen-space center and AABB rect in PHYSICAL pixels
    /// of the chosen camera (`takeover` feature; `None` when
    /// the feature is off or the run ended before capture).
    /// Informational only: no verdict derives from it; absence
    /// never means "no entities". Entities without a resolvable
    /// camera carry null geometry with a disclosed note.
    /// See [`crate::discovery::EntitiesOnScreenDump`].
    #[cfg(feature = "takeover")]
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entities_on_screen: Option<crate::discovery::entities_on_screen::EntitiesOnScreenDump>,
    /// Top-level finding summary (anti-false-confidence): the counts
    /// a report skimmer reads first, joined over the report's own
    /// rows instead of leaving the reader to reconstruct them from
    /// `violations` (gating vs informational vs warn-only) and
    /// `held_invariants` (the near-miss aggregates). Absent on
    /// crash stubs and pre-field reports; additive — older readers
    /// deserialize it as `None`, never as zero, so absence means
    /// "not summarized", not "nothing happened".
    ///
    /// The near-miss row is the skim guard the soak doctrine owes
    /// every passing run: a Pass with `discarded_subsoak_episodes:
    /// 3, span_vs_soak: 0.8` says "three transient episodes came
    /// within 80% of failing this run" — a far cry from "nothing
    /// happened".
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub finding_summary: Option<FindingSummary>,
    /// Escalation context the run's verdict was computed under —
    /// the scenario's `strict_warnings` /
    /// `liveness.progress.require_surface` knobs, stamped at report
    /// assembly (inside [`Self::compute_finding_summary`], the
    /// single choke-point that already receives both flags) so
    /// parent-side consumers — the battery's golden-verdict APIs
    /// — classify entries under EXACTLY the context the child's
    /// verdict used, never a drifted approximation.
    ///
    /// `default` follows the additive-field doctrine
    /// ([`Self::input_trace`]): reports written by pre-field
    /// artifacts (an older installed game binary behind the
    /// battery) parse as non-escalated — the correct semantics,
    /// since those runs' verdicts were computed without
    /// escalation.
    #[serde(default)]
    pub escalation_context: EscalationContext,
    /// The scenario's `name` as the run loaded it (after parameter
    /// substitution, game presets included): the scenario key of the
    /// issue fingerprints, so parent-side consumers (the seed sweep)
    /// key findings exactly as the child would.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario_name: Option<String>,
    /// Whether the scenario declared itself a required journey. Required
    /// journeys bypass the issue gate entirely (open/muted issues can
    /// never turn a failure into a pass).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required_journey: bool,
    /// Issue-DB adjudication block (memo `.local/design-issue-db.md`
    /// v3.1): per-violation issue matches (`NewOrRegressed` gate),
    /// the issue_gate counts, hygiene notes (orphans, load
    /// drops), the mint witness, and the issues-file path the
    /// gate resolved. Absent when the run had no issues file and
    /// minted nothing — parity with today, byte-for-byte (the
    /// additive-field doctrine within schema_version 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_gate: Option<crate::issues::GateOutcome>,
    /// Mint witness — present on EVERY run with the mint env var
    /// set (even all-zero: an inherited `BEVY_PLAYTEST_UPDATE_ISSUES`
    /// can never mint invisibly), carrying minted/updated/refused
    /// counts. `None` on non-mint runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minted_issues: Option<crate::issues::MintedIssues>,
    /// The world-state seeding echo (design memo sec. 13.3): present
    /// on seeded runs ONLY (the additive-field doctrine — an unseeded
    /// report is byte-identical to pre-ensure reports minus this
    /// key; T-ENSURE-3 pins the subtraction). Entries echo in
    /// AUTHORED order with their resolved full type paths and the
    /// entity outcome (spawn: the new entity's index; patch: the
    /// nonzero patched count; resource: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ensured: Option<crate::state::EnsuredBlock>,
}

/// The `ensured` report block (design memo sec. 13.3): what a
/// seeded run echoes about its OWN seeding. `seed_frame` is
/// ALWAYS 1 in v1 (the T1 ruling — apply between frame 0 and
/// tick 1); entries echo in AUTHORED order; resolved paths are
/// FULL type paths (never authored short names); the entity
/// outcome discloses spawn indices (so post-run tooling can
/// re-find the seeded entity) and patch counts (collision
/// disclosure — multiple entities sharing a Name all got
/// patched). Resources carry no entity ref (`entity: null`).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnsuredBlock {
    /// The frame the entries applied at: always 1 in v1.
    pub seed_frame: u64,
    /// One echo per ensure entry, authored order.
    pub entries: Vec<EnsuredEntryEcho>,
}

/// One entry's echo.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnsuredEntryEcho {
    /// The entry's authored stable key.
    pub name: String,
    /// Full type paths of every resolved component/resource, in
    /// authored (map-key) order.
    pub resolved: Vec<String>,
    /// The entity outcome: `{"Spawned": index}` for spawn
    /// entries, `{"PatchedCount": n}` for patch entries (n > 0
    /// — zero rejects the run), `null` for resource entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<EnsuredEntityRef>,
}

/// The entity outcome vocabulary.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub enum EnsuredEntityRef {
    /// The spawned entity's INDEX (generation-packed refs are
    /// report-fragile across entity recycling: the index is what
    /// the scenario author can re-find post-run).
    Spawned(u64),
    /// How many entities matched the exact-Name select and were
    /// ALL patched (collision disclosure).
    PatchedCount(u64),
}

/// Near-miss rows cap: worst-first, bounded — a report is a skim
/// surface, not a log (held_invariants keeps the per-invariant
/// detail).
const NEAR_MISS_ROW_CAP: usize = 8;

/// The escalation context a run's verdict was computed under: the
/// scenario's `strict_warnings` (generic "everything you report, I
/// mean it" — escalates `log_warn` and `frozen_world_idle` from
/// informational to gating) and `liveness.progress.require_surface`
/// (progress-specific — opts a scenario into the progress oracle's
/// findings). The demoted progress advisories
/// (`stalled_progress_advisory`, `progress_surface_empty`) are
/// escalatable by NO knob. Stamped on the report at assembly
/// (inside [`PlaytestReport::compute_finding_summary`], the single
/// choke-point that already receives both flags) so parent-side
/// consumers — the battery's golden-verdict APIs — can classify
/// entries under EXACTLY the context the child's verdict used,
/// never a drifted approximation.
///
/// `default` follows the additive-field doctrine (`input_trace`,
/// state.rs): reports written by pre-field artifacts (an older
/// installed game binary behind the battery) parse as
/// non-escalated — the correct semantics, since those runs'
/// verdicts were computed without escalation.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EscalationContext {
    /// The scenario's `strict_warnings` knob, verbatim.
    pub strict_warnings: bool,
    /// The scenario's `liveness.progress.require_surface` knob,
    /// verbatim.
    pub require_surface: bool,
    /// The scenario's `prelude_errors_gate` knob (default true; omitted
    /// from JSON when true to preserve older report bytes).
    #[serde(
        default = "default_prelude_errors_gate",
        skip_serializing_if = "is_true"
    )]
    pub prelude_errors_gate: bool,
}

fn default_prelude_errors_gate() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl Default for EscalationContext {
    fn default() -> Self {
        Self {
            strict_warnings: false,
            require_surface: false,
            prelude_errors_gate: true,
        }
    }
}

/// Summary of the explorer v2 place archive: coarse place signatures
/// observed during the run and how many were archived with their
/// first-reaching action sequence.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveSummary {
    /// Distinct place signatures observed.
    pub places_seen: usize,
    /// Places whose first-reaching action sequence was archived.
    pub places_archived: usize,
    /// Places not archived because their sequence exceeded the cap.
    pub dropped_too_long: usize,
    /// Places explored from at least once (an action was emitted while
    /// standing there).
    #[serde(default)]
    pub places_explored: usize,
    /// Replay episodes started (landed + abandoned).
    #[serde(default)]
    pub replays_attempted: usize,
    /// Replay episodes whose place signature matched and which resumed
    /// live exploration from there.
    #[serde(default)]
    pub replays_landed: usize,
    /// Replay episodes abandoned on timeout; never retried.
    #[serde(default)]
    pub replays_abandoned: usize,
    /// Replay episodes that landed via DynamicWorld snapshot restore
    /// (opt-in `snapshot_replay`; provenance distinct from input replay).
    #[cfg(feature = "snapshot")]
    #[serde(default, skip_serializing_if = "is_zero")]
    pub replays_snapshot_used: usize,
    /// Opt-in snapshot replays that fell back to input replay because the
    /// world was not reflect-complete or restore verification failed.
    #[cfg(feature = "snapshot")]
    #[serde(default, skip_serializing_if = "is_zero")]
    pub replays_snapshot_fallback: usize,
}

#[cfg(feature = "snapshot")]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The top-level finding-summary block: per-verdict-class entry
/// counts plus the near-miss aggregates over passing episode-tier
/// invariants. Constant size. `warn_only` counts entries the run
/// did NOT gate on under the SAME escalation context the verdict
/// used (`strict_warnings` escalates
/// `log_warn`/`frozen_world_idle` — see
/// [`crate::driver::is_violation_informational_public`]); they are
/// DISTINCT from `gating` because a skim that merges them inflates
/// confidence in exactly the wrong direction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FindingSummary {
    /// Entries whose rule gated the run status under the run's
    /// escalation context. Zero on a Pass report by construction
    /// (a gating entry would have flipped the status); on a
    /// Fail/Crash report these are the findings that failed it.
    pub gating: u64,
    /// Entries the run did NOT gate on: informational notes and
    /// warn-only escalated findings (`log_warn` etc.). Reported, never
    /// gating THIS run.
    pub warn_only: u64,
    /// Per-episode-invariant near-miss rows for PASSING invariants
    /// that observed at least one discarded sub-soak episode — the
    /// "how close did this pass come to failing" story. Sorted by
    /// ratio descending (worst first), capped at 8 rows.
    pub near_misses: Vec<NearMissRow>,
}

/// One near-miss row: a passing episode-tier invariant that
/// discarded at least one sub-soak episode, with the worst
/// discarded episode's span against the invariant's authored soak.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NearMissRow {
    /// The invariant's authored name (joined from the held trace).
    pub invariant: String,
    /// The rule's report name (joined from the held trace).
    pub rule: String,
    /// Sub-soak episodes the soak judgment discarded as transient
    /// for this invariant over the whole run (a passing run by
    /// definition discarded every episode it saw).
    pub discarded_subsoak_episodes: u64,
    /// The worst discarded episode's driver-unit span.
    pub worst_span: f64,
    /// The frame the worst discarded episode started at.
    pub worst_span_frame: u64,
    /// The authored soak (`window_s`) the worst episode fell short
    /// of, in the same driver units as `worst_span` (the authored
    /// f32 widened to the span's f64; seconds only for the
    /// frame-clock driver default).
    pub soak: f64,
    /// `worst_span / soak`, guaranteed < 1 by the pass-side soak
    /// judgment (an at-or-above-window episode soaks and fails the
    /// run, so it can never reach a passing held row). 0.0 when
    /// the soak is 0 or non-finite (defensive only — a non-finite
    /// span soaks and never reaches a held row either).
    pub span_vs_soak: f64,
}

/// One authored capture as it appears in the report: the tag, the
/// requested (authored trigger) frame, the frame the capture
/// actually LANDED (async readback settles late — the manifest
/// records both, and the difference is evidence), and the
/// informational pixel digest (phash_4b). Digests NEVER join the
/// pass/fail verdict (verdict-isolation doctrine): they exist so
/// reruns can compare artifacts structurally, and their absence
/// never means a capture did not happen.
///
/// ATTESTATION fields (additive within schema_version 2):
/// `status`, `width`, `height`, `png_file_name`,
/// `digest_absent_reason`, `state_digest_at_frame` — a capture
/// row is now self-describing evidence: what happened
/// (`status`), where the PNG is (`outdir` + `png_file_name`),
/// what the pixels hashed to (`digest`, with `width`/`height` to
/// interpret it), and — when the run recorded per-frame state
/// digests — the state hash AT the capture's requested frame
/// (`state_digest_at_frame`, welding visual and state evidence
/// to the same frame). A `digest: null` is honest only WITH a
/// named reason: `capture_failed` (no PNG persisted — the
/// run-allocated `status` says so) or
/// `digest_absent_reason: "unreadable_pixel_data"` on a
/// captured row whose readback bytes could not hash.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReportCapture {
    /// Scenario-unique tag (also the PNG filename stem).
    pub tag: String,
    /// Authored trigger frame (frame triggers: the authored
    /// `frame` + `settle_frames`; event/transition triggers: the
    /// frame the trigger fired plus any settle).
    pub requested_frame: u64,
    /// Frame the capture actually landed (readback completed).
    pub landed_frame: u64,
    /// Informational pixel digest (phash_4b) — never verdict
    /// input.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub digest: Option<u64>,
    /// The authored caption, carried verbatim to the manifest.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub caption: Option<String>,
    /// The run-indexed directory this run's captures were
    /// persisted to (`<root>/<scenario>/<n>/`; run-exclusive
    /// allocation at run start — reruns never touch each
    /// other's files). `None` until the engine persists, or
    /// when a report predates persistence entirely.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub outdir: Option<String>,
    /// Honest outcome of this capture's persistence attempt:
    /// `"captured"` (the PNG persisted) or `"capture_failed"`
    /// (the capture LANDED but its evidence could not persist —
    /// PNG write failure or outdir allocation failure; the
    /// finding rides `violations` as `capture_unfulfilled`, the
    /// row stays as the attested record). Absent on pre-
    /// attestation reports: the only status those rows could
    /// have had is `"captured"` (a failure emitted no row at
    /// all), so absence reads as captured per the established
    /// additive-field convention — never a guess about a
    /// different outcome.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub status: Option<String>,
    /// Captured image width in pixels (needed to interpret the
    /// digest — phash_4b's 8x8 cells scale with the resolution —
    /// and to sanity-check manifests). Present on every
    /// post-attestation row of a LANDED capture, persisted or
    /// not (the pixels existed even when the PNG could not be
    /// written).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub width: Option<u32>,
    /// Captured image height in pixels (see `width`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub height: Option<u32>,
    /// The persisted PNG's file name (`<tag>_<requested_frame>`
    /// ".png") — with `outdir` this locates the evidence file
    /// UNAMBIGUOUSLY (multi-fire occurrences disambiguate by
    /// requested frame in the name; deriving the name from
    /// `tag`+`requested_frame` would silently drift if the
    /// naming rule ever changes). Absent when no PNG persisted.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub png_file_name: Option<String>,
    /// Why a `"captured"` row still carries `digest: null`:
    /// `"unreadable_pixel_data"` (the readback's pixel bytes
    /// were empty or short — phash_4b refuses degenerate input
    /// rather than guessing). A `digest: null` NEVER appears
    /// without a named reason somewhere on the row.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub digest_absent_reason: Option<String>,
    /// The run's broadened state digest
    /// (`record_digest: true`) AT this capture's requested
    /// frame — welding the VISUAL evidence (the PNG and its
    /// phash) to the STATE evidence at the same frame. Absent
    /// when the run did not record digests, or no digest was
    /// recorded at exactly the requested frame.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub state_digest_at_frame: Option<u64>,
}

impl PlaytestReport {
    pub fn crashed_empty() -> Self {
        Self {
            schema_version: 2,
            status: crate::enums::PlaytestStatus::Crash {
                phase: "unknown".to_string(),
                message: None,
                location: None,
            },
            inconclusive_reason: None,
            violations: vec![],
            diagnostics: vec![],
            metrics: Default::default(),
            frame_count: 0,
            wall_time_s: 0.0,
            tps: 0,
            simulated_duration_s: 0.0,
            error: None,
            action_log: vec![],
            input_trace: vec![],
            harness_mode: "in_process".to_string(),
            scenario_source: None,
            effective_params: None,
            log_capture_available: None,
            log_bridge_available: None,
            capture_lost: 0,
            schedule_shuffle_seed: None,
            // Crashed-before-reporting stub: no settle phase ever ran.
            settle: None,
            // Crashed-before-reporting stub: no game run ever
            // completed, so no profile is claimable.
            game_build_profile: None,
            state_digest: vec![],
            progress_samples: vec![],
            held_invariants: vec![],
            // Crashed-before-reporting stub: no shots were issued.
            explore_captures_issued: None,
            captures: vec![],
            #[cfg(feature = "input-readers")]
            lw_declared: vec![],
            #[cfg(feature = "input-readers")]
            lw_tap_stats: vec![],
            #[cfg(feature = "input-readers")]
            lw_reconciled: None,
            #[cfg(feature = "input-readers")]
            bei_declared: vec![],
            #[cfg(feature = "input-readers")]
            bei_run_stats: vec![],
            #[cfg(feature = "input-readers")]
            bei_findings: None,
            state_trace: None,
            randomness: None,
            effective_seeds: vec![],
            battery_report_path: None,
            archive: None,
            coverage: None,
            learned: None,
            // Crash stub: the run never reached the census attach
            // point, so no census exists.
            capability_census: None,
            // Crash stub: the run never reached the capture-after-
            // first-frame point, so no UI surface exists.
            #[cfg(feature = "takeover")]
            ui_surface: None,
            // Crash stub: same boundary — no entity-pixel dump was
            // captured, and absence never means "empty world".
            #[cfg(feature = "takeover")]
            entities_on_screen: None,
            // Crash stub: the run never produced a summarizable
            // finding set; absence never means "clean".
            finding_summary: None,
            escalation_context: EscalationContext::default(),
            scenario_name: None,
            required_journey: false,
            // Crash stub: no issues file was consulted, nothing
            // was minted (a crash run mints nothing, by design).
            issue_gate: None,
            minted_issues: None,
            ensured: None,
        }
    }

    /// The issue-DB adjudication block the gate attached to the
    /// run's violations (machine-readable report face of the
    /// NewOrRegressed gate). Counts: (new, reopened, known_open,
    /// known_muted); `None` when the run never consulted an issue
    /// file (parity with pre-gate reports).
    pub fn issue_gate_counts(&self) -> Option<(u64, u64, u64, u64)> {
        self.issue_gate.as_ref().and_then(|g| {
            g.counts
                .as_ref()
                .map(|c| (c.new, c.reopened, c.known_open, c.known_muted))
        })
    }

    /// Whether the run surfaced issue-DB hygiene notes (orphan
    /// entries, load drops) — the twins' assertion seam.
    pub fn hygiene_notes_orphans(&self) -> bool {
        self.issue_gate
            .as_ref()
            .is_some_and(|g| !g.notes.is_empty())
    }

    /// Whether an issues file was present but DROPPED loudly
    /// (unreadable/invalid) — the safe failure direction:
    /// everything gates NEW, the report says why.
    pub fn issues_file_dropped_loudly(&self) -> bool {
        self.issue_gate
            .as_ref()
            .is_some_and(|g| g.notes.iter().any(|n| n.to_lowercase().contains("dropped")))
    }

    /// The mint witness block, serialized on the report of every
    /// mint run (present even when nothing was minted — an
    /// inherited env var can never mint invisibly). `None` on
    /// non-mint runs.
    pub fn minted_issues_block(&self) -> Option<serde_json::Value> {
        self.minted_issues
            .as_ref()
            .and_then(|m| serde_json::to_value(m).ok())
    }

    /// Human-readable last input observed in the report's own logs:
    /// the last action_log entry, else the last input_trace press, else
    /// None (honest placeholder handled by callers).
    pub fn last_input_text(&self) -> Option<String> {
        if let Some(a) = self.action_log.last() {
            let details = a
                .details
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default();
            return Some(format!(
                "{} {} @ frame {}{}",
                a.source, a.action, a.frame, details
            ));
        }
        self.input_trace.last().map(|t| {
            let status = match t.status {
                InputDeliveryStatus::Delivered => "delivered",
                InputDeliveryStatus::Undelivered => "undelivered",
                InputDeliveryStatus::Unresolved => "unresolved",
            };
            format!("{} {} @ frame {} ({status})", t.kind, t.code, t.frame)
        })
    }

    /// Sorted, deduplicated list of violation rule names — for
    /// `assert_eq!(report.violation_rules(), &["frozen_world"])` style
    /// assertions in fixture tests.
    pub fn violation_rules(&self) -> Vec<&str> {
        let mut rules: Vec<&str> = self.violations.iter().map(|v| v.rule.as_str()).collect();
        rules.sort_unstable();
        rules.dedup();
        rules
    }

    /// Build the top-level [`Self::finding_summary`] from the
    /// report's own rows and the scenario's escalation context —
    /// run once at report assembly. The counts join `violations`
    /// against the SAME contextual classifier the run verdict used
    /// (`strict_warnings` escalates `log_warn` and
    /// `frozen_world_idle` — see
    /// [`crate::driver::is_violation_informational_public`]), so the
    /// summary's verdict-class split can never disagree with the
    /// status line. The near-miss rows join `held_invariants` for
    /// passing episode-tier invariants that saw at least one
    /// discarded sub-soak episode. Pure function of the report's
    /// own rows plus the escalation flags — no other data, so the
    /// summary can never drift from the rows it summarizes.
    pub fn compute_finding_summary(&mut self, strict_warnings: bool, require_surface: bool) {
        self.compute_finding_summary_with_prelude_gate(strict_warnings, require_surface, true)
    }

    /// Compute the finding summary using the scenario's prelude-ERROR
    /// gating choice.
    pub fn compute_finding_summary_with_prelude_gate(
        &mut self,
        strict_warnings: bool,
        require_surface: bool,
        prelude_errors_gate: bool,
    ) {
        let mut gating = 0u64;
        let mut warn_only = 0u64;
        for v in &self.violations {
            if v.suppressed_by.is_some()
                || crate::driver::is_violation_informational_public(
                    v.rule.as_str(),
                    v.phase.as_deref(),
                    strict_warnings,
                    require_surface,
                    prelude_errors_gate,
                )
            {
                warn_only += 1;
            } else {
                gating += 1;
            }
        }
        let mut near_misses: Vec<NearMissRow> = Vec::new();
        for h in &self.held_invariants {
            // Episode-tier held entries carry the near-miss fields;
            // anything else (flat tiers) has nothing
            // to summarize here.
            let (Some(episodes), Some((worst_span, worst_span_frame)), Some(soak)) = (
                h.episodes_observed,
                h.worst_episode_span.zip(h.worst_episode_frame),
                h.window_s,
            ) else {
                continue;
            };
            if episodes == 0 {
                continue;
            }
            let ratio = if soak.is_finite() && soak > 0.0 {
                worst_span / (soak as f64)
            } else {
                0.0
            };
            near_misses.push(NearMissRow {
                invariant: h.name.clone(),
                rule: h.rule.clone(),
                discarded_subsoak_episodes: episodes,
                worst_span,
                worst_span_frame,
                soak: soak as f64,
                span_vs_soak: ratio,
            });
        }
        // Worst first: the invariant that came closest to failing
        // leads the list; ties keep insertion order (stable sort).
        near_misses.sort_by(|a, b| {
            b.span_vs_soak
                .partial_cmp(&a.span_vs_soak)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        near_misses.truncate(NEAR_MISS_ROW_CAP);
        // Stamp the escalation context THE SUMMARY CLASSIFIED UNDER,
        // at the same single choke-point, so parent-side consumers
        // (the battery's golden-verdict APIs) replicate the child's
        // verdict classification exactly — never a drifted
        // approximation (the stamp and the warn_only/gating split
        // come from the same two flags in the same call).
        self.escalation_context = EscalationContext {
            strict_warnings,
            require_surface,
            prelude_errors_gate,
        };
        self.finding_summary = Some(FindingSummary {
            gating,
            warn_only,
            near_misses,
        });
    }

    /// Sorted, deduplicated list of `(rule, target)` pairs — for
    /// assertions like `assert!(report.has_violation("frozen_world", "world"))`.
    pub fn violation_pairs(&self) -> Vec<(&str, &str)> {
        let mut pairs: Vec<(&str, &str)> = self
            .violations
            .iter()
            .map(|v| (v.rule.as_str(), v.target.as_str()))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// True if the report contains at least one violation with this
    /// exact `(rule, target)` pair.
    pub fn has_violation(&self, rule: &str, target: &str) -> bool {
        self.violations
            .iter()
            .any(|v| v.rule == rule && v.target == target)
    }

    /// Sorted, deduplicated list of diagnostic rule names.
    pub fn diagnostic_rules(&self) -> Vec<&str> {
        let mut rules: Vec<&str> = self.diagnostics.iter().map(|v| v.rule.as_str()).collect();
        rules.sort_unstable();
        rules.dedup();
        rules
    }

    /// True if the report contains at least one diagnostic with this
    /// exact `(rule, target)` pair.
    pub fn has_diagnostic(&self, rule: &str, target: &str) -> bool {
        self.diagnostics
            .iter()
            .any(|v| v.rule == rule && v.target == target)
    }

    pub fn scenario_error(msg: &str) -> Self {
        let mut rep = Self::crashed_empty();
        rep.error = Some(msg.to_string());
        rep.violations = vec![ViolationEntry {
            rule: crate::rules::Rule::ScenarioError.into(),
            target: "scenario".to_string(),
            first_frame: 0,
            last_frame: 0,
            count: 1,
            detail: msg.to_string(),
            last_detail: msg.to_string(),
            meta: None,
            phase: None,
            // The gate never consulted an issue file here (this is
            // the pre-run rejection path — there is no finding to
            // adjudicate yet).
            issue: None,
            suppressed_by: None,
        }];
        // A scenario_error IS the gating finding of its report; the
        // escalation flags never apply to it, so the honest summary
        // is computable here without further context.
        rep.compute_finding_summary(false, false);
        rep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_debug_targets_collapse_to_stable_fingerprints() {
        // The global nodes_in_bounds/finite_transforms oracles report
        // targets in Bevy's Entity debug format "{index}v{generation}"
        // (e.g. `3v1`). Indices and generations vary across seeds, so
        // the RAW target would fragment one bug into N fingerprints.
        let t = |target: &str| canonical_target("nodes_in_bounds", target);
        assert_eq!(t("3v1"), "entity", "entity debug target must collapse");
        assert_eq!(
            t("0v0"),
            t("123v2"),
            "one escaped-entity bug is ONE finding"
        );
        assert_eq!(t("4294967295v1"), "entity", "u32-sized index collapses");
        assert_eq!(t(" 3v1 "), "entity", "trim precedes the shape check");
        assert_eq!(t(" physics_joint "), "physics_joint");
        // Near-miss shapes never collapse.
        assert_eq!(t("v1"), "v1");
        assert_eq!(t("3v"), "3v");
        assert_eq!(t("3vX"), "3vX");
    }

    #[test]
    fn canonical_target_collapses_only_the_global_entity_oracles() {
        // Authored invariants may use free-form targets: one literally
        // NAMED like an entity debug string keeps its identity.
        assert_eq!(canonical_target("component_check", "3v1"), "3v1");
        assert_eq!(canonical_target("finite_transforms", "17v3"), "entity");
    }

    #[test]
    fn same_frame_findings_sort_by_rule_name() {
        let mut v = Violations::default();
        v.report(crate::rules::Rule::Panic, "world", "boom".into(), 5);
        v.report(crate::rules::Rule::LogError, "world", "err".into(), 5);
        let snapshot = v.snapshot();
        let names: Vec<&str> = snapshot.iter().map(|e| e.rule.name()).collect();
        // Alphabetical, as when rules were strings.
        assert_eq!(names, ["log_error", "panic"]);
    }

    #[test]
    fn unknown_rule_names_round_trip_instead_of_failing() {
        // A report from a newer build, or one with other cargo features.
        let json = r#"{"rule":"rule_from_the_future","target":"world","first_frame":1,
            "last_frame":2,"count":1,"detail":"d","last_detail":"d"}"#;
        let entry: ViolationEntry = serde_json::from_str(json).expect("still parses");
        assert_eq!(
            entry.rule,
            crate::rules::FindingRule::Unknown("rule_from_the_future".into())
        );
        assert_eq!(entry.rule.known(), None);
        let back = serde_json::to_value(&entry).expect("serializes");
        assert_eq!(back["rule"], "rule_from_the_future");
    }

    fn report_with(entries: &[(&str, &str)]) -> PlaytestReport {
        let mut rep = PlaytestReport::crashed_empty();
        rep.violations = entries
            .iter()
            .map(|&(rule, target)| ViolationEntry {
                rule: crate::rules::Rule::from_name(rule)
                    .expect("tests use real rule names")
                    .into(),
                target: target.to_string(),
                first_frame: 0,
                last_frame: 0,
                count: 1,
                detail: String::new(),
                last_detail: String::new(),
                meta: None,
                phase: None,
                issue: None,
                suppressed_by: None,
            })
            .collect();
        rep
    }

    #[test]
    fn violation_pairs_is_exact_no_silent_extras() {
        // A test asserting [("frozen_world", "world")] on a report that
        // ALSO contains another violation must FAIL — extras never pass
        // silently. Prove it by building both sides of the comparison.
        let rep = report_with(&[("frozen_world", "world"), ("log_error", "server")]);
        assert_ne!(rep.violation_pairs(), vec![("frozen_world", "world")]);
        assert_eq!(
            rep.violation_pairs(),
            vec![("frozen_world", "world"), ("log_error", "server")]
        );
    }

    #[test]
    fn violation_pairs_sorted_and_deduped() {
        let rep = report_with(&[
            ("frozen_world", "world"),
            ("panic", "game_system"),
            ("frozen_world", "world"),
        ]);
        assert_eq!(
            rep.violation_pairs(),
            vec![("frozen_world", "world"), ("panic", "game_system")]
        );
    }

    #[test]
    fn has_violation_matches_rule_and_target() {
        let rep = report_with(&[("frozen_world", "world")]);
        assert!(rep.has_violation("frozen_world", "world"));
        assert!(!rep.has_violation("frozen_world", "other_target"));
        assert!(!rep.has_violation("other_rule", "world"));
    }
}
