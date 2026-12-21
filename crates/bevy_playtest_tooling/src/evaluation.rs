//! Exploration evaluation: run a game's battery over several seeds with
//! a fixed frame budget and score it against a committed targets file.
//!
//! "Reached" is decided ONLY from the report's independent
//! [`StateTrace`](bevy_playtest::discovery::StateTrace) (state schedules that
//! ran, game resources that changed) — never from the bot's own claims.
//! Targets that cannot be measured generically are kept in the file as
//! `unmeasurable` with the reason, so the gap stays visible.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use bevy_playtest::battery::__tooling::run_with_duration;
use bevy_playtest::battery::{BatteryConfig, BUILTIN_BATTERY};
use bevy_playtest::discovery::StateTrace;

/// A committed per-fixture targets file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TargetsFile {
    pub fixture: String,
    /// Game crate directory (relative to the targets file's repo root):
    /// becomes the child's `CARGO_MANIFEST_DIR`, so assets and the
    /// source scan resolve exactly as under `cargo test`.
    pub manifest_dir: String,
    pub targets: Vec<Target>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Target {
    pub id: String,
    pub description: String,
    pub check: Check,
}

/// How a target is decided from one run's [`StateTrace`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// Every listed state schedule ran at least once.
    Entered(Vec<String>),
    /// The state schedule ran at least `at_least` times.
    EnteredTimes { label: String, at_least: usize },
    /// At least one listed game resource (type-name suffix) changed
    /// after the startup frame.
    ResourceChangedAny(Vec<String>),
    /// The game resource changed in at least `at_least` frames.
    ResourceChangedTimes { resource: String, at_least: u64 },
    /// Every nested check must hold (the reach frame is the latest of
    /// their frames). Used to witness a conjunction such as "entered the
    /// game screen AND changed a setting".
    All(Vec<Check>),
    /// Every nested check must hold AND there must be witness frames for
    /// them that are non-decreasing in the listed order (the reach frame is
    /// the last one). A later occurrence of a repeated check (for example
    /// re-entering `Game` after changing a setting) counts even if an
    /// earlier occurrence happened before the preceding check.
    Ordered(Vec<Check>),
    /// Not decidable generically today; the reason is reported.
    Unmeasurable(String),
}

fn resource_matches<'a>(
    trace: &'a StateTrace,
    suffix: &str,
) -> impl Iterator<Item = &'a bevy_playtest::discovery::ResourceChange> + 'a {
    let suffix = suffix.to_string();
    trace
        .resource_changes
        .iter()
        .filter(move |r| r.name.ends_with(&format!("::{suffix}")) || r.name == suffix)
}

/// All frames at which a leaf check can be witnessed, sorted ascending.
/// `None` means the check is unmeasurable; an empty vector means it never
/// held. Composite checks use their first reach frame as a single witness.
fn witness_frames(check: &Check, trace: &StateTrace) -> Option<Vec<u64>> {
    let mut frames = match check {
        Check::Entered(labels) => {
            let mut per_label: Vec<Vec<u64>> = Vec::with_capacity(labels.len());
            for label in labels {
                let label_frames: Vec<u64> = trace
                    .schedules_run
                    .iter()
                    .filter(|r| &r.label == label)
                    .map(|r| r.frame)
                    .collect();
                if label_frames.is_empty() {
                    return Some(Vec::new());
                }
                per_label.push(label_frames);
            }
            if per_label.is_empty() {
                return Some(Vec::new());
            }
            let completion = per_label
                .iter()
                .filter_map(|f| f.first().copied())
                .max()
                .unwrap_or(0);
            let mut all: Vec<u64> = per_label.into_iter().flatten().collect();
            all.sort_unstable();
            all.into_iter().filter(|f| *f >= completion).collect()
        }
        Check::EnteredTimes { label, at_least } => {
            let all: Vec<u64> = trace
                .schedules_run
                .iter()
                .filter(|r| &r.label == label)
                .map(|r| r.frame)
                .collect();
            if *at_least == 0 || all.len() < *at_least {
                Vec::new()
            } else {
                all[*at_least - 1..].to_vec()
            }
        }
        Check::ResourceChangedAny(names) => {
            let mut all = Vec::new();
            for name in names {
                for r in resource_matches(trace, name) {
                    all.extend(r.change_frames.iter().copied());
                    all.push(r.first_frame);
                    all.push(r.last_frame);
                }
            }
            all.sort_unstable();
            all.dedup();
            all
        }
        Check::ResourceChangedTimes {
            resource: name,
            at_least,
        } => {
            let Some(r) = trace
                .resource_changes
                .iter()
                .find(|r| r.name.ends_with(&format!("::{name}")) || r.name == *name)
            else {
                return Some(Vec::new());
            };
            if *at_least == 0 || r.frames_changed < *at_least {
                Vec::new()
            } else {
                let mut out = Vec::new();
                let start = *at_least as usize - 1;
                if start < r.change_frames.len() {
                    out.extend(r.change_frames[start..].iter().copied());
                }
                // The individual frame history is capped; beyond it the
                // last change is the honest witness (and upper bound).
                if r.frames_changed > r.change_frames.len() as u64 || out.is_empty() {
                    out.push(r.last_frame);
                }
                out
            }
        }
        Check::All(checks) => return all_witness_frames(checks, trace),
        Check::Ordered(checks) => return ordered_witness_frames(checks, trace),
        Check::Unmeasurable(_) => return None,
    };
    frames.sort_unstable();
    frames.dedup();
    Some(frames)
}

