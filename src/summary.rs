//! Readable end-of-run summary: a compact, plain-ASCII aggregate of a
//! [`PlaytestReport`] that the battery parent always renders by default.
//!
//! The summary answers three questions from the report alone:
//! - **Explored**: states entered of declared reflected state variants,
//!   candidates tried/seen by evidence tier, screens/places reached, and
//!   bounded never-reached/never-tried lists.
//! - **Oracles**: one line per oracle family, with held / fired (count,
//!   first frame) / not applicable (and why), clearly separating gating
//!   from informational findings.
//! - **Verdict**: outcome (PASS / GAME_FAILURE / CRASH / CONFIG_REJECTED /
//!   INCONCLUSIVE), seeds, frames, wall time, and where the full JSON
//!   report lives.
//!
//! The battery parent writes each run's summary and report JSON into a
//! unique per-run directory under [`ARTIFACT_DIR`]
//! (`run-<pid>-<nanos>-<seq>/{summary.md,report.json}`), atomically,
//! and prints one short line naming this run's summary path (visible on
//! failure). The same summary is included in failure panic messages.
//! Unique per-run paths keep parallel tests and seed sweeps race-free and
//! preserve every run. Passing-test stdout is captured by libtest, so the
//! printed path and stable files are the default discovery path under
//! plain `cargo test`.
//!
//! Absence doctrine: a section whose report field is absent/empty is
//! described as not applicable / not recorded with a reason, never
//! fabricated as zero. Rendering is pure (same report + scenario + seeds
//! + report path, same bytes), pure ASCII, and bounded per list.

use crate::state::PlaytestReport;

/// Parent-side opt-out knob. Default behavior is ON; set to `0` to
/// silence the battery parent's summary file/line (verdicts and failure
/// messages are unaffected). The game child never sees this variable.
pub const ENV_SUMMARY: &str = "BEVY_PLAYTEST_SUMMARY";

/// Directory under which each battery run writes its own unique
/// artifact directory (`run-<pid>-<nanos>-<seq>/summary.md` and
/// `report.json`), relative to the test process's working directory.
/// Per-run directories make parallel tests and sweeps race-free and
/// keep every run's summary/history instead of overwriting one path.
pub const ARTIFACT_DIR: &str = "target/bevy_playtest";

/// Rows per list cap inside the summary (counts stay complete).
const ROW_CAP: usize = 12;

/// Whether the parent-side summary output is enabled (default: yes;
/// only an explicit `0` disables it).
pub fn requested() -> bool {
    std::env::var_os(ENV_SUMMARY).is_none_or(|v| v != std::ffi::OsStr::new("0"))
}

/// Compatibility seam: returns the compact summary when output is
/// requested (the default), `None` only when explicitly disabled.
pub fn emit(report: &PlaytestReport, scenario: &str, seed: Option<u64>) -> Option<String> {
    if requested() {
        Some(render_summary(report, scenario, seed))
    } else {
        None
    }
}

/// Render a report's compact human summary with a single optional seed
/// override. Pure: same inputs, same bytes.
pub fn render_summary(report: &PlaytestReport, scenario: &str, seed: Option<u64>) -> String {
    let seeds: Vec<u64> = seed.into_iter().collect::<Vec<_>>();
    let seeds = if seeds.is_empty() {
        report.effective_seeds.clone()
    } else {
        seeds
    };
    render_summary_with(
        report,
        scenario,
        &seeds,
        report
            .battery_report_path
            .as_deref()
            .unwrap_or("(no stable report file for this run)"),
    )
}

