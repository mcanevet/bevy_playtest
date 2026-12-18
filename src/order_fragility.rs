//! Order-fragility oracle: compares canonical Bevy schedule order with
//! deterministic `ScheduleBuildSettings::shuffle_seed` order(s).
//!
//! The check pins the sources of nondeterminism it can: single-threaded
//! execution, seeded bots, simulated engine time, fresh App construction
//! per pass, and the broad canonical per-frame state digest. It also runs
//! a same-order canonical control pass first: if repeating canonical
//! order diverges, the check reports an informational
//! `order_fragility_inconclusive` disclosure and withholds per-seed
//! `order_fragility` findings instead of falsely blaming system order for
//! game-owned RNG, direct wall-clock reads, or shared process-global state.
//!
//! Game-owned OS randomness and direct wall-clock/SystemTime reads are NOT
//! universally intercepted in-process (the battery's deterministic OS
//! randomness shim is the only available interception and only when it is
//! preloaded); the control pass and finding detail are honest about that
//! limit. Findings are informational and never gate: one per diverging
//! seed under `order_fragility`, or one `order_fragility_inconclusive`
//! disclosure when the control pass itself diverged.

use bevy_app::App;

use crate::enums::PlaytestStatus;
use crate::replay::{compare, Divergence};
use crate::rules::Rule;
use crate::scenario::{Scenario, ScenarioError};
use crate::state::{PlaytestReport, ViolationEntry};

const ENV_DETRNG_SEED: &str = "BEVY_PLAYTEST_DETRNG_SEED";

fn randomness_pinning_note() -> &'static str {
    if std::env::var_os(ENV_DETRNG_SEED).is_some() {
        "deterministic OS-randomness shim env is present for this process"
    } else {
        "no deterministic OS-randomness shim detected; game-owned RNG or direct wall-clock/SystemTime reads are not intercepted"
    }
}

/// Disclosure emitted instead of per-seed findings when the same-order
/// canonical control pass diverges: hidden nondeterminism is present even
/// with schedule order unchanged, so order_fragility cannot honestly
/// attribute divergence to system order.
pub(crate) fn order_fragility_inconclusive_violation(
    digest: Option<&Divergence>,
    status_canonical: PlaytestStatus,
    status_control: PlaytestStatus,
) -> ViolationEntry {
    let mut parts = vec![
        "order-fragility check is inconclusive: repeating the canonical          schedule order against a fresh App diverged"
            .to_string(),
    ];
    if let Some(div) = digest {
        parts.push(format!(
            "at state-digest frame {}: canonical {:#018x} vs canonical-repeat {:#018x}",
            div.frame, div.pass_a_hash, div.pass_b_hash
        ));
    }
    if status_canonical != status_control {
        parts.push(format!(
            "pass statuses differ ({status_canonical:?} canonical vs              {status_control:?} canonical-repeat)"
        ));
    }
    parts.push(format!(
        "hidden nondeterminism is present even with schedule order unchanged          (game-owned unseeded RNG, direct wall-clock/SystemTime reads, or          shared process-global state); per-seed order_fragility findings are          withheld rather than falsely accusing system order; {}; this check          is informational initially and seed findings are only emitted when          the same-order control matches",
        randomness_pinning_note()
    ));
    let first_frame = digest.map(|d| d.frame).unwrap_or(0);
    let detail = parts.join("; ");
    ViolationEntry {
        rule: Rule::OrderFragilityInconclusive.into(),
        target: "run".to_string(),
        first_frame,
        last_frame: first_frame,
        count: 1,
        last_detail: detail.clone(),
        detail,
        meta: None,
        issue: None,
    }
}

/// One order-fragility finding for `seed`, or `None` when the canonical
/// and shuffled passes agree in both digest series and status.
pub(crate) fn order_fragility_violation(
    seed: u64,
    digest: Option<&Divergence>,
    status_canonical: PlaytestStatus,
    status_shuffled: PlaytestStatus,
) -> Option<ViolationEntry> {
    let status_differs = status_canonical != status_shuffled;
    if digest.is_none() && !status_differs {
        return None;
    }
    let mut parts = vec![format!(
        "canonical schedule order and shuffle_seed {seed} diverge"
    )];
    if let Some(div) = digest {
        parts.push(format!(
            "at state-digest frame {}: canonical {:#018x} vs shuffled {:#018x}",
            div.frame, div.pass_a_hash, div.pass_b_hash
        ));
    }
    if status_differs {
        parts.push(format!(
            "pass statuses differ ({status_canonical:?} canonical vs \
             {status_shuffled:?} shuffled)"
        ));
    }
    parts.push(format!(
        "an unconstrained system order changes observable game state — \
         constraining the conflicting systems with before/after/.chain() \
         removes the dependency; comparison used single-threaded execution, \
         seeded bots and simulated engine time (engine thread scheduling and \
         harness time pinned), but game-owned randomness and direct \
         wall-clock/SystemTime reads are not universally intercepted ({}) \
         and a same-order canonical control pass matched, so no hidden \
         nondeterminism was observed there; informational initially \
         (promotion to gating requires validation on clean fixtures and \
         planted order-dependency bugs)",
        randomness_pinning_note()
    ));
    let first_frame = digest.map(|d| d.frame).unwrap_or(0);
    let detail = parts.join("; ");
    Some(ViolationEntry {
        rule: Rule::OrderFragility.into(),
        target: format!("seed:{seed}"),
        first_frame,
        last_frame: first_frame,
        count: 1,
        last_detail: detail.clone(),
        detail,
        meta: None,
        issue: None,
    })
}