/// Frames at which a conjunction can be witnessed: any event frame of a
/// child at or after every child's earliest witness.
fn all_witness_frames(checks: &[Check], trace: &StateTrace) -> Option<Vec<u64>> {
    if checks.is_empty() {
        return Some(Vec::new());
    }
    let mut child_frames = Vec::with_capacity(checks.len());
    for check in checks {
        let frames = witness_frames(check, trace)?;
        if frames.is_empty() {
            return Some(Vec::new());
        }
        child_frames.push(frames);
    }
    let earliest = child_frames
        .iter()
        .filter_map(|frames| frames.first().copied())
        .max()
        .unwrap_or(0);
    let mut frames: Vec<u64> = child_frames
        .into_iter()
        .flatten()
        .filter(|frame| *frame >= earliest)
        .collect();
    frames.sort_unstable();
    frames.dedup();
    Some(frames)
}

/// Frames at which an ordered sequence can complete: greedy earliest
/// witnesses for every check except the last, then all of the last check's
/// witnesses at or after that prefix completion.
fn ordered_witness_frames(checks: &[Check], trace: &StateTrace) -> Option<Vec<u64>> {
    if checks.is_empty() {
        return Some(Vec::new());
    }
    let mut previous: Option<u64> = None;
    for (idx, check) in checks.iter().enumerate() {
        let frames = witness_frames(check, trace)?;
        if frames.is_empty() {
            return Some(Vec::new());
        }
        if idx + 1 == checks.len() {
            return Some(
                frames
                    .into_iter()
                    .filter(|frame| previous.is_none_or(|p| *frame >= p))
                    .collect(),
            );
        }
        let Some(frame) = frames
            .into_iter()
            .find(|frame| previous.is_none_or(|p| *frame >= p))
        else {
            return Some(Vec::new());
        };
        previous = Some(frame);
    }
    unreachable!("non-empty checks returns from the last iteration")
}

/// Outcome of one target on one run: `Some(frame)` when reached.
pub(crate) fn evaluate(check: &Check, trace: &StateTrace) -> Option<Option<u64>> {
    let first_run = |label: &str| {
        trace
            .schedules_run
            .iter()
            .find(|r| r.label == label)
            .map(|r| r.frame)
    };
    let resource = |suffix: &str| {
        trace
            .resource_changes
            .iter()
            .find(|r| r.name.ends_with(&format!("::{suffix}")) || r.name == suffix)
    };
    Some(match check {
        Check::Entered(labels) => labels
            .iter()
            .map(|l| first_run(l))
            .collect::<Option<Vec<u64>>>()
            .and_then(|frames| frames.into_iter().max()),
        Check::EnteredTimes { label, at_least } => {
            let frames: Vec<u64> = trace
                .schedules_run
                .iter()
                .filter(|r| &r.label == label)
                .map(|r| r.frame)
                .collect();
            (frames.len() >= *at_least && *at_least > 0).then(|| frames[*at_least - 1])
        }
        Check::ResourceChangedAny(names) => names
            .iter()
            .flat_map(|n| resource_matches(trace, n))
            .map(|r| r.first_frame)
            .min(),
        Check::ResourceChangedTimes {
            resource: name,
            at_least,
        } => resource(name)
            .filter(|r| r.frames_changed >= *at_least && *at_least > 0)
            .map(|r| {
                // Exact frame of the Nth change when recorded; beyond the
                // kept window, the last change is the honest upper bound.
                r.change_frames
                    .get(*at_least as usize - 1)
                    .copied()
                    .unwrap_or(r.last_frame)
            }),
        Check::All(checks) => {
            let mut frames = Vec::new();
            for check in checks {
                match evaluate(check, trace) {
                    None => return None,
                    Some(None) => return Some(None),
                    Some(Some(frame)) => frames.push(frame),
                }
            }
            frames.into_iter().max()
        }
        Check::Ordered(checks) => ordered_witness_frames(checks, trace)?.into_iter().next(),
        Check::Unmeasurable(_) => return None,
    })
}