/// Render the compact first-10-lines stderr outcome block for a takeover
/// run or failure. Pure: same report + context, same lines.
#[cfg(feature = "takeover")]
pub fn render_outcome_stderr(report: &PlaytestReport, rerun: Option<&str>) -> Vec<String> {
    use crate::enums::PlaytestStatus;
    let outcome = report.status.to_string();
    let (first_unmet, observed, tick) = match &report.status {
        PlaytestStatus::Pass => (
            "(none)".to_string(),
            "(none)".to_string(),
            report.frame_count,
        ),
        PlaytestStatus::GameFailure {
            first_unmet,
            tick,
            observed,
            ..
        } => (
            first_unmet.clone().unwrap_or_else(|| "(none)".to_string()),
            observed
                .clone()
                .unwrap_or_else(|| "(unavailable)".to_string()),
            tick.unwrap_or(report.frame_count),
        ),
        PlaytestStatus::Crash { message, .. } => (
            "(none)".to_string(),
            message
                .clone()
                .or_else(|| report.error.clone())
                .unwrap_or_else(|| "(unavailable)".to_string()),
            report.frame_count,
        ),
        PlaytestStatus::ConfigRejected { errors } => (
            "(none)".to_string(),
            if errors.is_empty() {
                report
                    .error
                    .clone()
                    .unwrap_or_else(|| "(unavailable)".to_string())
            } else {
                errors.join("; ")
            },
            report.frame_count,
        ),
        PlaytestStatus::Inconclusive { reason } => {
            ("(none)".to_string(), reason.clone(), report.frame_count)
        }
    };
    let last_input = match &report.status {
        PlaytestStatus::GameFailure {
            last_input: Some(last),
            ..
        } => last.clone(),
        _ => report
            .last_input_text()
            .unwrap_or_else(|| "(none)".to_string()),
    };
    let one_line = |s: &str| s.replace(['\n', '\r'], " ");
    vec![
        format!("bevy_playtest: outcome: {outcome}"),
        format!("bevy_playtest: first_unmet: {}", one_line(&first_unmet)),
        format!("bevy_playtest: observed: {}", one_line(&observed)),
        format!("bevy_playtest: tick: {tick}"),
        format!("bevy_playtest: last_input: {}", one_line(&last_input)),
        format!(
            "bevy_playtest: rerun: {}",
            one_line(rerun.unwrap_or("(unavailable)"))
        ),
    ]
}

/// Render with the full effective seed list and the report path the
/// battery parent actually wrote. Pure and testable.
pub fn render_summary_with(
    report: &PlaytestReport,
    scenario: &str,
    seeds: &[u64],
    report_path: &str,
) -> String {
    let seeds: Vec<u64> = if seeds.is_empty() && !report.effective_seeds.is_empty() {
        report.effective_seeds.clone()
    } else {
        seeds.to_vec()
    };
    let mut out = String::new();
    out.push_str(&format!("playtest summary: {scenario}\n"));
    render_explored(&mut out, report);
    render_explore_captures(&mut out, report);
    render_oracles(&mut out, report);
    render_diagnostics(&mut out, report);
    render_verdict(&mut out, report, &seeds, report_path);
    out
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "n/a (0 denominator)".to_string()
    } else {
        format!("{:.1}%", (n as f64 * 100.0) / d as f64)
    }
}

