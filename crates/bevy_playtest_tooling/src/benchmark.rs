//! Oracle benchmark harness: run planted-bug variants of fixture games
//! and score the built-in oracles' recall, latency and false alarms.
//!
//! The manifest (`benchmark/bugs/<fixture>.json`) lists variants and
//! where their source patches live. Patches are applied by CI to the
//! freshly generated fixture tree (see [`apply_patch`]); this module
//! runs the built-in battery (plus any fixture scenarios listed in the
//! manifest) per seed and combines the variant results into the
//! fixture report.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::evaluation::{evaluate, Check};
use bevy_playtest::battery::__tooling::run_with_duration;
use bevy_playtest::battery::{BatteryConfig, BUILTIN_BATTERY};
use bevy_playtest::report::Rule;

/// One planted-bug manifest (`benchmark/bugs/<fixture>.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BugManifest {
    pub fixture: String,
    /// Fixture crate directory relative to the repo root. Defaults to
    /// `fixtures/<fixture>` when omitted.
    #[serde(default)]
    pub manifest_dir: Option<String>,
    /// Additional authored scenarios to run alongside the built-in battery.
    #[serde(default)]
    pub scenarios: Vec<ScenarioRef>,
    pub bugs: Vec<PlantedBug>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScenarioRef {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlantedBug {
    pub id: String,
    pub description: String,
    /// Patch path relative to the repo root.
    pub patch: String,
    #[serde(default)]
    pub expected_rules: Vec<String>,
    /// State-trace expression deciding whether the buggy state was
    /// reached. `None` means reachable from run start.
    #[serde(default)]
    pub reach: Option<Check>,
}

impl BugManifest {
    pub fn manifest_dir(&self) -> String {
        self.manifest_dir
            .clone()
            .unwrap_or_else(|| format!("fixtures/{}", self.fixture))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RunFinding {
    pub rule: String,
    pub target: String,
    pub first_frame: u64,
    pub last_frame: u64,
    pub count: u64,
    pub detail: String,
    pub gating: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReachResult {
    pub satisfied: bool,
    pub frame: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SeedRun {
    pub seed: u64,
    pub scenario: String,
    pub status: String,
    pub wall_s: f64,
    pub violation_rules: Vec<String>,
    pub gating_rules: Vec<String>,
    pub informational_rules: Vec<String>,
    pub findings: Vec<RunFinding>,
    pub error: Option<String>,
    pub reach: Option<ReachResult>,
    /// Learned novelty policy statistics (`bot.policy = "learned"` explorer
    /// runs only), threaded through from the report so benchmark artifacts
    /// expose the full learned block per seed/scenario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learned: Option<bevy_playtest::report::LearnedSummary>,
}

/// Raw result of running one variant (clean or one planted bug) over
/// the seed list and scenarios. This is the artifact each CI matrix job
/// uploads; [`combine`] joins the variants of one fixture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VariantResult {
    pub fixture: String,
    pub variant: String,
    pub is_clean: bool,
    pub description: String,
    pub patch: Option<String>,
    pub expected_rules: Vec<String>,
    pub reach: Option<Check>,
    pub frames: u64,
    pub seeds: Vec<u64>,
    pub scenarios: Vec<String>,
    pub runs: Vec<SeedRun>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BugClassification {
    Caught,
    OracleGap,
    ExplorationGap,
    /// The bug was missed and its reach could not be decided from the
    /// state trace (manifest declared an honest `unmeasurable` reach).
    Indeterminate,
    /// Every seed run hit the battery's wall-clock kill switch: the
    /// planted bug slowed the game so much (e.g. a compounding entity
    /// leak) that the frame budget could not be simulated at all. A
    /// measurement failure, not evidence about catch/miss.
    Starved,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FindingRef {
    pub seed: u64,
    pub scenario: String,
    pub rule: String,
    pub target: String,
    pub frame: u64,
    pub detail: String,
    pub gating: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BugResult {
    pub id: String,
    pub description: String,
    pub patch: String,
    pub expected_rules: Vec<String>,
    pub reach: Option<Check>,
    pub runs: Vec<SeedRun>,
    /// Built-in oracle rules that caught this variant: only gating
    /// findings not already present on the matching clean-control run.
    pub caught_by_rules: Vec<String>,
    /// Authored scenario/invariant rules seen in this variant's runs.
    pub authored_rules: Vec<String>,
    pub caught: bool,
    pub caught_by_authored: bool,
    pub first_caught: Option<FindingRef>,
    pub first_finding_frame: Option<u64>,
    pub reach_satisfied: bool,
    pub classification: BugClassification,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FalseAlarm {
    pub variant: String,
    pub seed: u64,
    pub scenario: String,
    pub rule: String,
    pub frame: u64,
    pub target: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuleScore {
    pub rule: String,
    /// Distinct planted bugs with at least one finding from this rule.
    pub recall: usize,
    pub recalled_bugs: Vec<String>,
    /// Seeds that found it, median first-finding frame.
    pub median_first_finding_frame: Option<u64>,
    /// Same runs, frame minus the run's reach frame (or 0 = run start).
    pub median_frames_after_reach: Option<u64>,
    /// Gating findings on clean runs or on variants where this rule was
    /// not expected.
    pub false_alarms: Vec<FalseAlarm>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InformationalRuleSummary {
    pub rule: String,
    pub authored: bool,
    /// Variants (including `clean`) in which the informational rule fired.
    pub variants: Vec<String>,
    pub finding_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixtureReport {
    pub fixture: String,
    pub frames: u64,
    pub seeds: Vec<u64>,
    pub scenarios: Vec<String>,
    pub clean: Option<VariantResult>,
    pub bugs: Vec<BugResult>,
    pub oracle_scoreboard: Vec<RuleScore>,
    pub authored_scoreboard: Vec<RuleScore>,
    /// Non-gating findings, reported separately and excluded from
    /// recall / catches / false alarms.
    pub informational_findings: Vec<InformationalRuleSummary>,
}

/// Invariant-evaluation rules that are authored by a scenario, not part
/// of the built-in battery's oracle families. Reported in their own
/// scoreboard and never counted in oracle recall.
const AUTHORED_RULE_NAMES: &[&str] = &[
    "action_effect",
    "component_check",
    "dangling_entity_ref",
    "declared_reset",
    "derived_transform_consistency",
    "entity_containment",
    "entity_stagnation",
    "eventually_enters",
    "eventually_enters_advisory",
    "forbidden_region",
    "growing_since",
    "hierarchy_absent",
    "pairwise_separation",
    "resource_check",
    "response",
    "spawn_safety",
    "stagnant_resource",
    "stays",
    "structure_clearance",
    "tracks",
    "unjudgeable_parent",
    "vacuous_invariant",
    "window_unelapsed",
];

pub fn is_authored_rule(rule: &str) -> bool {
    AUTHORED_RULE_NAMES.contains(&rule)
}

/// Deterministically apply `patch` to `fixture_dir`, failing loudly when
/// it does not apply (`git apply --check` first, then `git apply`).
pub fn apply_patch(fixture_dir: &Path, patch: &Path) -> Result<(), String> {
    let patch = std::fs::canonicalize(patch)
        .map_err(|e| format!("cannot resolve patch {}: {e}", patch.display()))?;
    for check_only in [true, false] {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("apply");
        if check_only {
            cmd.arg("--check");
        }
        cmd.arg(&patch).current_dir(fixture_dir);
        let out = cmd
            .output()
            .map_err(|e| format!("failed to run git apply: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git apply {} {} failed: {}",
                if check_only { "--check" } else { "" },
                patch.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    Ok(())
}

fn median(mut values: Vec<u64>) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some(values[values.len() / 2])
}

fn run_scenarios(manifest: &BugManifest, repo_root: &Path) -> Vec<(String, String)> {
    let mut out = vec![("battery".to_string(), BUILTIN_BATTERY.to_string())];
    for s in &manifest.scenarios {
        let path = Path::new(&s.path);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            repo_root.join(path)
        };
        out.push((s.name.clone(), resolved.to_string_lossy().into_owned()));
    }
    out
}

/// Run one variant (`"clean"` or a bug id) over `seeds` and `frames`
/// using `binary` with the default scheduler policy.
pub fn run_variant(
    manifest: &BugManifest,
    repo_root: &Path,
    binary: &str,
    variant: &str,
    seeds: &[u64],
    frames: u64,
) -> Result<VariantResult, String> {
    run_variant_with_policy(
        manifest,
        repo_root,
        binary,
        variant,
        seeds,
        frames,
        bevy_playtest::scenario::BotPolicy::Scheduler,
    )
}

/// Run one variant with an explicit explorer policy applied through the
/// external `bot_overrides` layer.
pub fn run_variant_with_policy(
    manifest: &BugManifest,
    repo_root: &Path,
    binary: &str,
    variant: &str,
    seeds: &[u64],
    frames: u64,
    policy: bevy_playtest::scenario::BotPolicy,
) -> Result<VariantResult, String> {
    let is_clean = variant == "clean";
    let bug = if is_clean {
        None
    } else {
        Some(
            manifest
                .bugs
                .iter()
                .find(|b| b.id == variant)
                .ok_or_else(|| format!("unknown variant '{variant}'"))?,
        )
    };

    let tps = bevy_playtest::plugin::battery_scenario()
        .map(|s| s.tps)
        .unwrap_or(60)
        .max(1);
    let duration_s = frames as f32 / tps as f32;
    let manifest_dir: PathBuf = repo_root.join(manifest.manifest_dir());
    let binary = std::fs::canonicalize(binary)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| binary.to_string());
    let scenarios = run_scenarios(manifest, repo_root);

    struct RestoreProcessState {
        dir: Option<PathBuf>,
        manifest_dir: Option<std::ffi::OsString>,
    }
    impl Drop for RestoreProcessState {
        fn drop(&mut self) {
            if let Some(dir) = &self.dir {
                let _ = std::env::set_current_dir(dir);
            }
            match &self.manifest_dir {
                Some(v) => std::env::set_var("CARGO_MANIFEST_DIR", v),
                None => std::env::remove_var("CARGO_MANIFEST_DIR"),
            }
        }
    }
    let _restore = RestoreProcessState {
        dir: std::env::current_dir().ok(),
        manifest_dir: std::env::var_os("CARGO_MANIFEST_DIR"),
    };
    std::env::set_var("CARGO_MANIFEST_DIR", &manifest_dir);
    if let Err(e) = std::env::set_current_dir(&manifest_dir) {
        return Err(format!("cannot enter {}: {e}", manifest_dir.display()));
    }

    let reach = bug.and_then(|b| b.reach.clone());
    let mut runs = Vec::new();
    for &seed in seeds {
        for (scenario_name, scenario) in &scenarios {
            let start = std::time::Instant::now();
            // The built-in battery uses the configured frame budget;
            // authored scenarios keep their own declared `duration_s`.
            let scenario_duration = (scenario_name == "battery").then_some(duration_s);
            let result = run_with_duration(
                &BatteryConfig {
                    binary: binary.clone(),
                    scenario: scenario.clone(),
                    // Below `DEFAULT_TIMEOUT_SECS`'s 300 s: a healthy
                    // seed finishes in minutes; anything at the cap is
                    // a stalled game (classified `starved`) and must
                    // not eat the variant job's budget. Sized to cover
                    // the slowest honest seed plus software-renderer
                    // variance (observed ~110 s worst) with margin.
                    timeout_secs: 240,
                    seed_override: Some(seed),
                    params_override: bevy_playtest::scenario::policy_overrides(policy),
                },
                scenario_duration,
            );
            let wall_s = start.elapsed().as_secs_f64();
            match result {
                Ok(report) => {
                    let esc = report.escalation_context;
                    let findings: Vec<RunFinding> = report
                        .violations
                        .iter()
                        .map(|v| {
                            let rule = v.rule.to_string();
                            let gating = !bevy_playtest::battery::__tooling::is_violation_informational_public(
                                &rule,
                                v.phase.as_deref(),
                                esc.strict_warnings,
                                esc.require_surface,
                                esc.prelude_errors_gate,
                            );
                            RunFinding {
                                rule,
                                target: v.target.clone(),
                                first_frame: v.first_frame,
                                last_frame: v.last_frame,
                                count: v.count,
                                detail: v.detail.clone(),
                                gating,
                            }
                        })
                        .collect();
                    let mut violation_rules: Vec<String> =
                        findings.iter().map(|f| f.rule.clone()).collect();
                    violation_rules.sort();
                    violation_rules.dedup();
                    let mut gating_rules: Vec<String> = findings
                        .iter()
                        .filter(|f| f.gating)
                        .map(|f| f.rule.clone())
                        .collect();
                    gating_rules.sort();
                    gating_rules.dedup();
                    let mut informational_rules: Vec<String> = findings
                        .iter()
                        .filter(|f| !f.gating)
                        .map(|f| f.rule.clone())
                        .collect();
                    informational_rules.sort();
                    informational_rules.dedup();
                    let reach_result = reach.as_ref().map(|check| match &report.state_trace {
                        Some(trace) => match evaluate(check, trace) {
                            Some(Some(frame)) => ReachResult {
                                satisfied: true,
                                frame: Some(frame),
                            },
                            _ => ReachResult {
                                satisfied: false,
                                frame: None,
                            },
                        },
                        None => ReachResult {
                            satisfied: false,
                            frame: None,
                        },
                    });
                    runs.push(SeedRun {
                        seed,
                        scenario: scenario_name.clone(),
                        status: format!("{:?}", report.status),
                        wall_s,
                        violation_rules,
                        gating_rules,
                        informational_rules,
                        findings,
                        error: None,
                        reach: reach_result,
                        learned: report.learned.clone(),
                    });
                }
                Err(e) => runs.push(SeedRun {
                    seed,
                    scenario: scenario_name.clone(),
                    status: "error".to_string(),
                    wall_s,
                    violation_rules: vec![],
                    gating_rules: vec![],
                    informational_rules: vec![],
                    findings: vec![],
                    error: Some(e.to_string()),
                    reach: Some(ReachResult {
                        satisfied: false,
                        frame: None,
                    }),
                    learned: None,
                }),
            }
        }
    }

    Ok(VariantResult {
        fixture: manifest.fixture.clone(),
        variant: variant.to_string(),
        is_clean,
        description: bug
            .map(|b| b.description.clone())
            .unwrap_or_else(|| "clean control (no patch)".to_string()),
        patch: bug.map(|b| b.patch.clone()),
        expected_rules: bug.map(|b| b.expected_rules.clone()).unwrap_or_default(),
        reach,
        frames,
        seeds: seeds.to_vec(),
        scenarios: scenarios.into_iter().map(|(n, _)| n).collect(),
        runs,
    })
}

/// Minimum fraction of the variant's evaluated seeds on which a rule must
/// produce a novel gating finding for the bug to count as caught. With the
/// canonical 20-seed benchmark this is 10 seeds (a majority threshold of
/// half the seeds, rounded up).
pub const MIN_CATCH_SEED_FRACTION: f64 = 0.5;

/// Minimum gap between the bug variant's per-rule novel finding rate and
/// the clean control's per-rule finding rate. A catch must be clearly
/// above the clean control: at 20 seeds this requires at least 5 more
/// seeds (25 percentage points) than the clean control.
pub const MIN_CLEAN_RATE_MARGIN: f64 = 0.25;

type FindingIdentity = (String, String, String);
type CleanBaseline = BTreeMap<String, BTreeSet<FindingIdentity>>;

fn is_ascii_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// True for Bevy-style entity ids such as `705v46`, or the `entity-3`
/// form used in some reports/scenarios.
fn is_entity_id(token: &str) -> bool {
    if let Some((index, generation)) = token.split_once('v') {
        return !index.is_empty()
            && !generation.is_empty()
            && index.chars().all(is_ascii_digit)
            && generation.chars().all(is_ascii_digit);
    }
    token
        .strip_prefix("entity-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(is_ascii_digit))
}

/// Replace entity ids with `<entity>` and numeric runs with `<n>` so
/// details that embed per-run ids, frames or coordinates share an
/// identity across seeds and runs.
fn normalize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == 'e' {
            let mut lookahead = chars.clone();
            let prefix: String = lookahead.by_ref().take(6).collect();
            if prefix == "ntity-" && lookahead.peek().is_some_and(|next| is_ascii_digit(*next)) {
                for _ in 0..6 {
                    chars.next();
                }
                while chars.peek().is_some_and(|next| is_ascii_digit(*next)) {
                    chars.next();
                }
                out.push_str("<entity>");
                continue;
            }
        }
        if !is_ascii_digit(c) {
            out.push(c);
            continue;
        }
        let mut digits = String::from(c);
        while chars.peek().is_some_and(|next| is_ascii_digit(*next)) {
            digits.push(chars.next().unwrap());
        }
        // Look ahead for `v<digits>` to consume a full `705v46` entity id.
        if chars.peek() == Some(&'v') {
            let mut lookahead = chars.clone();
            lookahead.next();
            if lookahead.peek().is_some_and(|next| is_ascii_digit(*next)) {
                chars.next(); // 'v'
                let mut generation = String::new();
                while chars.peek().is_some_and(|next| is_ascii_digit(*next)) {
                    generation.push(chars.next().unwrap());
                }
                out.push_str("<entity>");
                continue;
            }
        }
        out.push_str("<n>");
    }
    out
}

fn normalize_target(target: &str) -> String {
    let trimmed = target.trim();
    if is_entity_id(trimmed) {
        "<entity>".to_string()
    } else {
        normalize_text(trimmed)
    }
}

fn finding_identity(f: &RunFinding) -> FindingIdentity {
    (
        f.rule.clone(),
        normalize_target(&f.target),
        normalize_text(&f.detail),
    )
}

fn clean_baseline(clean: Option<&VariantResult>) -> CleanBaseline {
    let mut baseline = CleanBaseline::new();
    if let Some(clean) = clean {
        for run in &clean.runs {
            let findings = baseline.entry(run.scenario.clone()).or_default();
            for f in &run.findings {
                if f.gating {
                    findings.insert(finding_identity(f));
                }
            }
        }
    }
    baseline
}

fn is_pre_existing(baseline: &CleanBaseline, run: &SeedRun, f: &RunFinding) -> bool {
    baseline
        .get(&run.scenario)
        .is_some_and(|findings| findings.contains(&finding_identity(f)))
}

fn is_novel_gating(
    f: &RunFinding,
    run: &SeedRun,
    baseline: &CleanBaseline,
    authored: bool,
) -> bool {
    f.gating && is_authored_rule(&f.rule) == authored && !is_pre_existing(baseline, run, f)
}

fn distinct_seed_count(runs: &[SeedRun], scenario: Option<&str>) -> usize {
    runs.iter()
        .filter(|run| {
            run.error.is_none() && scenario.is_none_or(|scenario| run.scenario == scenario)
        })
        .map(|run| run.seed)
        .collect::<BTreeSet<_>>()
        .len()
}

fn rule_seed_count(
    runs: &[SeedRun],
    scenario: Option<&str>,
    rule: &str,
    authored: bool,
    baseline: Option<&CleanBaseline>,
    require_novel: bool,
) -> usize {
    let mut seeds = BTreeSet::new();
    for run in runs {
        if run.error.is_some() || scenario.is_some_and(|scenario| run.scenario != scenario) {
            continue;
        }
        for f in &run.findings {
            if f.rule != rule || !f.gating || is_authored_rule(&f.rule) != authored {
                continue;
            }
            if require_novel && baseline.is_some_and(|baseline| is_pre_existing(baseline, run, f)) {
                continue;
            }
            seeds.insert(run.seed);
        }
    }
    seeds.len()
}

fn required_catch_seeds(total_seeds: usize) -> usize {
    if total_seeds == 0 {
        return 1;
    }
    ((total_seeds as f64) * MIN_CATCH_SEED_FRACTION).ceil() as usize
}

/// Scenarios in which `rule` qualifies as a catch for a bug variant:
/// evaluated per scenario so a high clean rate in one scenario does not
/// suppress a genuine finding in another, and sporadic seeds across
/// scenarios cannot be pooled to meet the consistency threshold.
fn rule_qualifying_scenarios(
    runs: &[SeedRun],
    rule: &str,
    authored: bool,
    baseline: &CleanBaseline,
    clean: Option<&VariantResult>,
) -> BTreeSet<String> {
    let mut qualifying = BTreeSet::new();
    let scenarios: BTreeSet<String> = runs
        .iter()
        .filter(|run| run.error.is_none())
        .map(|run| run.scenario.clone())
        .collect();
    for scenario in scenarios {
        let Some(clean) = clean else {
            continue;
        };
        let total_seeds = distinct_seed_count(runs, Some(&scenario));
        let clean_total = distinct_seed_count(&clean.runs, Some(&scenario));
        if total_seeds == 0 || clean_total == 0 {
            continue;
        }
        let bug_seeds =
            rule_seed_count(runs, Some(&scenario), rule, authored, Some(baseline), true);
        if bug_seeds < required_catch_seeds(total_seeds) {
            continue;
        }
        let clean_seeds =
            rule_seed_count(&clean.runs, Some(&scenario), rule, authored, None, false);
        let bug_rate = bug_seeds as f64 / total_seeds as f64;
        let clean_rate = clean_seeds as f64 / clean_total as f64;
        if bug_rate + 1e-9 >= clean_rate + MIN_CLEAN_RATE_MARGIN {
            qualifying.insert(scenario);
        }
    }
    qualifying
}

fn rule_qualifies_as_catch(
    runs: &[SeedRun],
    rule: &str,
    authored: bool,
    baseline: &CleanBaseline,
    clean: Option<&VariantResult>,
) -> bool {
    !rule_qualifying_scenarios(runs, rule, authored, baseline, clean).is_empty()
}

fn novel_rules(
    runs: &[SeedRun],
    baseline: &CleanBaseline,
    authored: bool,
    clean: Option<&VariantResult>,
) -> Vec<String> {
    let mut rules: Vec<String> = Vec::new();
    for run in runs {
        for f in &run.findings {
            if is_novel_gating(f, run, baseline, authored) {
                rules.push(f.rule.clone());
            }
        }
    }
    rules.sort();
    rules.dedup();
    rules.retain(|rule| rule_qualifies_as_catch(runs, rule, authored, baseline, clean));
    rules
}

fn authored_rules_seen(runs: &[SeedRun]) -> Vec<String> {
    let mut rules: Vec<String> = runs
        .iter()
        .flat_map(|r| r.findings.iter())
        .filter(|f| is_authored_rule(&f.rule))
        .map(|f| f.rule.clone())
        .collect();
    rules.sort();
    rules.dedup();
    rules
}

/// Combine the variant artifacts of one fixture into its scored report.
pub fn combine(
    manifest: &BugManifest,
    inputs: Vec<VariantResult>,
) -> Result<FixtureReport, String> {
    let clean = inputs
        .iter()
        .find(|v| v.is_clean)
        .cloned()
        .ok_or_else(|| "missing clean control result".to_string())?;
    if distinct_seed_count(&clean.runs, None) == 0 {
        return Err("clean control has no usable runs".to_string());
    }
    let clean_scenarios: BTreeSet<String> = clean
        .runs
        .iter()
        .filter(|run| run.error.is_none())
        .map(|run| run.scenario.clone())
        .collect();
    let required_scenarios: BTreeSet<String> = inputs
        .iter()
        .flat_map(|variant| variant.runs.iter())
        .filter(|run| run.error.is_none())
        .map(|run| run.scenario.clone())
        .collect();
    if let Some(missing) = required_scenarios
        .iter()
        .find(|scenario| !clean_scenarios.contains(*scenario))
    {
        return Err(format!(
            "clean control has no usable runs for scenario '{missing}'"
        ));
    }
    let baseline = clean_baseline(Some(&clean));

    let mut bugs = Vec::new();
    for bug in &manifest.bugs {
        let variant = inputs
            .iter()
            .find(|v| v.variant == bug.id)
            .ok_or_else(|| format!("missing result for bug variant '{}'", bug.id))?;
        let caught_by_rules = novel_rules(&variant.runs, &baseline, false, Some(&clean));
        let authored_rules = authored_rules_seen(&variant.runs);
        let caught = !caught_by_rules.is_empty();
        let caught_by_authored = variant.runs.iter().any(|run| {
            run.findings
                .iter()
                .any(|f| f.gating && is_authored_rule(&f.rule))
        });
        let qualifying_scenarios: BTreeMap<&str, BTreeSet<String>> = caught_by_rules
            .iter()
            .map(|rule| {
                (
                    rule.as_str(),
                    rule_qualifying_scenarios(&variant.runs, rule, false, &baseline, Some(&clean)),
                )
            })
            .collect();
        // Globally earliest gating built-in catch among qualifying
        // rule/scenario pairs; deterministic tie-break on seed, scenario,
        // rule and target.
        let mut first_caught: Option<FindingRef> = None;
        let mut first_key: Option<(u64, u64, String, String, String)> = None;
        for run in &variant.runs {
            for f in &run.findings {
                if !qualifying_scenarios
                    .get(f.rule.as_str())
                    .is_some_and(|scenarios| scenarios.contains(&run.scenario))
                    || !is_novel_gating(f, run, &baseline, false)
                {
                    continue;
                }
                let key = (
                    f.first_frame,
                    run.seed,
                    run.scenario.clone(),
                    f.rule.clone(),
                    f.target.clone(),
                );
                if first_key.as_ref().is_none_or(|current| key < *current) {
                    first_key = Some(key);
                    first_caught = Some(FindingRef {
                        seed: run.seed,
                        scenario: run.scenario.clone(),
                        rule: f.rule.clone(),
                        target: f.target.clone(),
                        frame: f.first_frame,
                        detail: f.detail.clone(),
                        gating: f.gating,
                    });
                }
            }
        }
        let first_finding_frame = first_caught.as_ref().map(|f| f.frame);
        let reach_satisfied = bug.reach.is_none()
            || variant
                .runs
                .iter()
                .any(|r| r.reach.as_ref().is_some_and(|reach| reach.satisfied));
        let reach_unmeasurable = matches!(&bug.reach, Some(Check::Unmeasurable(_)));
        let all_errors = !variant.runs.is_empty() && variant.runs.iter().all(|r| r.error.is_some());
        let all_starved = all_errors
            && variant
                .runs
                .iter()
                .all(|r| r.error.as_deref().is_some_and(|e| e.contains("timed out")));
        let classification = if all_starved {
            BugClassification::Starved
        } else if all_errors {
            BugClassification::Error
        } else if caught {
            BugClassification::Caught
        } else if reach_unmeasurable {
            BugClassification::Indeterminate
        } else if reach_satisfied {
            BugClassification::OracleGap
        } else {
            BugClassification::ExplorationGap
        };
        bugs.push(BugResult {
            id: bug.id.clone(),
            description: bug.description.clone(),
            patch: bug.patch.clone(),
            expected_rules: bug.expected_rules.clone(),
            reach: bug.reach.clone(),
            runs: variant.runs.clone(),
            caught_by_rules,
            authored_rules,
            caught,
            caught_by_authored,
            first_caught,
            first_finding_frame,
            reach_satisfied,
            classification,
        });
    }

    let mut observed: Vec<(String, bool)> = Vec::new();
    for v in &inputs {
        for run in &v.runs {
            for f in &run.findings {
                let authored = is_authored_rule(&f.rule);
                if !observed.iter().any(|(r, a)| r == &f.rule && *a == authored) {
                    observed.push((f.rule.clone(), authored));
                }
            }
        }
    }
    for bug in &manifest.bugs {
        for rule in &bug.expected_rules {
            let authored = is_authored_rule(rule);
            if !authored && !observed.iter().any(|(r, _)| r == rule) {
                observed.push((rule.clone(), false));
            }
        }
    }

    let score_rule = |rule: &str, authored: bool| -> RuleScore {
        let mut recalled_bugs = Vec::new();
        let mut frames = Vec::new();
        let mut after_reach = Vec::new();
        for bug in &manifest.bugs {
            let Some(variant) = inputs.iter().find(|v| v.variant == bug.id) else {
                continue;
            };
            let reach_unmeasurable = matches!(&bug.reach, Some(Check::Unmeasurable(_)));
            let mut bug_found = false;
            let qualifying_scenarios =
                rule_qualifying_scenarios(&variant.runs, rule, authored, &baseline, Some(&clean));
            if !qualifying_scenarios.is_empty() {
                for seed in &variant.seeds {
                    let mut seed_frame: Option<u64> = None;
                    let mut seed_latency: Option<u64> = None;
                    for run in variant
                        .runs
                        .iter()
                        .filter(|r| r.seed == *seed && qualifying_scenarios.contains(&r.scenario))
                    {
                        let frames_for_rule: Vec<u64> = run
                            .findings
                            .iter()
                            .filter(|f| {
                                f.rule == rule && is_novel_gating(f, run, &baseline, authored)
                            })
                            .map(|f| f.first_frame)
                            .collect();
                        if let Some(&frame) = frames_for_rule.iter().min() {
                            bug_found = true;
                            seed_frame = Some(seed_frame.map_or(frame, |prev| prev.min(frame)));
                            if !reach_unmeasurable {
                                let reach_frame =
                                    run.reach.as_ref().and_then(|r| r.frame).unwrap_or(0);
                                let latency = frame.saturating_sub(reach_frame);
                                seed_latency =
                                    Some(seed_latency.map_or(latency, |prev| prev.min(latency)));
                            }
                        }
                    }
                    if let Some(frame) = seed_frame {
                        frames.push(frame);
                    }
                    if let Some(latency) = seed_latency {
                        after_reach.push(latency);
                    }
                }
            }
            if bug_found {
                recalled_bugs.push(bug.id.clone());
            }
        }

        let mut false_alarms = Vec::new();
        for variant in &inputs {
            for run in &variant.runs {
                for f in &run.findings {
                    if f.rule != rule || !f.gating || is_authored_rule(&f.rule) != authored {
                        continue;
                    }
                    let is_false_alarm =
                        variant.is_clean || !variant.expected_rules.iter().any(|r| r == rule);
                    if is_false_alarm {
                        false_alarms.push(FalseAlarm {
                            variant: variant.variant.clone(),
                            seed: run.seed,
                            scenario: run.scenario.clone(),
                            rule: f.rule.clone(),
                            frame: f.first_frame,
                            target: f.target.clone(),
                            detail: f.detail.clone(),
                        });
                    }
                }
            }
        }

        RuleScore {
            rule: rule.to_string(),
            recall: recalled_bugs.len(),
            recalled_bugs,
            median_first_finding_frame: median(frames),
            median_frames_after_reach: median(after_reach),
            false_alarms,
        }
    };

    let mut oracle_scoreboard: Vec<RuleScore> = observed
        .iter()
        .filter(|(_, authored)| !*authored)
        .map(|(rule, _)| score_rule(rule, false))
        .collect();
    oracle_scoreboard.sort_by(|a, b| a.rule.cmp(&b.rule));
    let mut authored_scoreboard: Vec<RuleScore> = observed
        .iter()
        .filter(|(_, authored)| *authored)
        .map(|(rule, _)| score_rule(rule, true))
        .collect();
    authored_scoreboard.sort_by(|a, b| a.rule.cmp(&b.rule));

    let mut info: BTreeMap<(String, bool), (BTreeSet<String>, usize)> = BTreeMap::new();
    for variant in &inputs {
        for run in &variant.runs {
            for f in &run.findings {
                if f.gating {
                    continue;
                }
                let authored = is_authored_rule(&f.rule);
                let entry = info.entry((f.rule.clone(), authored)).or_default();
                entry.0.insert(variant.variant.clone());
                entry.1 += 1;
            }
        }
    }
    let informational_findings: Vec<InformationalRuleSummary> = info
        .into_iter()
        .map(
            |((rule, authored), (variants, finding_count))| InformationalRuleSummary {
                rule,
                authored,
                variants: variants.into_iter().collect(),
                finding_count,
            },
        )
        .collect();

    let first = inputs.first();
    Ok(FixtureReport {
        fixture: manifest.fixture.clone(),
        frames: first.map(|v| v.frames).unwrap_or(0),
        seeds: first.map(|v| v.seeds.clone()).unwrap_or_default(),
        scenarios: first.map(|v| v.scenarios.clone()).unwrap_or_default(),
        clean: Some(clean),
        bugs,
        oracle_scoreboard,
        authored_scoreboard,
        informational_findings,
    })
}

impl VariantResult {
    pub fn to_markdown(&self) -> String {
        let rules: Vec<String> = {
            let mut r: Vec<String> = self
                .runs
                .iter()
                .flat_map(|run| run.findings.iter())
                .map(|f| f.rule.clone())
                .collect();
            r.sort();
            r.dedup();
            r
        };
        let errors = self.runs.iter().filter(|r| r.error.is_some()).count();
        format!(
            "### {} — variant `{}` ({} runs, {} errors)\n\nRules: {}\n",
            self.fixture,
            self.variant,
            self.runs.len(),
            errors,
            if rules.is_empty() {
                "—".to_string()
            } else {
                rules.join(", ")
            }
        )
    }
}

impl FixtureReport {
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "### Benchmark {} — {} frames × {} seeds\n\nScenarios: {}\n\n",
            self.fixture,
            self.frames,
            self.seeds.len(),
            self.scenarios.join(", ")
        );
        if let Some(clean) = &self.clean {
            let gating: Vec<String> = {
                let mut r: Vec<String> = clean
                    .runs
                    .iter()
                    .flat_map(|run| run.gating_rules.iter().cloned())
                    .collect();
                r.sort();
                r.dedup();
                r
            };
            let informational: Vec<String> = {
                let mut r: Vec<String> = clean
                    .runs
                    .iter()
                    .flat_map(|run| run.informational_rules.iter().cloned())
                    .collect();
                r.sort();
                r.dedup();
                r
            };
            out.push_str(&format!(
                "Clean control: gating rules [{}]; informational rules [{}]\n\n",
                gating.join(", "),
                informational.join(", ")
            ));
        }
        out.push_str("| Bug | Caught | By rules | First seed | Frame | Reach | Classification |\n|---|---|---|---|---|---|---|\n");
        for bug in &self.bugs {
            let first = bug
                .first_caught
                .as_ref()
                .map(|f| format!("{} ({})", f.seed, f.scenario))
                .unwrap_or_else(|| "—".into());
            let frame = bug
                .first_caught
                .as_ref()
                .map(|f| f.frame.to_string())
                .unwrap_or_else(|| "—".into());
            let by = if bug.caught_by_rules.is_empty() {
                "—".to_string()
            } else {
                bug.caught_by_rules.join(", ")
            };
            let reach = if matches!(&bug.reach, Some(Check::Unmeasurable(_))) {
                "unmeasurable".to_string()
            } else if bug.reach_satisfied {
                "yes".to_string()
            } else {
                "no".to_string()
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {:?} |\n",
                bug.id,
                if bug.caught { "yes" } else { "no" },
                by,
                first,
                frame,
                reach,
                bug.classification
            ));
        }
        for (title, rows) in [
            ("Oracle rule scoreboard", &self.oracle_scoreboard),
            (
                "Authored scenario/invariant rules (not in oracle recall)",
                &self.authored_scoreboard,
            ),
        ] {
            out.push_str(&format!(
                "\n#### {title}\n\n| Rule | Recall | Bugs | Median frame | Median after reach | False alarms |\n|---|---|---|---|---|---|\n"
            ));
            for row in rows {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} |\n",
                    row.rule,
                    row.recall,
                    if row.recalled_bugs.is_empty() {
                        "—".to_string()
                    } else {
                        row.recalled_bugs.join(", ")
                    },
                    row.median_first_finding_frame
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "—".into()),
                    row.median_frames_after_reach
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "—".into()),
                    row.false_alarms.len()
                ));
                for fa in &row.false_alarms {
                    out.push_str(&format!(
                        "| ↳ {} seed {} {} frame {} {}: {} | | | | | |\n",
                        fa.variant, fa.seed, fa.scenario, fa.frame, fa.target, fa.detail
                    ));
                }
            }
        }
        out.push_str("\n#### Informational findings (excluded from recall and false alarms)\n\n");
        if self.informational_findings.is_empty() {
            out.push_str("None.\n");
        } else {
            out.push_str("| Rule | Authored | Variants | Findings |\n|---|---|---|---|\n");
            for row in &self.informational_findings {
                out.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    row.rule,
                    if row.authored { "yes" } else { "no" },
                    row.variants.join(", "),
                    row.finding_count
                ));
            }
        }
        out
    }
}