/// One target's result across all seeds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TargetResult {
    pub id: String,
    pub description: String,
    /// `None` when the target is unmeasurable.
    pub hits: Option<usize>,
    pub runs: usize,
    /// Median frame of first reach, over the runs that reached it.
    pub median_frame: Option<u64>,
    pub unmeasurable_reason: Option<String>,
}

/// One run (seed) summary.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunSummary {
    pub seed: u64,
    pub status: String,
    pub wall_s: f64,
    pub violation_rules: Vec<String>,
    /// Infrastructure error instead of a report, if any.
    pub error: Option<String>,
    /// The run's raw state trace (the evidence behind every hit).
    pub trace: Option<StateTrace>,
    /// Each finding as "rule (target): detail", first occurrence, capped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<String>,
    /// The explorer bot's per-run input coverage (`BotType::Explorer` runs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<bevy_playtest::report::CoverageSummary>,
    /// Learned novelty policy statistics (`bot.policy = "learned"` explorer
    /// runs only): threaded through from the report so evaluation artifacts
    /// expose states seen/visited, updates, candidates tried and table stats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learned: Option<bevy_playtest::report::LearnedSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Evaluation {
    pub fixture: String,
    pub frames: u64,
    pub seeds: Vec<u64>,
    pub runs: Vec<RunSummary>,
    pub targets: Vec<TargetResult>,
}

/// Run `binary` once per seed for `frames` frames and score `targets`
/// with the default scheduler policy.
pub fn run_evaluation(
    targets: &TargetsFile,
    repo_root: &Path,
    binary: &str,
    seeds: &[u64],
    frames: u64,
) -> Evaluation {
    run_evaluation_with_policy(
        targets,
        repo_root,
        binary,
        seeds,
        frames,
        bevy_playtest::scenario::BotPolicy::Scheduler,
    )
}