fn short_type_path(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

fn bounded_list(items: &[String], total: usize) -> String {
    let shown: Vec<String> = items.iter().take(ROW_CAP).cloned().collect();
    let more_known = total.saturating_sub(shown.len());
    if more_known > 0 {
        format!(
            "{} (+{} more; see report JSON)",
            shown.join(", "),
            more_known
        )
    } else {
        shown.join(", ")
    }
}

fn render_explored(out: &mut String, report: &PlaytestReport) {
    out.push_str("Explored:\n");
    render_states(out, report);
    render_candidates(out, report);
    render_places(out, report);
}

fn render_states(out: &mut String, report: &PlaytestReport) {
    let Some(cov) = report
        .state_trace
        .as_ref()
        .and_then(|trace| trace.state_coverage.as_ref())
    else {
        let has_states = report.state_trace.as_ref().is_some_and(|trace| {
            !trace.schedules_run.is_empty() || !trace.schedules_never_run.is_empty()
        });
        if report.state_trace.is_none() {
            out.push_str("  states entered: not recorded (run did not complete)\n");
        } else if has_states {
            out.push_str(
                "  states entered: not evaluable through reflection (state enum is not registered; add #[derive(Reflect)] + App::register_type_state::<S>())\n",
            );
        } else {
            out.push_str(
                "  states entered: not applicable (no declared bevy_state states observed)\n",
            );
        }
        return;
    };
    let declared: usize = cov.by_state.iter().map(|s| s.declared_variants.len()).sum();
    let entered: usize = cov.by_state.iter().map(|s| s.entered_variants.len()).sum();
    out.push_str(&format!(
        "  states entered: {entered}/{declared} declared variants ({}) [{}]\n",
        pct(entered, declared),
        if cov.by_state.is_empty() {
            "no reflected state enums".to_string()
        } else {
            "denominator = reflected variant lists".to_string()
        }
    ));
    for (i, state) in cov.by_state.iter().enumerate() {
        if i == ROW_CAP {
            out.push_str(&format!(
                "    ... {} more reflected state enums (see report JSON)\n",
                cov.by_state.len() - ROW_CAP
            ));
            break;
        }
        let entered_names = if state.entered_variants.is_empty() {
            "none".to_string()
        } else {
            state.entered_variants.join(", ")
        };
        out.push_str(&format!(
            "    {}: {}/{} entered [{}] ({})",
            short_type_path(&state.state_type),
            state.entered_variants.len(),
            state.declared_variants.len(),
            entered_names,
            pct(state.entered_variants.len(), state.declared_variants.len()),
        ));
        if !state.never_entered.is_empty() {
            out.push_str(&format!(
                "; never reached: {}",
                bounded_list(&state.never_entered, state.never_entered.len())
            ));
        }
        out.push('\n');
    }
    for note in cov.notes.iter().take(ROW_CAP) {
        out.push_str(&format!("    note: {note}\n"));
    }
}

fn render_candidates(out: &mut String, report: &PlaytestReport) {
    let Some(cov) = &report.coverage else {
        out.push_str("  candidates tried: not applicable (not an explorer run)\n");
        return;
    };
    out.push_str(&format!(
        "  candidates tried: {}/{} seen ({}) [{} reacted of {}]\n",
        cov.candidates_tried,
        cov.candidates_seen,
        pct(cov.candidates_tried, cov.candidates_seen),
        cov.candidates_reacted,
        cov.candidates_seen,
    ));
    if cov.by_evidence.is_empty() {
        out.push_str("    by evidence tier: not recorded\n");
    } else {
        out.push_str("    by evidence tier (tried/seen, denominator = seen in tier):\n");
        for row in &cov.by_evidence {
            if row.seen == 0 {
                continue;
            }
            out.push_str(&format!(
                "      {}: {}/{} tried ({}) [{} reacted, {} never tried]\n",
                row.evidence,
                row.tried,
                row.seen,
                pct(row.tried, row.seen),
                row.reacted,
                row.never_tried,
            ));
        }
    }
    if cov.candidates_never_tried > 0 {
        if cov.never_tried.is_empty() {
            out.push_str(&format!(
                "    never tried candidates: {} total (sample omitted in report)\n",
                cov.candidates_never_tried
            ));
        } else {
            out.push_str(&format!(
                "    never tried candidates ({} total): {}\n",
                cov.candidates_never_tried,
                bounded_list(&cov.never_tried, cov.candidates_never_tried)
            ));
        }
    }
    if !cov.input_kinds_exercised.is_empty() || !cov.input_kinds_never_exercised.is_empty() {
        let exercised = if cov.input_kinds_exercised.is_empty() {
            "none".to_string()
        } else {
            cov.input_kinds_exercised.join(", ")
        };
        let never = if cov.input_kinds_never_exercised.is_empty() {
            "none".to_string()
        } else {
            cov.input_kinds_never_exercised.join(", ")
        };
        out.push_str(&format!("    input kinds exercised: {exercised}\n"));
        out.push_str(&format!("    input kinds never exercised: {never}\n"));
    }
    if let Some(learned) = &report.learned {
        out.push_str(&format!(
            "    learned policy: {} states seen / {} visited ({} repeats), \n      {} actions selected across {} candidates, {} updates ({} attributed), \n      table {}/{} entries ({} evicted), cell {} decay {} frames\n",
            learned.states_seen,
            learned.states_visited,
            learned.states_repeated,
            learned.actions_selected,
            learned.candidates_tried,
            learned.updates,
            learned.attributed_reactions,
            learned.table_entries,
            learned.states_seen.max(learned.table_entries),
            learned.evictions,
            learned.place_quantization_cell,
            learned.decay_frames,
        ));
    }
}

fn render_places(out: &mut String, report: &PlaytestReport) {
    let mut lines: Vec<String> = Vec::new();
    if let Some(cov) = &report.coverage {
        lines.push(format!("screens reached: {}", cov.places_reached));
    }
    if let Some(arc) = &report.archive {
        lines.push(format!(
            "places reached: {} seen, {} explored, {} archived, {} dropped as too long",
            arc.places_seen, arc.places_explored, arc.places_archived, arc.dropped_too_long,
        ));
    }
    if lines.is_empty() {
        out.push_str("  screens/places reached: not recorded (not an explorer run)\n");
    } else {
        for line in lines {
            out.push_str(&format!("  {line}\n"));
        }
    }
}

struct Family {
    name: &'static str,
    rules: &'static [&'static str],
}