/// Serialized payload written by a takeover shuffled-order child:
/// the pass status plus its broadened per-frame digest series.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OrderPassSeries {
    pub status: PlaytestStatus,
    pub digests: Vec<crate::digest::StateDigest>,
}

/// Recompute verdict and finding summary after order-fragility findings
/// were appended to the canonical report, and stamp the attestation.
pub(crate) fn finalize_order_report(
    mut report: PlaytestReport,
    scenario: &Scenario,
    compared_every_seed: bool,
) -> PlaytestReport {
    let crashed = report.status == PlaytestStatus::Crash;
    report.order_fragility_checked = Some(compared_every_seed && !crashed);
    report.status = crate::verdict::verdict(
        crashed,
        &report.violations,
        crate::verdict::Escalation::of(scenario),
        report.issue_gate.as_ref(),
    );
    report.compute_finding_summary(
        scenario.strict_warnings,
        scenario.liveness.progress.require_surface,
    );
    report
}

/// Run the scenario once in canonical schedule order and once per
/// configured shuffle seed against freshly built Apps, comparing their
/// per-frame broadened state-digest series.
///
/// The returned report is the canonical pass's report with one
/// informational `order_fragility` finding per diverging seed after a
/// same-order canonical control pass matches. `order_fragility_checked`
/// is `Some(true)` only when the canonical pass did not crash, the control
/// matched, and every configured seed was compared; a canonical crash or
/// divergent control pass stamps `Some(false)` (and the control divergence
/// emits one `order_fragility_inconclusive` disclosure). `build` must
/// construct a fresh, reconstruction-safe App on every call (same footgun
/// as [`crate::replay::run_scenario_verified`]).
pub fn run_scenario_order_checked(
    build: impl Fn() -> App,
    scenario: &Scenario,
) -> Result<PlaytestReport, ScenarioError> {
    crate::scenario::validate_scenario(scenario)?;
    let Some(config) = scenario.order_fragility.clone() else {
        return Err(ScenarioError::Rejected(
            "run_scenario_order_checked requires scenario.order_fragility".into(),
        ));
    };

    let mut canonical_scenario = scenario.clone();
    canonical_scenario.order_fragility = None;
    canonical_scenario.schedule_shuffle_seed = None;
    canonical_scenario.verify_replay = false;
    canonical_scenario.record_digest = true;

    let mut canonical_app = build();
    let canonical_report = crate::driver::run_scenario(&mut canonical_app, &canonical_scenario)?;
    let canonical_digest = canonical_report.state_digest.clone();
    let canonical_status = canonical_report.status;
    if canonical_status == PlaytestStatus::Crash {
        return Ok(finalize_order_report(canonical_report, scenario, false));
    }

    // False-accusation guard: repeat the SAME canonical order in a fresh
    // App. If that diverges, hidden nondeterminism (game RNG, direct wall
    // clock, shared globals) is present even without schedule order
    // changing, so per-seed findings would be dishonest; disclose
    // inconclusive and skip pointless seed runs.
    let mut control_app = build();
    let control_report = crate::driver::run_scenario(&mut control_app, &canonical_scenario)?;
    let control_divergence = compare(&canonical_digest, &control_report.state_digest).err();
    if control_divergence.is_some() || control_report.status != canonical_status {
        let finding = order_fragility_inconclusive_violation(
            control_divergence.as_ref(),
            canonical_status,
            control_report.status,
        );
        let mut report = canonical_report;
        report.violations.push(finding);
        return Ok(finalize_order_report(report, scenario, false));
    }

    let mut findings = Vec::new();
    for seed in &config.seeds {
        let mut shuffled_scenario = canonical_scenario.clone();
        shuffled_scenario.schedule_shuffle_seed = Some(*seed);
        let mut shuffled_app = build();
        let shuffled_report = crate::driver::run_scenario(&mut shuffled_app, &shuffled_scenario)?;
        let digest = compare(&canonical_digest, &shuffled_report.state_digest).err();
        if let Some(finding) = order_fragility_violation(
            *seed,
            digest.as_ref(),
            canonical_status,
            shuffled_report.status,
        ) {
            findings.push(finding);
        }
    }

    let mut report = canonical_report;
    report.violations.extend(findings);
    Ok(finalize_order_report(report, scenario, true))
}