/// Run `binary` once per seed with an explicit explorer policy applied
/// through the external `bot_overrides` layer (the default scheduler
/// emits no override layer, keeping default reports untouched).
pub fn run_evaluation_with_policy(
    targets: &TargetsFile,
    repo_root: &Path,
    binary: &str,
    seeds: &[u64],
    frames: u64,
    policy: bevy_playtest::scenario::BotPolicy,
) -> Evaluation {
    let tps = bevy_playtest::plugin::battery_scenario()
        .map(|s| s.tps)
        .unwrap_or(60)
        .max(1);
    let duration_s = frames as f32 / tps as f32;
    let manifest_dir: PathBuf = repo_root.join(&targets.manifest_dir);
    // The child (and the battery's source scan) resolve the game crate
    // through CARGO_MANIFEST_DIR, and the battery mirrors the CURRENT
    // directory into the child's working directory, so games reading
    // `./assets/...` directly need it to be the game crate, exactly as
    // under `cargo test`.
    //
    // Resolve the binary BEFORE changing directory (callers pass paths
    // relative to the repo root).
    let binary = std::fs::canonicalize(binary)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| binary.to_string());
    let binary = binary.as_str();
    // Both are restored when this function returns OR panics, so callers'
    // relative paths (e.g. `--json-out`) and their own CARGO_MANIFEST_DIR
    // are untouched afterwards.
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
        eprintln!(
            "bevy_playtest_eval: cannot enter {}: {e}",
            manifest_dir.display()
        );
    }

    let mut traces: Vec<Option<StateTrace>> = Vec::new();
    let mut runs = Vec::new();
    for &seed in seeds {
        let start = std::time::Instant::now();
        let result = run_with_duration(
            &BatteryConfig {
                binary: binary.to_string(),
                scenario: BUILTIN_BATTERY.to_string(),
                timeout_secs: 900,
                seed_override: Some(seed),
                params_override: bevy_playtest::scenario::policy_overrides(policy),
            },
            Some(duration_s),
        );
        let wall_s = start.elapsed().as_secs_f64();
        match result {
            Ok(report) => {
                runs.push(RunSummary {
                    seed,
                    status: format!("{:?}", report.status),
                    wall_s,
                    violation_rules: report
                        .violation_rules()
                        .iter()
                        .map(|r| r.to_string())
                        .collect(),
                    error: None,
                    findings: report
                        .violations
                        .iter()
                        .take(20)
                        .map(|v| format!("{} ({}): {}", v.rule, v.target, v.detail))
                        .collect(),
                    trace: report.state_trace.clone(),
                    coverage: report.coverage.clone(),
                    learned: report.learned.clone(),
                });
                traces.push(report.state_trace);
            }
            Err(e) => {
                runs.push(RunSummary {
                    seed,
                    status: "error".to_string(),
                    wall_s,
                    violation_rules: vec![],
                    error: Some(e.to_string()),
                    findings: vec![],
                    trace: None,
                    coverage: None,
                    learned: None,
                });
                traces.push(None);
            }
        }
    }

    let results = targets
        .targets
        .iter()
        .map(|t| {
            if let Check::Unmeasurable(reason) = &t.check {
                return TargetResult {
                    id: t.id.clone(),
                    description: t.description.clone(),
                    hits: None,
                    runs: traces.len(),
                    median_frame: None,
                    unmeasurable_reason: Some(reason.clone()),
                };
            }
            let mut frames: Vec<u64> = traces
                .iter()
                .filter_map(|tr| tr.as_ref().and_then(|tr| evaluate(&t.check, tr).flatten()))
                .collect();
            frames.sort_unstable();
            TargetResult {
                id: t.id.clone(),
                description: t.description.clone(),
                hits: Some(frames.len()),
                runs: traces.len(),
                median_frame: frames.get(frames.len() / 2).copied(),
                unmeasurable_reason: None,
            }
        })
        .collect();

    Evaluation {
        fixture: targets.fixture.clone(),
        frames,
        seeds: seeds.to_vec(),
        runs,
        targets: results,
    }
}

