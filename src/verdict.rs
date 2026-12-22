//! The run's outcome, decided in one place from its signals.
//!
//! A report's status used to be set in several places as findings were
//! added. It is now a pure function of the run's outcome: whether the
//! config was rejected, the game crashed, required evidence was lost,
//! the findings, how the scenario escalates informational rules, and
//! (when an issues file was consulted) the issue gate's classification.
//! Precedence is
//! `ConfigRejected > Crash > Inconclusive > GameFailure > Pass`:
//! no lower signal can turn a higher one into a green outcome.

use crate::enums::PlaytestStatus;
use crate::issues::{GateOutcome, IssueStatus};
use crate::state::ViolationEntry;

/// The scenario knobs that turn informational rules into gating ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Escalation {
    /// `strict_warnings`: `log_warn` gates. World-scale heuristics are
    /// diagnostics and never escalate.
    pub strict_warnings: bool,
    /// `liveness.progress.require_surface`: opts a scenario into the
    /// progress oracle's findings (never escalates them to gating —
    /// the demoted progress rules are warn-only by construction).
    pub require_surface: bool,
    /// `prelude_errors_gate`: whether prelude-phase ERROR logs gate
    /// (default true).
    pub prelude_errors_gate: bool,
}

impl Default for Escalation {
    fn default() -> Self {
        Self {
            strict_warnings: false,
            require_surface: false,
            prelude_errors_gate: true,
        }
    }
}

impl Escalation {
    /// The escalation a scenario declares.
    pub fn of(scenario: &crate::scenario::Scenario) -> Self {
        Escalation {
            strict_warnings: scenario.strict_warnings,
            require_surface: scenario.liveness.progress.require_surface,
            prelude_errors_gate: scenario.prelude_errors_gate,
        }
    }

    /// Whether a finding under `rule` fails the run (unknown rules do).
    pub fn gates(self, finding: &ViolationEntry) -> bool {
        !crate::driver::is_violation_informational_public(
            finding.rule.as_str(),
            finding.phase.as_deref(),
            self.strict_warnings,
            self.require_surface,
            self.prelude_errors_gate,
        )
    }
}

/// Non-finding outcome signals collected while a run executes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutcomeInputs {
    /// Config rejection errors, if any (highest precedence).
    pub config_rejected: Vec<String>,
    /// Whether the run loop crashed.
    pub crashed: bool,
    /// Crash phase (`setup`, `prelude`, `run`, `finalize`); defaults to
    /// `run` when absent.
    pub crash_phase: Option<String>,
    pub crash_message: Option<String>,
    pub crash_location: Option<String>,
    /// Lower-precedence evidence-loss / missing-setup signal.
    pub inconclusive: Option<String>,
    /// Current tick used when a failure has no finding frame.
    pub tick: u64,
    /// Last emitted input, rendered for the report/stderr summary.
    pub last_input: Option<String>,
}

/// The selected outcome plus any lower-precedence loss signal that must
/// still be reported when a higher precedence outcome wins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub status: PlaytestStatus,
    pub inconclusive_reason: Option<String>,
}

