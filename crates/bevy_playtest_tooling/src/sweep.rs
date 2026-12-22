//! Seed sweep: run one scenario across many seeds, group gating
//! findings across members, and report crashes or failures that
//! produced no grouped finding.
//!
//! # Reproducing a member
//!
//! The sweep drives each child through
//! [`bevy_playtest::battery::BatteryConfig::seed_override`], which the takeover
//! honors over `scenario.bot.seed` via `BEVY_PLAYTEST_SEED` and which
//! also seeds the deterministic OS randomness. Exact reproduction is
//! one battery run with the same binary, scenario and
//! `seed_override: Some(43)`: the battery applies the same
//! deterministic OS randomness (the explorer scans sources at runtime
//! in the child). `BEVY_PLAYTEST_SCENARIO=battery
//! BEVY_PLAYTEST_SEED=43 cargo run --features playtest --bin <game>`
//! is only an approximation: it skips the shim (real OS randomness;
//! the seed var alone is inert — the takeover needs its scenario to
//! take over at all).

use bevy_playtest::battery::__tooling::is_violation_informational_public;
use bevy_playtest::battery::{self, BatteryConfig, BatteryError, DEFAULT_TIMEOUT_SECS};
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::report::{canonical_target, PlaytestReport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Default seed set: 42 (the default-seed canonical case) plus four
/// spread samples. Deliberately small — the sweep is a CI-budget
/// feature.
pub const DEFAULT_SWEEP_SEEDS: [u64; 5] = [42, 43, 99, 1234, 2718];

/// Upper bound on parallel members. Each member is a full battery
/// subprocess with its own render context; above this, CI hosts
/// thrash.
pub const MAX_PARALLEL: usize = 8;

// ---------------------------------------------------------------------------
// Sweep configuration and report
// ---------------------------------------------------------------------------

/// Sweep configuration. NOT `Default` — `binary` has no sensible
/// default (same contract as [`BatteryConfig`]). Builder methods
/// consume and return `Self` for `#[test]` ergonomics.
#[derive(Debug, Clone)]
pub struct SweepConfig {
    /// Feature-enabled game binary (`env!("CARGO_BIN_EXE_<game>")`).
    pub binary: String,
    /// Scenario path or [`battery::BUILTIN_BATTERY`].
    pub scenario: String,
    /// Seeds to run; empty uses [`DEFAULT_SWEEP_SEEDS`].
    pub seeds: Vec<u64>,
    /// Worker count for parallel members (clamped to 1..=[MAX_PARALLEL]).
    pub parallel: usize,
    /// Per-member wall-clock timeout (seconds).
    pub timeout_secs: u64,
}

impl SweepConfig {
    /// Builtin battery, default seeds, default parallelism (4).
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            scenario: battery::BUILTIN_BATTERY.to_string(),
            seeds: DEFAULT_SWEEP_SEEDS.to_vec(),
            parallel: 4,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }

    pub fn scenario(mut self, scenario: impl Into<String>) -> Self {
        self.scenario = scenario.into();
        self
    }

    pub fn seeds(mut self, seeds: Vec<u64>) -> Self {
        self.seeds = seeds;
        self
    }

    pub fn parallel(mut self, parallel: usize) -> Self {
        self.parallel = parallel;
        self
    }

    /// Seeds the sweep actually runs: the defaults when none are
    /// authored, else the authored list SORTED ascending — members
    /// (and the serialized report) are seed-ordered regardless of
    /// authored order, and the first contributor of a finding
    /// carries the lowest-seed detail.
    fn effective_seeds(&self) -> Vec<u64> {
        if self.seeds.is_empty() {
            DEFAULT_SWEEP_SEEDS.to_vec()
        } else {
            let mut seeds = self.seeds.clone();
            seeds.sort_unstable();
            seeds.dedup();
            seeds
        }
    }
}

/// One member run's serialized outcome.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepMember {
    pub seed: u64,
    /// Final report status on a completed run (`Pass` / `GameFailure` /
    /// `Crash` / `ConfigRejected` / `Inconclusive`),
    /// or an infrastructure-error message (spawn/timeout/no-report —
    /// infrastructure failures produce no finding; they fail the
    /// sweep outright, like they fail a single battery run).
    pub status: Result<String, String>,
}

/// A blocking finding aggregated across seeds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepFinding {
    pub rule: String,
    /// Canonical target ([`canonical_target`]).
    pub target: String,
    /// Seeds that produced this finding (ascending).
    pub seeds: Vec<u64>,
    /// Lowest-seed member's finding detail (canonical repro anchor).
    pub detail: String,
}