/// True when `name` is a rule registered by this build.
pub fn is_registered_rule(name: &str) -> bool {
    Rule::from_name(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_playtest::report::PlaytestReport;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn finding(rule: &str, target: &str, frame: u64, gating: bool) -> RunFinding {
        RunFinding {
            rule: rule.to_string(),
            target: target.to_string(),
            first_frame: frame,
            last_frame: frame,
            count: 1,
            detail: format!("{rule} detail at {frame}"),
            gating,
        }
    }

    fn variant(
        id: &str,
        clean: bool,
        expected: &[&str],
        findings: Vec<RunFinding>,
        reach: Option<ReachResult>,
    ) -> VariantResult {
        VariantResult {
            fixture: "demo".into(),
            variant: id.into(),
            is_clean: clean,
            description: id.into(),
            patch: if clean {
                None
            } else {
                Some(format!("benchmark/patches/demo/{id}.patch"))
            },
            expected_rules: expected.iter().map(|s| s.to_string()).collect(),
            reach: None,
            frames: 100,
            seeds: vec![1],
            scenarios: vec!["battery".into()],
            runs: vec![SeedRun {
                seed: 1,
                scenario: "battery".into(),
                status: "Fail".into(),
                wall_s: 1.0,
                violation_rules: findings.iter().map(|f| f.rule.clone()).collect(),
                gating_rules: findings
                    .iter()
                    .filter(|f| f.gating)
                    .map(|f| f.rule.clone())
                    .collect(),
                informational_rules: findings
                    .iter()
                    .filter(|f| !f.gating)
                    .map(|f| f.rule.clone())
                    .collect(),
                findings,
                error: None,
                reach,
                learned: None,
            }],
        }
    }

    fn seed_run(seed: u64, findings: Vec<RunFinding>) -> SeedRun {
        seed_run_in(seed, "battery", findings)
    }

    fn seed_run_in(seed: u64, scenario: &str, findings: Vec<RunFinding>) -> SeedRun {
        SeedRun {
            seed,
            scenario: scenario.into(),
            status: "Fail".into(),
            wall_s: 1.0,
            violation_rules: findings.iter().map(|f| f.rule.clone()).collect(),
            gating_rules: findings
                .iter()
                .filter(|f| f.gating)
                .map(|f| f.rule.clone())
                .collect(),
            informational_rules: findings
                .iter()
                .filter(|f| !f.gating)
                .map(|f| f.rule.clone())
                .collect(),
            findings,
            error: None,
            reach: Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
            learned: None,
        }
    }

    fn variant_with_seeds(
        id: &str,
        clean: bool,
        expected: &[&str],
        runs: Vec<SeedRun>,
    ) -> VariantResult {
        let seeds = runs.iter().map(|r| r.seed).collect();
        let mut v = variant(id, clean, expected, vec![], None);
        v.seeds = seeds;
        v.runs = runs;
        v
    }

    fn manifest(bugs: &[(&str, &[&str])]) -> BugManifest {
        BugManifest {
            fixture: "demo".into(),
            manifest_dir: None,
            scenarios: vec![],
            bugs: bugs
                .iter()
                .map(|(id, expected)| PlantedBug {
                    id: (*id).to_string(),
                    description: (*id).to_string(),
                    patch: format!("benchmark/patches/demo/{id}.patch"),
                    expected_rules: expected.iter().map(|s| s.to_string()).collect(),
                    reach: Some(Check::Entered(vec!["OnEnter(Game)".into()])),
                })
                .collect(),
        }
    }

    #[test]
    fn recall_and_false_alarms_are_scored_per_rule() {
        let m = manifest(&[
            ("nan", &["finite_transforms"]),
            ("stuck", &["frozen_world"]),
        ]);
        let clean = variant(
            "clean",
            true,
            &[],
            vec![finding("log_warn", "world", 10, false)],
            None,
        );
        let nan = variant(
            "nan",
            false,
            &["finite_transforms"],
            vec![finding("finite_transforms", "e", 30, true)],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        let stuck = variant(
            "stuck",
            false,
            &["frozen_world"],
            vec![
                finding("frozen_world", "world", 90, true),
                // Unexpected finding on another variant counts as a false alarm.
                finding("nodes_in_bounds", "e", 5, true),
            ],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        let report = combine(&m, vec![clean, nan, stuck]).unwrap();
        let replay = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "finite_transforms")
            .unwrap();
        assert_eq!(replay.recall, 1);
        assert_eq!(replay.recalled_bugs, vec!["nan"]);
        assert_eq!(replay.median_first_finding_frame, Some(30));
        assert_eq!(replay.median_frames_after_reach, Some(10));
        assert!(replay.false_alarms.is_empty());
        let bounds = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "nodes_in_bounds")
            .unwrap();
        assert_eq!(bounds.false_alarms.len(), 1);
        assert_eq!(bounds.false_alarms[0].variant, "stuck");
        let frozen = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "frozen_world")
            .unwrap();
        assert_eq!(frozen.recall, 1);
        assert!(frozen.false_alarms.is_empty());
        // Informational clean finding is reported, not a gating false alarm.
        assert!(report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "log_warn")
            .unwrap()
            .false_alarms
            .is_empty());
    }

    #[test]
    fn clean_control_gating_findings_are_false_alarms() {
        let m = manifest(&[("nan", &["finite_transforms"])]);
        let clean = variant(
            "clean",
            true,
            &[],
            vec![finding("frozen_world", "world", 900, true)],
            None,
        );
        let nan = variant(
            "nan",
            false,
            &["finite_transforms"],
            vec![finding("finite_transforms", "e", 30, true)],
            None,
        );
        let report = combine(&m, vec![clean, nan]).unwrap();
        let frozen = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "frozen_world")
            .unwrap();
        assert_eq!(frozen.false_alarms.len(), 1);
        assert_eq!(frozen.false_alarms[0].variant, "clean");
        assert_eq!(frozen.false_alarms[0].seed, 1);
        assert!(frozen.false_alarms[0]
            .detail
            .contains("frozen_world detail"));
    }

    #[test]
    fn missed_bugs_split_reached_from_unreached() {
        let m = manifest(&[
            ("reached", &["finite_transforms"]),
            ("unreached", &["frozen_world"]),
        ]);
        let clean = variant("clean", true, &[], vec![], None);
        let reached = variant(
            "reached",
            false,
            &["finite_transforms"],
            vec![],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        let unreached = variant(
            "unreached",
            false,
            &["frozen_world"],
            vec![],
            Some(ReachResult {
                satisfied: false,
                frame: None,
            }),
        );
        let report = combine(&m, vec![clean, reached, unreached]).unwrap();
        assert_eq!(report.bugs[0].classification, BugClassification::OracleGap);
        assert_eq!(
            report.bugs[1].classification,
            BugClassification::ExplorationGap
        );
    }

    #[test]
    fn caught_bug_records_seed_and_exact_finding_detail() {
        let m = manifest(&[("panic_bug", &["panic"])]);
        let clean = variant("clean", true, &[], vec![], None);
        let bug = variant(
            "panic_bug",
            false,
            &["panic"],
            vec![finding("panic", "world", 42, true)],
            None,
        );
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert_eq!(b.classification, BugClassification::Caught);
        let first = b.first_caught.as_ref().unwrap();
        assert_eq!(first.seed, 1);
        assert_eq!(first.scenario, "battery");
        assert_eq!(first.frame, 42);
        assert_eq!(first.detail, "panic detail at 42");
        assert_eq!(b.first_finding_frame, Some(42));
    }

    #[test]
    fn authored_rules_are_separate_from_oracle_recall() {
        let m = manifest(&[("dangling", &[])]);
        let clean = variant("clean", true, &[], vec![], None);
        let bug = variant(
            "dangling",
            false,
            &[],
            vec![finding("dangling_entity_ref", "inv", 77, true)],
            None,
        );
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert!(!b.caught);
        assert!(b.caught_by_authored);
        assert_eq!(b.authored_rules, vec!["dangling_entity_ref"]);
        assert!(report.oracle_scoreboard.is_empty());
        assert_eq!(report.authored_scoreboard.len(), 1);
        assert_eq!(report.authored_scoreboard[0].rule, "dangling_entity_ref");
    }

    #[test]
    fn all_run_errors_classify_as_error() {
        let m = manifest(&[("broken", &["panic"])]);
        let clean = variant("clean", true, &[], vec![], None);
        let mut bug = variant("broken", false, &["panic"], vec![], None);
        bug.runs[0].error = Some("spawn failed".into());
        bug.runs[0].status = "error".into();
        let report = combine(&m, vec![clean, bug]).unwrap();
        assert_eq!(report.bugs[0].classification, BugClassification::Error);
    }

    #[test]
    fn all_run_timeouts_classify_as_starved() {
        let m = manifest(&[("leaky", &[])]);
        let clean = variant("clean", true, &[], vec![], None);
        let mut bug = variant("leaky", false, &[], vec![], None);
        for run in &mut bug.runs {
            run.error = Some("run timed out after 240s (hung game?)".into());
            run.status = "error".into();
        }
        let report = combine(&m, vec![clean, bug]).unwrap();
        assert_eq!(report.bugs[0].classification, BugClassification::Starved);
    }

    #[test]
    fn missing_variant_is_an_error() {
        let m = manifest(&[("a", &[]), ("b", &[])]);
        let clean = variant("clean", true, &[], vec![], None);
        let a = variant("a", false, &[], vec![], None);
        let err = combine(&m, vec![clean, a]).unwrap_err();
        assert!(err.contains("missing result for bug variant 'b'"));
    }

    #[test]
    fn missing_or_unusable_clean_control_is_an_error() {
        let m = manifest(&[("bug", &["panic"])]);
        let bug = variant(
            "bug",
            false,
            &["panic"],
            vec![finding("panic", "world", 7, true)],
            None,
        );
        // No clean variant at all.
        let err = combine(&m, vec![bug.clone()]).unwrap_err();
        assert!(err.contains("missing clean control"), "{err}:");
        // Clean variant present but every run errored.
        let mut clean = variant("clean", true, &[], vec![], None);
        clean.runs[0].error = Some("spawn failed".into());
        clean.runs[0].status = "error".into();
        let err = combine(&m, vec![clean, bug]).unwrap_err();
        assert!(err.contains("no usable runs"), "{err}:");
        // Clean variant present but has no runs.
        let mut empty_clean = variant("clean", true, &[], vec![], None);
        empty_clean.runs.clear();
        let err = combine(&m, vec![empty_clean]).unwrap_err();
        assert!(err.contains("no usable runs"), "{err}:");
    }

    #[test]
    fn missing_clean_scenario_is_an_error() {
        let m = manifest(&[("bug", &["panic"])]);
        let clean_runs = (1..=20).map(|seed| seed_run(seed, vec![])).collect();
        let clean = variant_with_seeds("clean", true, &[], clean_runs);
        let bug_runs = (1..=20)
            .map(|seed| seed_run_in(seed, "authored_s", vec![]))
            .collect();
        let bug = variant_with_seeds("bug", false, &["panic"], bug_runs);
        let err = combine(&m, vec![clean, bug]).unwrap_err();
        assert!(
            err.contains("no usable runs for scenario 'authored_s'"),
            "{err}"
        );
    }

    #[test]
    fn clean_rate_margin_is_evaluated_per_scenario() {
        let m = manifest(&[("bug", &["frozen_world"])]);
        let mut clean_runs = Vec::new();
        let mut bug_runs = Vec::new();
        for seed in 1..=20 {
            let mut clean_battery = finding("frozen_world", "world", 900, true);
            clean_battery.detail = "clean battery frozen for 900 frames".into();
            clean_runs.push(seed_run(seed, vec![clean_battery]));
            clean_runs.push(seed_run_in(seed, "authored_s", vec![]));

            // Bug variant stays quiet in battery, fires novel in S on all seeds.
            bug_runs.push(seed_run(seed, vec![]));
            let mut bug_s = finding("frozen_world", "world", 800, true);
            bug_s.detail = "clean battery frozen for 900 frames".into();
            bug_runs.push(seed_run_in(seed, "authored_s", vec![bug_s]));
        }
        let clean = variant_with_seeds("clean", true, &[], clean_runs);
        let bug = variant_with_seeds("bug", false, &["frozen_world"], bug_runs);
        let report = combine(&m, vec![clean, bug]).unwrap();
        assert!(report.bugs[0].caught);
        assert_eq!(report.bugs[0].caught_by_rules, vec!["frozen_world"]);
        let first = report.bugs[0].first_caught.as_ref().unwrap();
        assert_eq!(first.scenario, "authored_s");
        let score = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "frozen_world")
            .unwrap();
        assert_eq!(score.recall, 1);
        assert_eq!(score.recalled_bugs, vec!["bug"]);
    }

    #[test]
    fn disjoint_sporadic_scenario_hits_do_not_combine_to_meet_threshold() {
        let m = manifest(&[("bug", &["frozen_world"])]);
        let mut clean_runs = Vec::new();
        let mut bug_runs = Vec::new();
        for seed in 1..=20 {
            clean_runs.push(seed_run(seed, vec![]));
            clean_runs.push(seed_run_in(seed, "authored_s", vec![]));

            let battery_findings = if seed <= 5 {
                vec![finding("frozen_world", "world", 800, true)]
            } else {
                vec![]
            };
            bug_runs.push(seed_run(seed, battery_findings));
            let s_findings = if (6..=10).contains(&seed) {
                vec![finding("frozen_world", "world", 800, true)]
            } else {
                vec![]
            };
            bug_runs.push(seed_run_in(seed, "authored_s", s_findings));
        }
        let clean = variant_with_seeds("clean", true, &[], clean_runs);
        let bug = variant_with_seeds("bug", false, &["frozen_world"], bug_runs);
        let report = combine(&m, vec![clean, bug]).unwrap();
        // Pooled across scenarios this would be 10/20 seeds, but each
        // scenario only has 5/20 novel hits and must fail on its own.
        assert!(!report.bugs[0].caught);
        assert!(report.bugs[0].caught_by_rules.is_empty());
        assert!(report.bugs[0].first_caught.is_none());
    }

    #[test]
    fn apply_patch_applies_and_fails_loudly() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "bevy_playtest_bench_patch_test_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {\n    // old\n}\n").unwrap();
        let patch = dir.join("good.patch");
        std::fs::write(
            &patch,
            "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    // old\n+    // new\n }\n",
        )
        .unwrap();
        apply_patch(&dir, &patch).unwrap();
        let applied = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
        assert!(applied.contains("// new"));

        // Re-applying the same patch no longer applies: loud failure.
        let err = apply_patch(&dir, &patch).unwrap_err();
        assert!(err.contains("failed"), "{err}");

        // Missing patch path fails loudly too.
        let missing = apply_patch(&dir, &dir.join("nope.patch")).unwrap_err();
        assert!(missing.contains("cannot resolve patch"), "{missing}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn informational_only_variant_stays_uncaught_and_is_reported_separately() {
        let m = manifest(&[("quiet", &[])]);
        let clean = variant("clean", true, &[], vec![], None);
        let bug = variant(
            "quiet",
            false,
            &[],
            vec![finding("progress_surface_empty", "run", 5, false)],
            None,
        );
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert!(!b.caught);
        assert!(b.caught_by_rules.is_empty());
        assert!(b.first_caught.is_none());
        assert!(b.first_finding_frame.is_none());
        assert_ne!(b.classification, BugClassification::Caught);
        let info = report
            .informational_findings
            .iter()
            .find(|r| r.rule == "progress_surface_empty")
            .unwrap();
        assert_eq!(info.variants, vec!["quiet"]);
        assert_eq!(info.finding_count, 1);
        let score = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "progress_surface_empty")
            .unwrap();
        assert_eq!(score.recall, 0);
        assert!(score.false_alarms.is_empty());
        assert!(report
            .to_markdown()
            .contains("Informational findings (excluded from recall and false alarms)"));
    }

    #[test]
    fn clean_control_gating_rule_does_not_count_as_catch() {
        let m = manifest(&[("stuck", &["frozen_world"])]);
        let clean = variant(
            "clean",
            true,
            &[],
            vec![finding("frozen_world", "world", 900, true)],
            None,
        );
        let mut bug = variant(
            "stuck",
            false,
            &["frozen_world"],
            vec![finding("frozen_world", "world", 900, true)],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        bug.runs[0].reach = Some(ReachResult {
            satisfied: true,
            frame: Some(20),
        });
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert!(!b.caught);
        assert!(b.caught_by_rules.is_empty());
        assert!(b.first_caught.is_none());
        assert_eq!(b.classification, BugClassification::OracleGap);
        let score = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "frozen_world")
            .unwrap();
        assert_eq!(score.recall, 0);
        assert_eq!(score.false_alarms.len(), 1);
        assert_eq!(score.false_alarms[0].variant, "clean");
    }

    #[test]
    fn finding_identity_normalizes_entity_ids_and_numbers_in_detail() {
        let mut a = finding("nodes_in_bounds", "705v46", 10, true);
        a.detail =
            "entity 705v46 out of bounds and still moving away after 30 frames: (-1.5, 2, 3)"
                .into();
        let mut b = finding("nodes_in_bounds", "573v28", 90, true);
        b.detail =
            "entity 573v28 out of bounds and still moving away after 45 frames: (-7.5, 20, 0)"
                .into();
        assert_eq!(finding_identity(&a), finding_identity(&b));
        assert_eq!(normalize_text(&a.detail).matches("<entity>").count(), 1);
        assert!(!normalize_text(&a.detail).contains("705"));
        assert!(!normalize_text(&a.detail).contains("30"));

        let mut prefixed = finding("nodes_in_bounds", "573v28", 90, true);
        prefixed.detail =
            "entity entity-3 out of bounds and still moving away after 30 frames: (-1.5, 2, 3)"
                .into();
        assert_eq!(normalize_text(&prefixed.detail), normalize_text(&a.detail));
        assert_eq!(finding_identity(&prefixed), finding_identity(&a));
        assert_eq!(
            normalize_text(&prefixed.detail).matches("<entity>").count(),
            1
        );
    }

    #[test]
    fn target_normalization_collapses_entity_ids_but_preserves_kinds() {
        assert_eq!(normalize_target("705v46"), "<entity>");
        assert_eq!(normalize_target("573v28"), "<entity>");
        assert_eq!(normalize_target("entity-3"), "<entity>");
        assert_eq!(normalize_target("entity-7"), "<entity>");
        assert_eq!(normalize_target("world"), "world");
        assert_eq!(normalize_target("ui panel"), "ui panel");
        assert_ne!(normalize_target("world"), normalize_target("ui panel"));
    }

    #[test]
    fn clean_baseline_identity_allows_same_rule_with_new_target_kind() {
        let m = manifest(&[("runaway", &["nodes_in_bounds"])]);
        let clean_runs = (1..=20)
            .map(|seed| {
                let findings = if seed == 1 {
                    vec![finding("nodes_in_bounds", "world", 120, true)]
                } else {
                    vec![]
                };
                seed_run(seed, findings)
            })
            .collect();
        let clean = variant_with_seeds("clean", true, &[], clean_runs);
        let bug_runs = (1..=20)
            .map(|seed| seed_run(seed, vec![finding("nodes_in_bounds", "ui", 80, true)]))
            .collect();
        let bug = variant_with_seeds("runaway", false, &["nodes_in_bounds"], bug_runs);
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert!(b.caught);
        assert_eq!(b.caught_by_rules, vec!["nodes_in_bounds"]);
        let first = b.first_caught.as_ref().unwrap();
        assert_eq!(first.target, "ui");
        let score = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "nodes_in_bounds")
            .unwrap();
        assert_eq!(score.recall, 1);
        assert_eq!(score.recalled_bugs, vec!["runaway"]);
        // Entity id changes alone are normalized and still pre-existing.
        let clean_same = variant_with_seeds(
            "clean",
            true,
            &[],
            vec![seed_run(
                1,
                vec![finding("nodes_in_bounds", "705v46", 120, true)],
            )],
        );
        let bug_same_runs = (1..=20)
            .map(|seed| seed_run(seed, vec![finding("nodes_in_bounds", "573v28", 120, true)]))
            .collect();
        let bug_same = variant_with_seeds("runaway", false, &["nodes_in_bounds"], bug_same_runs);
        let report = combine(&m, vec![clean_same, bug_same]).unwrap();
        assert!(!report.bugs[0].caught);
    }

    #[test]
    fn pre_existing_detail_is_matched_across_seeds_but_original_detail_is_retained() {
        let m = manifest(&[("runaway", &["nodes_in_bounds"])]);
        let clean = variant(
            "clean",
            true,
            &[],
            vec![{
                let mut f = finding("nodes_in_bounds", "589v14", 120, true);
                f.detail = "entity 589v14 out of bounds after 30 frames: (-1, 2, 3)".into();
                f
            }],
            None,
        );
        let mut bug = variant(
            "runaway",
            false,
            &["nodes_in_bounds"],
            vec![{
                let mut f = finding("nodes_in_bounds", "769v72", 80, true);
                f.detail = "entity 769v72 out of bounds after 44 frames: (9, 8, 7)".into();
                f
            }],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        bug.runs[0].reach = Some(ReachResult {
            satisfied: true,
            frame: Some(20),
        });
        bug.runs[0].seed = 2;
        bug.seeds = vec![2];
        let report = combine(&m, vec![clean, bug]).unwrap();
        assert!(!report.bugs[0].caught);

        // A novel finding keeps its exact original detail/target for the
        // earliest-catch report.
        let clean = variant("clean", true, &[], vec![], None);
        let mut bug = variant(
            "runaway",
            false,
            &["nodes_in_bounds"],
            vec![{
                let mut f = finding("nodes_in_bounds", "769v72", 80, true);
                f.detail = "entity 769v72 out of bounds after 44 frames: (9, 8, 7)".into();
                f
            }],
            Some(ReachResult {
                satisfied: true,
                frame: Some(20),
            }),
        );
        bug.runs[0].reach = Some(ReachResult {
            satisfied: true,
            frame: Some(20),
        });
        let report = combine(&m, vec![clean, bug]).unwrap();
        let first = report.bugs[0].first_caught.as_ref().unwrap();
        assert_eq!(first.target, "769v72");
        assert_eq!(
            first.detail,
            "entity 769v72 out of bounds after 44 frames: (9, 8, 7)"
        );
    }

    #[test]
    fn consistency_threshold_requires_half_of_seeds() {
        let m = manifest(&[("runaway", &["nodes_in_bounds"])]);
        let clean = variant("clean", true, &[], vec![], None);
        let make_bug = |hits: u64| {
            let runs = (1..=20)
                .map(|seed| {
                    let findings = if seed <= hits {
                        vec![finding("nodes_in_bounds", "705v46", 80, true)]
                    } else {
                        vec![]
                    };
                    seed_run(seed, findings)
                })
                .collect();
            variant_with_seeds("runaway", false, &["nodes_in_bounds"], runs)
        };
        // 9/20 novel is below the 10/20 (half) threshold.
        let report = combine(&m, vec![clean.clone(), make_bug(9)]).unwrap();
        assert!(!report.bugs[0].caught);
        assert!(report.bugs[0].caught_by_rules.is_empty());
        assert!(report.bugs[0].first_caught.is_none());
        // 10/20 meets both the consistency threshold and the clean-rate margin.
        let report = combine(&m, vec![clean, make_bug(10)]).unwrap();
        assert!(report.bugs[0].caught);
        assert_eq!(report.bugs[0].caught_by_rules, vec!["nodes_in_bounds"]);
    }

    #[test]
    fn clean_rate_comparison_requires_clear_margin() {
        let m = manifest(&[("stuck", &["frozen_world"])]);
        let make_clean = |hits: u64| {
            let runs = (1..=20)
                .map(|seed| {
                    let mut f = finding("frozen_world", "world", 900, true);
                    f.detail = "clean world frozen for 900 frames".into();
                    let findings = if seed <= hits { vec![f] } else { vec![] };
                    seed_run(seed, findings)
                })
                .collect();
            variant_with_seeds("clean", true, &[], runs)
        };
        let make_bug = |hits: u64| {
            let runs = (1..=20)
                .map(|seed| {
                    let mut f = finding("frozen_world", "world", 800, true);
                    f.detail = "bug world frozen for 800 frames".into();
                    let findings = if seed <= hits { vec![f] } else { vec![] };
                    seed_run(seed, findings)
                })
                .collect();
            variant_with_seeds("stuck", false, &["frozen_world"], runs)
        };
        // Bug rate 10/20 = 0.5; clean rate 10/20 = 0.5 is not clearly above.
        let report = combine(&m, vec![make_clean(10), make_bug(10)]).unwrap();
        assert!(!report.bugs[0].caught);
        // Bug rate 10/20 vs clean 5/20 differs by exactly 0.25 -> clear enough.
        let report = combine(&m, vec![make_clean(5), make_bug(10)]).unwrap();
        assert!(report.bugs[0].caught);
        // Bug rate 10/20 vs clean 6/20 differs by only 0.20 -> not clear.
        let report = combine(&m, vec![make_clean(6), make_bug(10)]).unwrap();
        assert!(!report.bugs[0].caught);
    }

    #[test]
    fn realistic_clean_and_planted_patterns_score_honest_recall() {
        let m = manifest(&[
            ("counter_like", &[]),
            ("nan_like", &["finite_transforms"]),
            ("frozen_like", &[]),
        ]);
        let clean_runs = (1..=20)
            .map(|seed| {
                let mut findings = vec![finding("frozen_world", "world", 900, true)];
                findings[0].detail =
                    "no Transform or UI change for 1210 frames — soft-lock?".into();
                if seed <= 2 {
                    let mut f = finding("nodes_in_bounds", "589v14", 600, true);
                    f.detail =
                        "entity 589v14 out of bounds and still moving away after 30 frames".into();
                    findings.push(f);
                }
                seed_run(seed, findings)
            })
            .collect();
        let clean = variant_with_seeds("clean", true, &[], clean_runs);
        let counter_runs = (1..=20)
            .map(|seed| {
                let mut findings = vec![finding("frozen_world", "world", 1100, true)];
                findings[0].detail =
                    "no Transform or UI change for 1350 frames — soft-lock?".into();
                if seed <= 2 {
                    let mut f = finding("nodes_in_bounds", "769v72", 500, true);
                    f.detail =
                        "entity 769v72 out of bounds and still moving away after 30 frames".into();
                    findings.push(f);
                }
                seed_run(seed, findings)
            })
            .collect();
        let counter = variant_with_seeds("counter_like", false, &[], counter_runs);
        let nan_runs = (1..=20)
            .map(|seed| {
                let mut f = finding("finite_transforms", "797v1", 300, true);
                f.detail = "entity 797v1 has non-finite translation: Vec3(NaN, 40.0, 19.0)".into();
                seed_run(seed, vec![f])
            })
            .collect();
        let nan = variant_with_seeds("nan_like", false, &["finite_transforms"], nan_runs);
        let frozen_runs = (1..=20)
            .map(|seed| {
                let mut f = finding("frozen_world", "world", 900, true);
                f.detail = "no Transform or UI change for 901 frames — soft-lock?".into();
                seed_run(seed, vec![f])
            })
            .collect();
        let frozen = variant_with_seeds("frozen_like", false, &[], frozen_runs);
        let report = combine(&m, vec![clean, counter, nan, frozen]).unwrap();
        let by_id = |id: &str| report.bugs.iter().find(|b| b.id == id).unwrap();
        assert!(!by_id("counter_like").caught);
        assert!(by_id("nan_like").caught);
        assert_eq!(by_id("nan_like").caught_by_rules, vec!["finite_transforms"]);
        assert!(!by_id("frozen_like").caught);
        assert!(by_id("frozen_like").caught_by_rules.is_empty());
        let finite = report
            .oracle_scoreboard
            .iter()
            .find(|r| r.rule == "finite_transforms")
            .unwrap();
        assert_eq!(finite.recall, 1);
        assert_eq!(finite.recalled_bugs, vec!["nan_like"]);
    }

    #[test]
    fn first_caught_is_earliest_frame_across_seeds() {
        let m = manifest(&[("early", &["panic"])]);
        let clean = variant("clean", true, &[], vec![], None);
        let mut bug = variant(
            "early",
            false,
            &["panic"],
            vec![finding("panic", "world", 400, true)],
            None,
        );
        let mut seed_two = bug.runs[0].clone();
        seed_two.seed = 2;
        seed_two.findings = vec![finding("panic", "world", 100, true)];
        seed_two.violation_rules = vec!["panic".into()];
        seed_two.gating_rules = vec!["panic".into()];
        bug.seeds = vec![1, 2];
        bug.runs.push(seed_two);
        let report = combine(&m, vec![clean, bug]).unwrap();
        let b = &report.bugs[0];
        assert_eq!(b.classification, BugClassification::Caught);
        let first = b.first_caught.as_ref().unwrap();
        assert_eq!(first.seed, 2);
        assert_eq!(first.frame, 100);
        assert_eq!(b.first_finding_frame, Some(100));
    }

    #[test]
    fn unmeasurable_reach_miss_is_indeterminate() {
        let mut m = manifest(&[("opaque", &[])]);
        m.bugs[0].reach = Some(Check::Unmeasurable("click attempts unseen".into()));
        let clean = variant("clean", true, &[], vec![], None);
        let bug = variant(
            "opaque",
            false,
            &[],
            vec![],
            Some(ReachResult {
                satisfied: false,
                frame: None,
            }),
        );
        let report = combine(&m, vec![clean, bug]).unwrap();
        assert_eq!(
            report.bugs[0].classification,
            BugClassification::Indeterminate
        );
    }

    #[test]
    fn committed_manifests_are_consistent() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bugs_dir = root.join("benchmark/bugs");
        let mut manifests: Vec<(String, BugManifest)> = Vec::new();
        for entry in std::fs::read_dir(&bugs_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let fixture = path.file_stem().unwrap().to_string_lossy().into_owned();
            let manifest: BugManifest =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(
                manifest.fixture,
                fixture,
                "fixture name in {}",
                path.display()
            );
            let mut ids = BTreeSet::new();
            for bug in &manifest.bugs {
                assert!(ids.insert(bug.id.clone()), "duplicate bug id {}", bug.id);
                assert!(!bug.description.trim().is_empty());
                let expected = format!("benchmark/patches/{fixture}/{}.patch", bug.id);
                assert_eq!(bug.patch, expected);
                let patch = root.join(&bug.patch);
                assert!(patch.is_file(), "missing patch {}", patch.display());
                assert!(!std::fs::read_to_string(&patch).unwrap().is_empty());
                for rule in &bug.expected_rules {
                    assert!(
                        is_registered_rule(rule),
                        "unknown expected rule {rule} in {fixture}/{}",
                        bug.id
                    );
                }
                if let Some(Check::Unmeasurable(reason)) = &bug.reach {
                    assert!(!reason.trim().is_empty(), "empty unmeasurable reason");
                }
            }
            manifests.push((fixture, manifest));
        }
        assert!(!manifests.is_empty());
        assert!(manifests.iter().any(|(f, _)| f == "mines"));
        assert!(manifests.iter().any(|(f, _)| f == "desk_toy"));
    }

    #[test]
    fn benchmark_workflow_matrix_matches_manifests() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let workflow = std::fs::read_to_string(root.join(".github/workflows/benchmark.yml"))
            .expect("benchmark workflow");
        let (variant_part, combine_part) = workflow
            .split_once("  combine:")
            .expect("combine job in workflow");

        let mut expected = BTreeSet::new();
        let mut fixtures = BTreeSet::new();
        for entry in std::fs::read_dir(root.join("benchmark/bugs")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let manifest: BugManifest =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let fixture = manifest.fixture.clone();
            fixtures.insert(fixture.clone());
            expected.insert((fixture.clone(), "clean".to_string()));
            for bug in manifest.bugs {
                expected.insert((fixture.clone(), bug.id));
            }
        }

        let mut actual = BTreeSet::new();
        for line in variant_part.lines() {
            let Some(rest) = line.trim().strip_prefix("- { fixture: ") else {
                continue;
            };
            let (fixture, rest) = rest.split_once(", variant: ").expect("variant entry");
            let variant = rest.trim_end_matches(" }");
            actual.insert((fixture.to_string(), variant.to_string()));
        }
        assert_eq!(actual, expected, "variant matrix drift from manifests");

        let mut combined = BTreeSet::new();
        for line in combine_part.lines() {
            let Some(fixture) = line.trim().strip_prefix("- ") else {
                continue;
            };
            if fixtures.contains(fixture) {
                combined.insert(fixture.to_string());
            }
        }
        assert_eq!(combined, fixtures, "combine matrix drift from manifests");
        assert!(
            workflow.contains("github.event_name == 'pull_request' && '2'"),
            "PR quick run should use 2 seeds"
        );
        assert!(
            workflow.contains("default: \"20\""),
            "workflow_dispatch should keep the 20-seed full run default"
        );
    }

    #[test]
    fn report_serializes_and_renders_markdown() {
        // Keep PlaytestReport import exercised so the feature-gated
        // module stays honest about the report type it consumes.
        let _ = std::mem::size_of::<PlaytestReport>();
        let m = manifest(&[("bug", &["panic"])]);
        let clean = variant("clean", true, &[], vec![], None);
        let bug = variant(
            "bug",
            false,
            &["panic"],
            vec![finding("panic", "world", 7, true)],
            None,
        );
        let report = combine(&m, vec![clean, bug]).unwrap();
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"fixture\":\"demo\""));
        let md = report.to_markdown();
        assert!(md.contains("Oracle rule scoreboard"));
        assert!(md.contains("Authored scenario/invariant rules"));
        assert!(md.contains("| bug | yes |"));
    }

    #[test]
    fn seed_run_artifact_carries_full_learned_stats() {
        let run = SeedRun {
            seed: 1,
            scenario: "battery".into(),
            status: "Pass".into(),
            wall_s: 0.1,
            violation_rules: vec![],
            gating_rules: vec![],
            informational_rules: vec![],
            findings: vec![],
            error: None,
            reach: None,
            learned: Some(bevy_playtest::report::__internal::learned_test_summary()),
        };
        let value = serde_json::to_value(&run).expect("serialize seed run");
        let block = value.get("learned").expect("learned block present");
        for field in [
            "policy",
            "states_seen",
            "states_visited",
            "states_repeated",
            "actions_selected",
            "candidates_tried",
            "updates",
            "attributed_reactions",
            "table_entries",
            "evictions",
        ] {
            assert!(
                block.get(field).is_some(),
                "missing learned.{field}: {block}"
            );
        }
        assert_eq!(block["states_seen"], 2);
        let no_learned = SeedRun {
            learned: None,
            ..run
        };
        let value = serde_json::to_value(&no_learned).expect("serialize seed run");
        assert!(value.get("learned").is_none());
    }
}