impl Evaluation {
    /// Markdown table for humans (CI step summary).
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "### {} — {} frames × {} seeds\n\n| Target | Hits | Median frame | Description |\n|---|---|---|---|\n",
            self.fixture,
            self.frames,
            self.seeds.len()
        );
        for t in &self.targets {
            let hits = match (t.hits, &t.unmeasurable_reason) {
                (Some(h), _) => format!("{h}/{}", t.runs),
                (None, _) => "unmeasurable".to_string(),
            };
            let median = t
                .median_frame
                .map(|f| f.to_string())
                .unwrap_or_else(|| "—".into());
            let desc = match &t.unmeasurable_reason {
                Some(r) => format!("{} ({r})", t.description),
                None => t.description.clone(),
            };
            out.push_str(&format!("| {} | {hits} | {median} | {desc} |\n", t.id));
        }
        let errors: Vec<String> = self
            .runs
            .iter()
            .filter_map(|r| r.error.as_ref().map(|e| format!("seed {}: {e}", r.seed)))
            .collect();
        let wall: f64 = self.runs.iter().map(|r| r.wall_s).sum();
        out.push_str(&format!("\nWall time: {wall:.0}s total.\n"));
        if !errors.is_empty() {
            out.push_str(&format!("\n**Run errors:** {}\n", errors.join("; ")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_playtest::discovery::{ResourceChange, ScheduleRun};

    fn trace() -> StateTrace {
        StateTrace {
            schedules_run: vec![
                ScheduleRun {
                    frame: 0,
                    label: "OnEnter(Menu)".into(),
                },
                ScheduleRun {
                    frame: 40,
                    label: "OnEnter(Game)".into(),
                },
                ScheduleRun {
                    frame: 90,
                    label: "OnEnter(Menu)".into(),
                },
            ],
            schedules_never_run: vec!["OnEnter(Secret)".into()],
            resource_changes: vec![ResourceChange {
                name: "fixture_game_menu::Volume".into(),
                first_frame: 55,
                last_frame: 70,
                frames_changed: 3,
                change_frames: vec![55, 60, 70],
            }],
            notes: vec![],
            state_coverage: None,
        }
    }

    #[test]
    fn checks_decide_from_the_trace() {
        let t = trace();
        let entered = Check::Entered(vec!["OnEnter(Menu)".into(), "OnEnter(Game)".into()]);
        assert_eq!(evaluate(&entered, &t), Some(Some(40)));
        let missing = Check::Entered(vec!["OnEnter(Secret)".into()]);
        assert_eq!(evaluate(&missing, &t), Some(None));
        let twice = Check::EnteredTimes {
            label: "OnEnter(Menu)".into(),
            at_least: 2,
        };
        assert_eq!(evaluate(&twice, &t), Some(Some(90)));
        let changed = Check::ResourceChangedAny(vec!["DisplayQuality".into(), "Volume".into()]);
        assert_eq!(evaluate(&changed, &t), Some(Some(55)));
        let times = Check::ResourceChangedTimes {
            resource: "Volume".into(),
            at_least: 4,
        };
        assert_eq!(evaluate(&times, &t), Some(None));
        let conjunction = Check::All(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::ResourceChangedAny(vec!["Volume".into()]),
        ]);
        assert_eq!(evaluate(&conjunction, &t), Some(Some(55)));
        let missing_conjunction = Check::All(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::Entered(vec!["OnEnter(Secret)".into()]),
        ]);
        assert_eq!(evaluate(&missing_conjunction, &t), Some(None));
        let ordered = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Menu)".into()]),
            Check::ResourceChangedAny(vec!["Volume".into()]),
        ]);
        assert_eq!(evaluate(&ordered, &t), Some(Some(55)));
        let wrong_order = Check::Ordered(vec![
            Check::ResourceChangedAny(vec!["Volume".into()]),
            Check::Entered(vec!["OnEnter(Game)".into()]),
        ]);
        assert_eq!(evaluate(&wrong_order, &t), Some(None));
        assert_eq!(evaluate(&Check::Unmeasurable("x".into()), &t), None);
    }

    #[test]
    fn ordered_accepts_a_later_occurrence_of_the_second_check() {
        let mut t = trace();
        t.schedules_run.push(ScheduleRun {
            frame: 100,
            label: "OnEnter(Game)".into(),
        });
        let ordered = Check::Ordered(vec![
            Check::ResourceChangedAny(vec!["Volume".into()]),
            Check::Entered(vec!["OnEnter(Game)".into()]),
        ]);
        assert_eq!(
            evaluate(&ordered, &t),
            Some(Some(100)),
            "a setting change at 55 followed by re-entering Game at 100 is ordered"
        );
        t.schedules_run.pop();
        assert_eq!(evaluate(&ordered, &t), Some(None));
    }

    #[test]
    fn ordered_sees_later_witnesses_inside_nested_composites() {
        let mut t = trace();
        t.schedules_run.push(ScheduleRun {
            frame: 100,
            label: "OnEnter(Game)".into(),
        });
        let nested_ordered = Check::Ordered(vec![
            Check::ResourceChangedAny(vec!["Volume".into()]),
            Check::Ordered(vec![
                Check::Entered(vec!["OnEnter(Menu)".into()]),
                Check::Entered(vec!["OnEnter(Game)".into()]),
            ]),
        ]);
        assert_eq!(evaluate(&nested_ordered, &t), Some(Some(100)));

        let nested_all = Check::Ordered(vec![
            Check::ResourceChangedAny(vec!["Volume".into()]),
            Check::All(vec![
                Check::Entered(vec!["OnEnter(Menu)".into()]),
                Check::Entered(vec!["OnEnter(Game)".into()]),
            ]),
        ]);
        assert_eq!(
            evaluate(&nested_all, &t),
            Some(Some(90)),
            "the repeated Menu run at 90 is a later witness of the All"
        );
    }

    #[test]
    fn ordered_uses_repeated_resource_changes() {
        let mut t = trace();
        t.schedules_run.push(ScheduleRun {
            frame: 65,
            label: "OnEnter(Game)".into(),
        });
        let repeated_any = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::ResourceChangedAny(vec!["Volume".into()]),
        ]);
        // First Game is 40 (change at 55), but a Game at 65 must be able to
        // match the later change at 70. Test with only the 65 Game.
        let mut only_late_game = t.clone();
        only_late_game
            .schedules_run
            .retain(|r| !(r.label == "OnEnter(Game)" && r.frame == 40));
        assert_eq!(evaluate(&repeated_any, &only_late_game), Some(Some(70)));

        let repeated_times = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::ResourceChangedTimes {
                resource: "Volume".into(),
                at_least: 2,
            },
        ]);
        let mut two_changes = only_late_game.clone();
        two_changes.resource_changes[0].frames_changed = 3;
        assert_eq!(evaluate(&repeated_times, &two_changes), Some(Some(70)));
    }

    #[test]
    fn resource_changed_any_collects_all_suffix_matching_resources() {
        let mut t = trace();
        t.schedules_run
            .retain(|r| !(r.label == "OnEnter(Game)" && r.frame == 40));
        let mut first = t.resource_changes[0].clone();
        first.name = "game::Volume".into();
        first.first_frame = 80;
        first.last_frame = 80;
        first.frames_changed = 1;
        first.change_frames = vec![80];
        let mut second = first.clone();
        second.name = "ui::Volume".into();
        second.first_frame = 30;
        second.last_frame = 30;
        second.change_frames = vec![30];
        t.resource_changes = vec![first, second];
        t.schedules_run.push(ScheduleRun {
            frame: 50,
            label: "OnEnter(Game)".into(),
        });

        let any = Check::ResourceChangedAny(vec!["Volume".into()]);
        assert_eq!(
            evaluate(&any, &t),
            Some(Some(30)),
            "the earliest matching resource wins"
        );
        let ordered = Check::Ordered(vec![Check::Entered(vec!["OnEnter(Game)".into()]), any]);
        assert_eq!(
            evaluate(&ordered, &t),
            Some(Some(80)),
            "the later matching resource is still a witness after frame 50"
        );
    }

    #[test]
    fn ordered_propagates_unmeasurable_nested_checks() {
        let t = trace();
        let ordered = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Menu)".into()]),
            Check::Unmeasurable("cannot decide".into()),
        ]);
        assert_eq!(evaluate(&ordered, &t), None);
    }

    #[test]
    fn resource_changed_times_includes_last_frame_past_capped_history() {
        let mut t = trace();
        t.resource_changes[0] = ResourceChange {
            name: "fixture_game_menu::Volume".into(),
            first_frame: 1,
            last_frame: 200,
            frames_changed: 100,
            change_frames: (1..=64).collect(),
        };
        t.schedules_run
            .retain(|r| !(r.label == "OnEnter(Game)" && r.frame == 40));
        t.schedules_run.push(ScheduleRun {
            frame: 100,
            label: "OnEnter(Game)".into(),
        });
        let ordered = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::ResourceChangedTimes {
                resource: "Volume".into(),
                at_least: 64,
            },
        ]);
        assert_eq!(evaluate(&ordered, &t), Some(Some(200)));

        let beyond = Check::Ordered(vec![
            Check::Entered(vec!["OnEnter(Game)".into()]),
            Check::ResourceChangedTimes {
                resource: "Volume".into(),
                at_least: 80,
            },
        ]);
        assert_eq!(evaluate(&beyond, &t), Some(Some(200)));
    }

    #[test]
    fn suffix_match_does_not_match_partial_type_names() {
        let t = trace();
        let partial = Check::ResourceChangedAny(vec!["lume".into()]);
        assert_eq!(evaluate(&partial, &t), Some(None));
    }

    #[test]
    fn run_summary_artifact_carries_full_learned_stats() {
        let learned = bevy_playtest::report::__internal::learned_test_summary();
        let run = RunSummary {
            seed: 1,
            status: "Pass".into(),
            wall_s: 0.1,
            violation_rules: vec![],
            error: None,
            trace: None,
            findings: vec![],
            coverage: None,
            learned: Some(learned),
        };
        let value = serde_json::to_value(&run).expect("serialize run summary");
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
        assert_eq!(block["states_visited"], 1);
        assert_eq!(block["candidates_tried"], 1);
        assert_eq!(block["attributed_reactions"], 1);

        let no_learned = RunSummary {
            learned: None,
            ..run
        };
        let value = serde_json::to_value(&no_learned).expect("serialize run summary");
        assert!(
            value.get("learned").is_none(),
            "scheduler/error runs omit the additive block"
        );
    }
}