const CORE_FAMILIES: &[Family] = &[
    Family {
        name: "bounds & finite transforms",
        rules: &["nodes_in_bounds", "finite_transforms"],
    },
    Family {
        name: "progress liveness",
        rules: &[
            "stalled_progress",
            "stalled_progress_advisory",
            "progress_surface_empty",
            "window_unelapsed",
        ],
    },
    Family {
        name: "panic",
        rules: &["panic"],
    },
    Family {
        name: "system errors",
        rules: &["system_error"],
    },
    Family {
        name: "logs",
        rules: &[
            "log_error",
            "log_warn",
            "log_capture_lost",
            "log_bridge_lost",
            "log_level_tampered",
        ],
    },
    Family {
        name: "input delivery",
        rules: &["input_undelivered", "cursor_teleport"],
    },
    Family {
        name: "structural audits",
        rules: &["unconsumed_messages", "unconsumed_messages_blind"],
    },
    Family {
        name: "replay determinism",
        rules: &["replay_divergence"],
    },
    Family {
        name: "run guards",
        rules: &[
            "vacuous_run",
            "vacuous_invariant",
            "hierarchy_absent",
            "unjudgeable_parent",
            "oracle_error",
            "scenario_error",
            "config_error",
            "lint_finding",
        ],
    },
];

const INVARIANT_RULES: &[&str] = &[
    "resource_check",
    "stagnant_resource",
    "component_check",
    "pairwise_separation",
    "derived_transform_consistency",
    "forbidden_region",
    "entity_stagnation",
    "eventually_enters",
    "eventually_enters_advisory",
    "entity_containment",
    "tracks",
    "growing_since",
    "response",
    "stays",
    "declared_reset",
    "action_effect",
    "spawn_safety",
    "dangling_entity_ref",
    "structure_clearance",
];

fn run_completed_evidence(report: &PlaytestReport) -> bool {
    report.state_trace.is_some()
        || report.capability_census.is_some()
        || report.finding_summary.is_some()
        || report.issue_gate.is_some()
}

/// Explore auto-captures: one compact presence line when the run
/// produced any (K landed / L attempted, outdir pointer). Absent
/// entirely when none were attempted - the additive convention;
/// absence never claims "configured off", it just means this run
/// has nothing to show.
fn render_explore_captures(out: &mut String, report: &PlaytestReport) {
    let rows: Vec<&crate::state::ReportCapture> = report
        .captures
        .iter()
        .filter(|c| {
            c.tag.starts_with("explore_")
                && c.caption
                    .as_deref()
                    .is_some_and(|c| c.starts_with("explore auto-capture"))
        })
        .collect();
    // Issued count (r1 BLOCKER 3 fold): the denominator is what
    // the driver ENQUEUED, not what survived to a row -- a shot
    // whose readback raced the run end leaves no row at all, so
    // a rows-only denominator would launder the loss (7/7 while
    // 8 were issued). `explore_captures_issued` carries the
    // truth; the rows-only fallback serves legacy reports written
    // before the field existed.
    let issued = report
        .explore_captures_issued
        .map(|n| n as usize)
        .unwrap_or(rows.len())
        .max(rows.len());
    if issued == 0 {
        return;
    }
    let landed = rows.iter().filter(|c| c.png_file_name.is_some()).count();
    let outdir = rows
        .iter()
        .find_map(|c| c.outdir.clone())
        .unwrap_or_default();
    let lost = issued - landed;
    out.push_str(&format!(
        "explore captures: {landed}/{issued} landed (PNGs in {}){}\n",
        if outdir.is_empty() {
            "(unavailable)"
        } else {
            &outdir
        },
        if lost > 0 {
            format!(" [note: {lost} issued shot(s) did not land before run end]")
        } else {
            String::new()
        }
    ));
}

fn render_oracles(out: &mut String, report: &PlaytestReport) {
    out.push_str("Oracles:\n");
    let ctx = report.escalation_context;
    let completed = run_completed_evidence(report);
    for family in CORE_FAMILIES {
        let (applicable, reason) = match family.name {
            "bounds & finite transforms" => (
                completed || has_any_rule(report, family.rules),
                "run did not complete; oracle outcome not recorded",
            ),
            "progress liveness" => (
                !report.progress_samples.is_empty() || has_any_rule(report, family.rules),
                "progress monitoring off or no samples recorded",
            ),
            "panic" => (
                completed || report.metrics.crash_detected || has_any_rule(report, family.rules),
                "run did not complete; panic capture not recorded",
            ),
            "system errors" => (
                completed || has_any_rule(report, family.rules),
                "run did not complete; system-error capture not recorded",
            ),
            "logs" => (
                report.log_capture_available == Some(true)
                    || report.log_bridge_available == Some(true)
                    || has_any_rule(report, family.rules),
                "log capture/bridge not active/attested (mechanism off, lost, or pre-field report)",
            ),
            "input delivery" => (
                !report.input_trace.is_empty()
                    || !report.action_log.is_empty()
                    || has_any_rule(report, family.rules),
                "no injected inputs recorded",
            ),
            "structural audits" => (
                completed || has_any_rule(report, family.rules),
                "run did not complete; structural audit not recorded",
            ),
            "replay determinism" => (
                has_any_rule(report, family.rules),
                "replay certification withdrawn",
            ),
            "run guards" => (
                completed || has_any_rule(report, family.rules),
                "run did not complete; guard outcome not recorded",
            ),
            _ => (
                completed,
                "run did not complete; oracle outcome not recorded",
            ),
        };
        let special_reason: Option<&str> = None;
        out.push_str(&render_family(
            report,
            family.name,
            family.rules,
            applicable,
            reason,
            special_reason,
            ctx,
        ));
    }
    out.push_str(&render_family(
        report,
        "captures",
        &["capture_unfulfilled", "capture_clear_trap"],
        !report.captures.is_empty()
            || has_any_rule(report, &["capture_unfulfilled", "capture_clear_trap"]),
        "no captures authored/landed or capture feature off",
        None,
        ctx,
    ));
    render_authored_invariants(out, report, ctx);
}