/// Sweep classification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepVerdict {
    /// No blocking findings, crashes or unexplained failures on any seed.
    Clean,
    /// At least one finding, crash, or member failure without a
    /// grouped finding. This is the blocking verdict.
    Findings,
}

/// Result of a sweep.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepReport {
    /// Member outcomes, seed-ascending.
    pub members: Vec<SweepMember>,
    /// Blocking findings aggregated by rule and canonical target.
    pub findings: Vec<SweepFinding>,
    /// Seeds whose run FAILED yet produced no gating violation —
    /// typically an escalated informational rule, an infrastructure
    /// rule, or a vacuity finding. These always gate.
    pub failed_without_finding: Vec<u64>,
    /// Seeds whose run CRASHED. Crashes always gate.
    pub crashed_seeds: Vec<u64>,
    /// Sweep classification.
    pub verdict: SweepVerdict,
}

impl SweepReport {
    /// Human-readable summary for a failing `#[test]` panic.
    pub fn summary(&self, config: &SweepConfig) -> String {
        let mut s = String::from("seed sweep findings:\n");
        for m in &self.members {
            match &m.status {
                Ok(status) => s.push_str(&format!("  seed {}: {status}\n", m.seed)),
                Err(e) => s.push_str(&format!("  seed {}: INFRASTRUCTURE ERROR: {e}\n", m.seed)),
            }
        }
        for f in &self.findings {
            s.push_str(&format!(
                "  finding [{}:{}] on seeds {:?}\n    {}\n",
                f.rule, f.target, f.seeds, f.detail
            ));
        }
        if !self.crashed_seeds.is_empty() {
            s.push_str(&format!(
                "  crashed seeds {:?}: a crashed run certifies nothing and always gates\n",
                self.crashed_seeds
            ));
        }
        if !self.failed_without_finding.is_empty() {
            s.push_str(&format!(
                "  seeds {:?} failed with NO gating finding — a vacuity or infrastructure finding, \
                 or an escalated informational rule; fix the game or the scenario\n",
                self.failed_without_finding
            ));
        }
        match &self.verdict {
            SweepVerdict::Findings => s.push_str("  gate: findings\n"),
            SweepVerdict::Clean => s.push_str("  gate: clean\n"),
        }
        // Exact reproduction goes through the battery (same
        // deterministic OS randomness); the env-var command is the
        // quick approximation (without the shim).
        s.push_str(
            "  reproduce a member exactly: battery::run_with_config with seed_override: Some(<seed>) \
             and the same binary and scenario\n",
        );
        s.push_str(&format!(
            "  approximate by hand (real OS randomness): \
             BEVY_PLAYTEST_SCENARIO={scenario} BEVY_PLAYTEST_SEED=<seed> {bin}\n",
            scenario = config.scenario,
            // Works for both shapes: a bare game binary name
            // ("cargo run --bin <name>") and an absolute path (the
            // test-built CARGO_BIN_EXE_* form — run the path
            // directly; it is already built).
            bin = if std::path::Path::new(&config.binary).exists() {
                config.binary.clone()
            } else {
                format!("cargo run --features playtest --bin {}", config.binary)
            }
        ));
        s
    }
}

// ---------------------------------------------------------------------------
// Sweep execution
// ---------------------------------------------------------------------------

/// Bounded parallel map: run `f(0..n)` on `workers` scoped threads,
/// returning outcomes in INDEX order (completion order is irrelevant
/// — indices define the report's member order, and the slots write
/// one index each, so the `Mutex` never contends). Workers claim
/// indices via a shared atomic counter.
fn run_pool<T: Send>(n: usize, workers: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let slots: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(n) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= n {
                    break;
                }
                *slots[i].lock().unwrap() = Some(f(i));
            });
        }
    });
    slots
        .into_iter()
        .map(|s| {
            s.into_inner()
                .expect("pool slot filled")
                .expect("worker set slot")
        })
        .collect()
}

/// One member's complete outcome: the lean serialized member plus
/// the full report when the run completed (needed for finding
/// aggregation; dropped from the serialized [`SweepReport`]).
struct MemberOutcome {
    member: SweepMember,
    report: Option<PlaytestReport>,
}

