//! Order-fragility oracle: compares canonical Bevy schedule order with
//! deterministic `ScheduleBuildSettings::shuffle_seed` order(s).
//!
//! The check pins every source of nondeterminism it can: single-threaded
//! execution, seeded bots, simulated time, fresh App construction per
//! pass, and the broad canonical per-frame state digest. Under those
//! constraints a canonical-vs-shuffled divergence is evidence of a
//! system-ordering dependency (systems whose relative order is not
//! constrained by `before`/`after`/`.chain()`), not thread scheduling
//! or wall-clock noise.
//!
//! Findings are emitted under the informational `order_fragility` rule,
//! one per diverging seed with target `seed:<n>` and the first differing
//! digest frame + hashes in the detail. Promotion to gating is a future
//! evidence-gated harness event: the rule has no fail-power claim on
//! record yet.

use bevy_app::App;

use crate::enums::PlaytestStatus;
use crate::replay::{compare, Divergence};
use crate::rules::Rule;
use crate::scenario::{Scenario, ScenarioError};
use crate::state::{PlaytestReport, ViolationEntry};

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
    parts.push(
        "an unconstrained system order changes observable game state — \
         constraining the conflicting systems with before/after/.chain() \
         removes the dependency; comparison used single-threaded execution, \
         seeded bots and simulated time, so thread scheduling and wall clock \
         are excluded; informational initially (promotion to gating requires \
         validation on clean fixtures and planted order-dependency bugs)"
            .to_string(),
    );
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
) -> PlaytestReport {
    let crashed = report.status == PlaytestStatus::Crash;
    report.order_fragility_checked = Some(true);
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
/// informational `order_fragility` finding per diverging seed (and
/// `order_fragility_checked: Some(true)`). `build` must construct a
/// fresh, reconstruction-safe App on every call (same footgun as
/// [`crate::replay::run_scenario_verified`]).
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
    let mut findings = Vec::new();

    for seed in &config.seeds {
        let mut shuffled_scenario = canonical_scenario.clone();
        shuffled_scenario.schedule_shuffle_seed = Some(*seed);
        let mut shuffled_app = build();
        let shuffled_report = crate::driver::run_scenario(&mut shuffled_app, &shuffled_scenario)?;
        if canonical_status != PlaytestStatus::Crash {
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
    }

    let mut report = canonical_report;
    report.violations.extend(findings);
    Ok(finalize_order_report(report, scenario))
}