/// Decide a run's outcome with the C2 precedence.
pub fn classify(
    inputs: &OutcomeInputs,
    findings: &[ViolationEntry],
    escalation: Escalation,
    gate: Option<&GateOutcome>,
) -> Verdict {
    let inconclusive_reason = inputs.inconclusive.clone();
    if !inputs.config_rejected.is_empty() {
        return Verdict {
            status: PlaytestStatus::ConfigRejected {
                errors: inputs.config_rejected.clone(),
            },
            inconclusive_reason,
        };
    }
    if inputs.crashed {
        let panic_detail = findings
            .iter()
            .find(|v| v.rule == "panic")
            .map(|v| v.detail.clone());
        return Verdict {
            status: PlaytestStatus::Crash {
                phase: inputs
                    .crash_phase
                    .clone()
                    .unwrap_or_else(|| "run".to_string()),
                message: inputs.crash_message.clone().or(panic_detail),
                location: inputs.crash_location.clone(),
            },
            inconclusive_reason,
        };
    }
    if let Some(reason) = inputs.inconclusive.as_ref() {
        return Verdict {
            status: PlaytestStatus::Inconclusive {
                reason: reason.clone(),
            },
            inconclusive_reason: Some(reason.clone()),
        };
    }

    let gating: Vec<&ViolationEntry> = findings
        .iter()
        .filter(|f| escalation.gates(f) && f.suppressed_by.is_none())
        .collect();
    let mut fail = !gating.is_empty();
    if let Some(gate) = gate {
        if gate
            .counts
            .as_ref()
            .is_some_and(|c| c.new > 0 || c.reopened > 0)
        {
            fail = true;
        } else {
            let all_known = gating.iter().all(|f| {
                f.issue.as_ref().is_some_and(|m| {
                    m.status == IssueStatus::Open || m.status == IssueStatus::Muted
                })
            });
            if fail && all_known {
                fail = false;
            }
        }
    }
    if !fail {
        return Verdict {
            status: PlaytestStatus::Pass,
            inconclusive_reason,
        };
    }
    let first = gating.first().copied().or_else(|| findings.first());
    let (first_unmet, tick, observed) = match first {
        Some(f) => (
            Some(format!("{} @ {}", f.rule, f.target)),
            Some(f.first_frame),
            Some(if f.detail.is_empty() {
                f.last_detail.clone()
            } else {
                f.detail.clone()
            }),
        ),
        None => (None, Some(inputs.tick), None),
    };
    Verdict {
        status: PlaytestStatus::GameFailure {
            first_unmet,
            tick,
            observed,
            last_input: inputs.last_input.clone(),
        },
        inconclusive_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::PlaytestStatus;
    use crate::issues::{IssueGateCounts, IssueMatch};
    use crate::rules::{FindingRule, Rule};

    fn finding(rule: Rule) -> ViolationEntry {
        ViolationEntry {
            rule: rule.into(),
            target: "world".into(),
            detail: "observed detail".into(),
            last_detail: "observed detail".into(),
            ..Default::default()
        }
    }

    fn known(mut f: ViolationEntry, status: IssueStatus) -> ViolationEntry {
        f.issue = Some(IssueMatch {
            id: "i-1".into(),
            status,
            muted_reason: None,
        });
        f
    }

    fn gate(new: u64, reopened: u64) -> GateOutcome {
        GateOutcome {
            counts: Some(IssueGateCounts {
                new,
                reopened,
                known_open: 0,
                known_muted: 0,
            }),
            ..Default::default()
        }
    }

    const PLAIN: Escalation = Escalation {
        strict_warnings: false,
        require_surface: false,
        prelude_errors_gate: true,
    };

    fn run(findings: &[ViolationEntry]) -> Verdict {
        classify(&OutcomeInputs::default(), findings, PLAIN, None)
    }

    #[test]
    fn pass_and_game_failure_are_reachable() {
        assert!(run(&[]).status.is_pass());
        let failure = run(&[finding(Rule::NodesInBounds)]).status;
        assert!(failure.is_game_failure(), "{failure:?}");
        match failure {
            PlaytestStatus::GameFailure {
                first_unmet,
                observed,
                ..
            } => {
                assert!(first_unmet.unwrap().contains("nodes_in_bounds"));
                assert_eq!(observed.as_deref(), Some("observed detail"));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn gating_findings_fail_informational_ones_do_not() {
        assert!(run(&[finding(Rule::LogWarn)]).status.is_pass());
        assert!(run(&[finding(Rule::LogError)]).status.is_game_failure());
        assert!(run(&[finding(Rule::FrozenWorld)]).status.is_pass());
        let unknown = [ViolationEntry {
            rule: FindingRule::Unknown("rule_from_the_future".into()),
            ..Default::default()
        }];
        assert!(run(&unknown).status.is_game_failure());
    }

    #[test]
    fn escalation_turns_informational_rules_into_gating_ones() {
        let warn = [finding(Rule::LogWarn)];
        let strict = Escalation {
            strict_warnings: true,
            ..PLAIN
        };
        assert!(classify(&OutcomeInputs::default(), &warn, strict, None)
            .status
            .is_game_failure());
        let empty_surface = [finding(Rule::ProgressSurfaceEmpty)];
        assert!(run(&empty_surface).status.is_pass());
        let require = Escalation {
            require_surface: true,
            ..PLAIN
        };
        assert!(
            classify(&OutcomeInputs::default(), &empty_surface, require, None)
                .status
                .is_pass()
        );
        let advisory = [finding(Rule::StalledProgressAdvisory)];
        assert!(classify(&OutcomeInputs::default(), &advisory, strict, None)
            .status
            .is_pass());
    }

    #[test]
    fn issue_gate_fails_new_findings_and_passes_known_ones() {
        let frozen = finding(Rule::LogError);
        let g = gate(1, 0);
        assert!(classify(
            &OutcomeInputs::default(),
            std::slice::from_ref(&frozen),
            PLAIN,
            Some(&g)
        )
        .status
        .is_game_failure());
        let g = gate(0, 0);
        assert!(classify(
            &OutcomeInputs::default(),
            std::slice::from_ref(&frozen),
            PLAIN,
            Some(&g)
        )
        .status
        .is_game_failure());
        let frozen_open = [known(finding(Rule::LogError), IssueStatus::Open)];
        let g = gate(0, 0);
        assert!(
            classify(&OutcomeInputs::default(), &frozen_open, PLAIN, Some(&g))
                .status
                .is_pass()
        );
        let frozen_muted = [known(finding(Rule::LogError), IssueStatus::Muted)];
        let g = gate(0, 0);
        assert!(
            classify(&OutcomeInputs::default(), &frozen_muted, PLAIN, Some(&g))
                .status
                .is_pass()
        );
        let frozen_resolved = [known(finding(Rule::LogError), IssueStatus::Resolved)];
        let g = gate(0, 0);
        assert!(
            classify(&OutcomeInputs::default(), &frozen_resolved, PLAIN, Some(&g))
                .status
                .is_game_failure()
        );
    }

    #[test]
    fn outcome_precedence_keeps_higher_signals_and_reports_loss() {
        let inputs = OutcomeInputs {
            config_rejected: vec!["bad config".into()],
            crashed: true,
            crash_message: Some("boom".into()),
            inconclusive: Some("evidence lost".into()),
            ..Default::default()
        };
        let v = classify(&inputs, &[finding(Rule::NodesInBounds)], PLAIN, None);
        assert!(v.status.is_config_rejected(), "{:?}", v.status);
        assert_eq!(v.inconclusive_reason.as_deref(), Some("evidence lost"));

        let inputs = OutcomeInputs {
            crashed: true,
            crash_message: Some("boom".into()),
            inconclusive: Some("evidence lost".into()),
            ..Default::default()
        };
        let v = classify(&inputs, &[finding(Rule::NodesInBounds)], PLAIN, None);
        assert!(v.status.is_crash(), "{:?}", v.status);
        assert_eq!(v.inconclusive_reason.as_deref(), Some("evidence lost"));

        let inputs = OutcomeInputs {
            inconclusive: Some("missing readiness".into()),
            ..Default::default()
        };
        let v = classify(&inputs, &[finding(Rule::NodesInBounds)], PLAIN, None);
        assert!(v.status.is_inconclusive(), "{:?}", v.status);
        assert_eq!(v.inconclusive_reason.as_deref(), Some("missing readiness"));
        let known = [known(finding(Rule::LogError), IssueStatus::Open)];
        let g = gate(0, 0);
        let v = classify(&inputs, &known, PLAIN, Some(&g));
        assert!(
            v.status.is_inconclusive(),
            "gate cannot green loss: {:?}",
            v.status
        );

        let inputs = OutcomeInputs {
            last_input: Some("scripted key W @ frame 3".into()),
            tick: 9,
            ..Default::default()
        };
        let v = classify(&inputs, &[finding(Rule::NodesInBounds)], PLAIN, None);
        assert!(v.status.is_game_failure(), "{:?}", v.status);
        match v.status {
            PlaytestStatus::GameFailure {
                tick, last_input, ..
            } => {
                assert_eq!(tick, Some(0));
                assert_eq!(last_input.as_deref(), Some("scripted key W @ frame 3"));
            }
            _ => unreachable!(),
        }
        assert!(classify(&inputs, &[], PLAIN, None).status.is_pass());
    }
}