fn has_any_rule(report: &PlaytestReport, rules: &[&str]) -> bool {
    report
        .violations
        .iter()
        .any(|v| rules.iter().any(|r| *r == v.rule.as_str()))
}

fn render_family(
    report: &PlaytestReport,
    name: &str,
    rules: &[&str],
    applicable: bool,
    not_applicable_reason: &str,
    special_reason: Option<&str>,
    ctx: crate::state::EscalationContext,
) -> String {
    let mut gating: Vec<&crate::state::ViolationEntry> = Vec::new();
    let mut informational: Vec<&crate::state::ViolationEntry> = Vec::new();
    for v in &report.violations {
        if !rules.iter().any(|r| *r == v.rule.as_str()) {
            continue;
        }
        if informational_under(ctx, v.rule.as_str(), v.phase.as_deref()) {
            informational.push(v);
        } else {
            gating.push(v);
        }
    }
    let held = report
        .held_invariants
        .iter()
        .filter(|h| rules.iter().any(|r| *r == h.rule))
        .count();
    let mut parts = Vec::new();
    if !gating.is_empty() {
        parts.push(format_fired("gating", &gating));
    }
    if !informational.is_empty() {
        parts.push(format_fired("informational", &informational));
    }
    if held > 0 {
        let info = rules.iter().all(|r| informational_under(ctx, r, None));
        parts.push(format!(
            "held {held} ({})",
            if info { "informational" } else { "gating" }
        ));
    }
    if parts.is_empty() {
        if let Some(reason) = special_reason {
            parts.push(reason.to_string());
        } else if applicable {
            let info = rules.iter().all(|r| informational_under(ctx, r, None));
            parts.push(format!(
                "held ({})",
                if info { "informational" } else { "gating" }
            ));
        } else {
            parts.push(format!("not applicable ({not_applicable_reason})"));
        }
    }
    format!("  {name}: {}\n", parts.join("; "))
}

fn render_diagnostics(out: &mut String, report: &PlaytestReport) {
    out.push_str("Diagnostics:\n");
    let frozen: Vec<&crate::state::ViolationEntry> = report
        .diagnostics
        .iter()
        .filter(|v| v.rule == "frozen_world" || v.rule == "frozen_world_idle")
        .collect();
    let runaway: Vec<&crate::state::ViolationEntry> = report
        .diagnostics
        .iter()
        .filter(|v| v.rule == "nodes_in_bounds")
        .collect();
    let completed = run_completed_evidence(report);
    if frozen.is_empty() {
        out.push_str(&format!(
            "  frozen world: {}\n",
            if completed {
                "diagnostic held (no frozen-world advisory)"
            } else {
                "not applicable (run did not complete)"
            }
        ));
    } else {
        out.push_str(&format!(
            "  frozen world: {}\n",
            format_fired("diagnostic", &frozen)
        ));
    }
    if runaway.is_empty() {
        out.push_str(&format!(
            "  runaway geometry: {}\n",
            if completed {
                "diagnostic held (no runaway advisory)"
            } else {
                "not applicable (run did not complete)"
            }
        ));
    } else {
        out.push_str(&format!(
            "  runaway geometry: {}\n",
            format_fired("diagnostic", &runaway)
        ));
    }
    match &report.coverage {
        Some(cov) => out.push_str(&format!(
            "  explorer coverage: diagnostic recorded ({} places, {}/{} candidates tried)\n",
            cov.places_reached, cov.candidates_tried, cov.candidates_seen
        )),
        None => out.push_str("  explorer coverage: not applicable (no explorer run)\n"),
    }
}