/// Run one sweep member (a full battery run with a seed override).
fn run_member(config: &SweepConfig, seed: u64) -> MemberOutcome {
    let result = battery::run_with_config(&BatteryConfig {
        binary: config.binary.clone(),
        scenario: config.scenario.clone(),
        timeout_secs: config.timeout_secs,
        seed_override: Some(seed),
        // Sweep members parameterize via ENV_PARAMS by hand today;
        // a SweepConfig params axis can follow demand.
        params_override: None,
    });
    match result {
        Ok(report) => MemberOutcome {
            member: SweepMember {
                seed,
                status: Ok(report.status.to_string()),
            },
            report: Some(report),
        },
        Err(e) => MemberOutcome {
            member: SweepMember {
                seed,
                status: Err(e.to_string()),
            },
            report: None,
        },
    }
}

/// The escalation knobs the members' children ran with, from the first
/// report the driver finished.
fn member_scenario<'a>(reports: impl Iterator<Item = &'a PlaytestReport>) -> ScenarioFlags {
    reports
        .into_iter()
        .find(|r| r.finding_summary.is_some())
        .map(|r| ScenarioFlags {
            strict_warnings: r.escalation_context.strict_warnings,
            require_surface: r.escalation_context.require_surface,
            prelude_errors_gate: r.escalation_context.prelude_errors_gate,
        })
        .unwrap_or_default()
}

/// Contextual escalation knobs the child applied when deciding
/// which violations gate (see `driver::is_violation_informational`),
/// as a member report recorded them.
#[derive(Clone)]
struct ScenarioFlags {
    strict_warnings: bool,
    require_surface: bool,
    prelude_errors_gate: bool,
}

impl Default for ScenarioFlags {
    fn default() -> Self {
        Self {
            strict_warnings: false,
            require_surface: false,
            prelude_errors_gate: true,
        }
    }
}

/// Recover the typed [`PlaytestStatus`] from the member's stringified
/// status (children report `pass` / `game_failure` / `crash` /
/// `config_rejected` / `inconclusive`; unknown strings are treated as
/// failures, never passes).
fn typed_status(status: &Result<String, String>) -> Option<PlaytestStatus> {
    status.as_ref().ok().and_then(|s| match s.as_str() {
        "pass" => Some(PlaytestStatus::Pass),
        "game_failure" => Some(PlaytestStatus::GameFailure {
            first_unmet: None,
            tick: None,
            observed: None,
            last_input: None,
        }),
        "crash" => Some(PlaytestStatus::Crash {
            phase: "unknown".into(),
            message: None,
            location: None,
        }),
        "config_rejected" => Some(PlaytestStatus::ConfigRejected { errors: vec![] }),
        "inconclusive" => Some(PlaytestStatus::Inconclusive {
            reason: String::new(),
        }),
        _ => None,
    })
}