fn format_fired(grade: &str, entries: &[&crate::state::ViolationEntry]) -> String {
    let occurrences: u64 = entries.iter().map(|v| v.count).sum();
    let first = entries.iter().map(|v| v.first_frame).min().unwrap_or(0);
    format!(
        "{grade} fired {} finding(s), {} occurrence(s), first frame {}",
        entries.len(),
        occurrences,
        first
    )
}

fn render_authored_invariants(
    out: &mut String,
    report: &PlaytestReport,
    ctx: crate::state::EscalationContext,
) {
    let mut any = false;
    for rule in INVARIANT_RULES {
        let rules = [*rule];
        let present =
            has_any_rule(report, &rules) || report.held_invariants.iter().any(|h| h.rule == *rule);
        if !present {
            continue;
        }
        any = true;
        out.push_str(&render_family(report, rule, &rules, true, "", None, ctx));
    }
    if !any {
        if report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant")
        {
            out.push_str(
                "  authored invariants: not held (declared invariant was vacuous; see vacuous_invariant finding)\n",
            );
        } else {
            out.push_str(
                "  authored invariants: not applicable (no authored invariants declared)\n",
            );
        }
    }
}

fn render_verdict(out: &mut String, report: &PlaytestReport, seeds: &[u64], report_path: &str) {
    let verdict = match &report.status {
        crate::enums::PlaytestStatus::Pass => "PASS".to_string(),
        crate::enums::PlaytestStatus::GameFailure { .. } => "GAME_FAILURE".to_string(),
        crate::enums::PlaytestStatus::Crash { .. } => "CRASH".to_string(),
        crate::enums::PlaytestStatus::ConfigRejected { .. } => "CONFIG_REJECTED".to_string(),
        crate::enums::PlaytestStatus::Inconclusive { .. } => "INCONCLUSIVE".to_string(),
    };
    let seeds_text = if seeds.is_empty() {
        "scenario default (not overridden)".to_string()
    } else {
        seeds
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let ctx = report.escalation_context;
    let gating = report
        .violations
        .iter()
        .filter(|v| !informational_under(ctx, v.rule.as_str(), v.phase.as_deref()))
        .count();
    let informational = report.violations.len().saturating_sub(gating);
    out.push_str(&format!(
        "Verdict: {verdict} - seeds: {seeds_text} - frames: {} ({:.1}s simulated, {:.1}s wall) - findings: {gating} gating, {informational} informational - report: {report_path}\n",
        report.frame_count, report.simulated_duration_s, report.wall_time_s,
    ));
}

/// Escalation-aware informational classification mirroring the run's own
/// verdict context.
fn informational_under(
    run_context: crate::state::EscalationContext,
    rule: &str,
    phase: Option<&str>,
) -> bool {
    crate::driver::is_violation_informational_public(
        rule,
        phase,
        run_context.strict_warnings,
        run_context.require_surface,
        run_context.prelude_errors_gate,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_report() -> PlaytestReport {
        serde_json::from_str(
            r#"{
                "schema_version": 1,
                "status": "pass",
                "violations": [],
                "metrics": {"input_count": 0, "frame_count": 10,
                            "worst_frame_ms": 1.0, "crash_detected": false},
                "frame_count": 10,
                "tps": 60,
                "simulated_duration_s": 0.17,
                "wall_time_s": 2.0,
                "action_log": [],
                "input_trace": [],
                "choices": [],
                "harness_mode": "in_process"
            }"#,
        )
        .expect("base report parses")
    }

    fn violation(rule: &str, target: &str, first: u64, count: u64) -> crate::state::ViolationEntry {
        serde_json::from_value(serde_json::json!({
            "rule": rule, "target": target,
            "first_frame": first, "last_frame": first + 1, "count": count,
            "detail": "detail", "last_detail": "detail"
        }))
        .expect("violation parses")
    }

    #[test]
    fn compact_summary_has_three_sections_and_verdict_line() {
        let text = render_summary(&base_report(), "battery", Some(42));
        assert!(text.contains("Explored:"), "{text}");
        assert!(text.contains("Oracles:"), "{text}");
        assert!(text.contains("Verdict: PASS"), "{text}");
        assert!(text.contains("seeds: 42"), "{text}");
        assert!(text.contains("frames: 10"), "{text}");
        assert!(
            text.contains("report: (no stable report file for this run)"),
            "{text}"
        );
        assert!(text.is_ascii(), "{text}");
    }

    #[test]
    fn states_coverage_reports_denominator_and_never_reached() {
        let mut report = base_report();
        report.state_trace = Some(crate::discovery::state_trace::StateTrace {
            state_coverage: Some(crate::state::StateCoverage {
                by_state: vec![crate::state::StateTypeCoverage {
                    state_type: "game::Phase".into(),
                    declared_variants: vec!["Menu".into(), "Playing".into(), "Secret".into()],
                    entered_variants: vec!["Menu".into(), "Playing".into()],
                    never_entered: vec!["Secret".into()],
                }],
                notes: vec![],
            }),
            ..Default::default()
        });
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("2/3 declared variants (66.7%)"), "{text}");
        assert!(text.contains("Phase: 2/3 entered"), "{text}");
        assert!(text.contains("never reached: Secret"), "{text}");
    }

    #[test]
    fn candidates_coverage_uses_explicit_denominators_and_tiers() {
        let mut report = base_report();
        report.coverage = Some(crate::state::CoverageSummary {
            places_reached: 3,
            candidates_seen: 10,
            candidates_tried: 7,
            candidates_reacted: 2,
            candidates_never_tried: 3,
            by_evidence: vec![crate::state::EvidenceCoverage {
                evidence: "declared".into(),
                seen: 10,
                tried: 7,
                reacted: 2,
                never_tried: 3,
            }],
            never_tried: vec!["KeyK".into(), "Space".into()],
            input_kinds_exercised: vec!["key_press".into(), "text".into()],
            input_kinds_never_exercised: vec!["scroll".into()],
            ..Default::default()
        });
        let text = render_summary(&report, "battery", None);
        assert!(
            text.contains("candidates tried: 7/10 seen (70.0%)"),
            "{text}"
        );
        assert!(text.contains("declared: 7/10 tried (70.0%)"), "{text}");
        assert!(text.contains("KeyK, Space"), "{text}");
        assert!(
            text.contains("input kinds exercised: key_press, text"),
            "{text}"
        );
        assert!(
            text.contains("input kinds never exercised: scroll"),
            "{text}"
        );
        assert!(text.contains("screens reached: 3"), "{text}");
    }

    #[test]
    fn oracles_separate_gating_informational_and_not_applicable() {
        let mut report = base_report();
        report.violations.push(violation("log_warn", "game", 3, 2));
        report
            .diagnostics
            .push(violation("frozen_world", "world", 9, 1));
        let text = render_summary(&report, "battery", None);
        assert!(
            text.contains("logs: informational fired 1 finding(s), 2 occurrence(s), first frame 3"),
            "{text}"
        );
        assert!(
            text.contains("Diagnostics:")
                && text.contains(
                    "frozen world: diagnostic fired 1 finding(s), 1 occurrence(s), first frame 9"
                ),
            "{text}"
        );
        assert!(text.contains("progress liveness: not applicable"), "{text}");
        assert!(
            text.contains("authored invariants: not applicable"),
            "{text}"
        );
        assert!(
            text.contains("Verdict: PASS"),
            "status is still pass in synthetic report: {text}"
        );
    }

    #[test]
    fn escalation_context_flips_informational_classification() {
        let mut report = base_report();
        report.violations.push(violation("log_warn", "game", 1, 1));
        let calm = render_summary(&report, "battery", None);
        assert!(calm.contains("logs: informational fired"), "{calm}");
        report.escalation_context = crate::state::EscalationContext {
            strict_warnings: true,
            require_surface: false,
            prelude_errors_gate: true,
        };
        let strict = render_summary(&report, "battery", None);
        assert!(strict.contains("logs: gating fired"), "{strict}");
    }

    #[test]
    fn authored_invariants_show_held_and_fired_per_family() {
        let mut report = base_report();
        report
            .violations
            .push(violation("resource_check", "score", 4, 1));
        report.held_invariants.push(
            serde_json::from_value(serde_json::json!({
                "name": "health", "rule": "resource_check", "target": "Player.health",
                "frames_matched": 10
            }))
            .expect("held parses"),
        );
        let text = render_summary(&report, "battery", None);
        assert!(
            text.contains("resource_check: gating fired 1 finding(s)"),
            "{text}"
        );
        assert!(text.contains("held 1 (gating)"), "{text}");
    }

    #[test]
    fn empty_report_does_not_claim_oracles_held() {
        let crashed = PlaytestReport::crashed_empty();
        let text = render_summary(&crashed, "battery", None);
        assert!(text.contains("Verdict: CRASH"), "{text}");
        assert!(!text.contains("bounds & finite transforms: held"), "{text}");
        assert!(
            text.contains(
                "bounds & finite transforms: not applicable (run did not complete; oracle outcome not recorded)"
            ),
            "{text}"
        );
        assert!(
            text.contains("logs: not applicable (log capture/bridge not active/attested"),
            "{text}"
        );
        assert!(text.contains("progress liveness: not applicable"), "{text}");
        assert!(
            text.contains("authored invariants: not applicable"),
            "{text}"
        );
    }

    #[test]
    fn mechanism_off_families_are_not_applicable() {
        let mut report = base_report();
        // Completed-run evidence for core families.
        report.state_trace = Some(Default::default());
        report.log_capture_available = None;
        report.log_bridge_available = None;
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("bounds & finite transforms: held"), "{text}");
        assert!(text.contains("logs: not applicable"), "{text}");
        assert!(text.contains("progress liveness: not applicable"), "{text}");
        assert!(text.contains("input delivery: not applicable"), "{text}");
        assert!(text.contains("captures: not applicable"), "{text}");
    }

    #[test]
    fn bounded_lists_announce_truncation() {
        let mut report = base_report();
        report.coverage = Some(crate::state::CoverageSummary {
            places_reached: 1,
            candidates_seen: 40,
            candidates_tried: 0,
            candidates_reacted: 0,
            candidates_never_tried: 40,
            by_evidence: vec![],
            never_tried: (0..40).map(|i| format!("Key{i}")).collect(),
            ..Default::default()
        });
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("40 total"), "{text}");
        assert!(text.contains("+28 more"), "{text}");
    }

    #[test]
    fn rendered_output_is_pure_ascii() {
        let mut report = base_report();
        report.violations.push(violation("log_warn", "t", 1, 1));
        report.coverage = Some(crate::state::CoverageSummary {
            places_reached: 1,
            candidates_seen: 1,
            candidates_tried: 1,
            candidates_reacted: 1,
            candidates_never_tried: 0,
            by_evidence: vec![],
            never_tried: (0..40).map(|i| format!("Key{i}")).collect(),
            ..Default::default()
        });
        let text = render_summary(&report, "battery", Some(7));
        assert!(text.is_ascii(), "summary output must be pure ASCII");
    }

    #[test]
    fn seed_override_shows_in_verdict_line() {
        let report = base_report();
        let text = render_summary(&report, "battery", Some(42));
        assert!(text.contains("seeds: 42"), "{text}");
        let plain = render_summary(&report, "battery", None);
        assert!(plain.contains("seeds: scenario default"), "{plain}");
    }

    /// One landed explore row for the summary-line twins: tag in
    /// the auto grammar, the auto caption prefix the renderer
    /// double-checks, a PNG file (landed).
    fn landed_explore_row(seq: u32) -> crate::state::ReportCapture {
        serde_json::from_value(serde_json::json!({
            "tag": format!("explore_{seq:03}"),
            "requested_frame": seq, "landed_frame": seq,
            "caption": format!("explore auto-capture: place #{seq} first reached at frame {seq}"),
            "png_file_name": format!("explore_{seq:03}_{}.png", seq),
            "outdir": "/tmp/caps"
        }))
        .expect("row parses")
    }

    #[test]
    fn explore_captures_line_denominates_by_issued_and_notes_losses() {
        // r1 BLOCKER 3 fold: 3 landed rows but 4 ISSUED — the
        // denominator must be the issued count (rows-only would
        // launder the lost shot as 3/3) and the loss must be
        // called out explicitly.
        let mut report = base_report();
        report.captures = vec![
            landed_explore_row(0),
            landed_explore_row(1),
            landed_explore_row(2),
        ];
        report.explore_captures_issued = Some(4);
        let text = render_summary(&report, "battery", None);
        assert!(
            text.contains("explore captures: 3/4 landed"),
            "denominator must be issued, not rows: {text}"
        );
        assert!(
            text.contains("1 issued shot(s) did not land"),
            "the lost shot must be named: {text}"
        );
    }

    #[test]
    fn explore_captures_line_absent_when_nothing_issued() {
        // The knob off (field None, no rows) must render NO line —
        // byte-identical pre-feature summaries.
        let report = base_report();
        let text = render_summary(&report, "battery", None);
        assert!(!text.contains("explore captures"), "{text}");
        // Issued-but-all-lost (no rows at all) still renders the
        // honest line: 0/2 with the loss note.
        let mut lost = base_report();
        lost.explore_captures_issued = Some(2);
        let text = render_summary(&lost, "battery", None);
        assert!(
            text.contains("explore captures: 0/2 landed"),
            "issued-with-no-rows must still disclose: {text}"
        );
    }
}