/// Run the sweep: bounded worker pool over seeds (completion order
/// never defines member order — `seeds` order does), each member a
/// full battery subprocess inheriting temp-dir isolation, env
/// stripping and RAII cleanup from [`battery::run_with_config`].
/// Blocks until every member settles (member timeouts enforce the
/// bound; workers cannot hang past them).
pub fn run_sweep(config: &SweepConfig) -> Result<SweepReport, BatteryError> {
    let seeds = config.effective_seeds();
    let parallel = config.parallel.clamp(1, MAX_PARALLEL);
    let outcomes: Vec<MemberOutcome> =
        run_pool(seeds.len(), parallel, |i| run_member(config, seeds[i]));

    // Infrastructure failures fail the sweep outright: a member that
    // could not run says nothing about the game — same contract as a
    // single battery run. Findings aggregate only from completed
    // members.
    let mut infra: Vec<String> = Vec::new();
    for o in &outcomes {
        if let Err(e) = &o.member.status {
            infra.push(format!("seed {}: {e}", o.member.seed));
        }
    }
    if !infra.is_empty() {
        return Err(BatteryError::Sweep(format!(
            "sweep member infrastructure failure(s): [{}]",
            infra.join("; ")
        )));
    }

    // The child's gating is CONTEXTUAL — `is_violation_informational`
    // escalates `log_warn` under `strict_warnings` and honors the
    // scenario's prelude-ERROR phase choice. Both come from what a
    // member's child actually ran (its report), never from re-loading
    // the scenario here: game-registered presets and parameter
    // substitution only exist in the child.
    let flags = member_scenario(outcomes.iter().filter_map(|o| o.report.as_ref()));

    // Aggregate blocking findings by rule and canonical target.
    // Members iterate seed-ascending (`effective_seeds` sorts), so
    // the FIRST report contributing a finding carries the lowest-seed
    // detail.
    let mut by_key: BTreeMap<(String, String), SweepFinding> = BTreeMap::new();
    for o in &outcomes {
        let report = o.report.as_ref().expect("infra handled above");
        for v in &report.violations {
            if is_violation_informational_public(
                v.rule.as_str(),
                v.phase.as_deref(),
                flags.strict_warnings,
                flags.require_surface,
                flags.prelude_errors_gate,
            ) {
                continue;
            }
            let rule = v.rule.name().to_string();
            let target = canonical_target(v.rule.as_str(), &v.target);
            by_key
                .entry((rule.clone(), target.clone()))
                .and_modify(|f| {
                    if !f.seeds.contains(&o.member.seed) {
                        f.seeds.push(o.member.seed);
                    }
                })
                .or_insert_with(|| SweepFinding {
                    rule,
                    target,
                    seeds: vec![o.member.seed],
                    detail: v.detail.clone(),
                });
        }
    }
    let mut findings: Vec<SweepFinding> = by_key.into_values().collect();
    for f in &mut findings {
        f.seeds.sort_unstable();
    }

    let mut failed_without_finding: Vec<u64> = Vec::new();
    let mut crashed: Vec<u64> = Vec::new();
    for o in &outcomes {
        let status = typed_status(&o.member.status).expect("infra handled above");
        if status.is_crash() {
            crashed.push(o.member.seed);
        } else if !status.is_pass() {
            let has_finding = o.report.as_ref().is_some_and(|r| {
                r.violations.iter().any(|v| {
                    !is_violation_informational_public(
                        v.rule.as_str(),
                        v.phase.as_deref(),
                        flags.strict_warnings,
                        flags.require_surface,
                        flags.prelude_errors_gate,
                    )
                })
            });
            if !has_finding {
                failed_without_finding.push(o.member.seed);
            }
        }
    }
    let verdict = if findings.is_empty() && crashed.is_empty() && failed_without_finding.is_empty()
    {
        SweepVerdict::Clean
    } else {
        SweepVerdict::Findings
    };

    Ok(SweepReport {
        members: outcomes.into_iter().map(|o| o.member).collect(),
        findings,
        failed_without_finding,
        crashed_seeds: crashed,
        verdict,
    })
}

/// Gate entry point for `#[test]` bodies: run the sweep and panic on
/// any finding, crashed member, or failed member without a finding.
pub fn run_sweep_and_gate(config: &SweepConfig) -> SweepReport {
    let report = match run_sweep(config) {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    };
    match &report.verdict {
        SweepVerdict::Findings => panic!("{}", report.summary(config)),
        SweepVerdict::Clean => report,
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_scenario_reads_escalation_from_a_finished_report() {
        let stub = PlaytestReport::crashed_empty();
        let mut crashed = PlaytestReport::crashed_empty();
        crashed.finding_summary = Some(bevy_playtest::report::FindingSummary {
            gating: 0,
            warn_only: 0,
            near_misses: Vec::new(),
        });
        crashed.escalation_context.strict_warnings = true;
        let flags = member_scenario([&stub, &crashed].into_iter());
        assert!(flags.strict_warnings);
        assert!(!member_scenario([&stub].into_iter()).strict_warnings);
    }

    #[test]
    fn effective_seeds_defaults_when_empty() {
        let cfg = SweepConfig::new("unused-binary").seeds(Vec::new());
        assert_eq!(cfg.effective_seeds(), DEFAULT_SWEEP_SEEDS.to_vec());
        let cfg = SweepConfig::new("unused-binary").seeds(vec![7]);
        assert_eq!(cfg.effective_seeds(), vec![7]);
        // Authored order is normalized: members are seed-ascending
        // (serialized report order and lowest-seed detail carrier)
        // regardless of how the author listed them. Duplicates are
        // collapsed — the same seed twice is one member, not a
        // doubled finding seed-list.
        let cfg = SweepConfig::new("unused-binary").seeds(vec![99, 43, 7, 43]);
        assert_eq!(cfg.effective_seeds(), vec![7, 43, 99]);
    }

    #[test]
    fn run_pool_preserves_index_order() {
        // Completion order != index order: simulate staggered work and
        // check outcomes land at their own indices.
        let out = run_pool(8, 4, |i| {
            // Reverse-stagger: later indices finish first.
            std::thread::sleep(std::time::Duration::from_millis((8 - i) as u64));
            i * 10
        });
        assert_eq!(out, vec![0, 10, 20, 30, 40, 50, 60, 70]);
    }
}
