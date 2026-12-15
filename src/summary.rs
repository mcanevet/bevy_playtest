//! Human run summary: a plain-text rendering of a [`PlaytestReport`],
//! printed by the battery parent when [`ENV_SUMMARY`] is set.
//!
//! Motivation: `cargo test --features playtest` is silent on success
//! (the golden-verdict APIs panic only on divergence), so the report
//! JSON is the only account of what a run DID — and nobody skims it.
//! This renderer is the readable form of the report the harness
//! already writes: a PURE function of the report plus the scenario
//! string. It derives everything from DTOs the report already
//! carries, touches no instrumentation, changes no verdict, and
//! never learns anything the child did not already attest.
//!
//! Printing is PARENT-SIDE and OPT-IN: with the env unset, battery
//! output is byte-identical to today (CI output, the UX pin, and
//! every pass/fail contract are untouched). The child process must
//! NOT grow a new `BEVY_PLAYTEST_*` variable — its strict env
//! contract rejects unknown names, and the parent already owns the
//! report JSON, so the parent renders.
//!
//! Absence doctrine: a section whose report field is absent/empty is
//! OMITTED, never printed as zeros — absence means "not applicable"
//! (a non-explorer run carries no coverage block; a crash stub
//! carries no finding summary), which is a different statement than
//! "zero of a thing that applies", and conflating them is the exact
//! false-confidence drift this report family exists to prevent.
//!
//! Rendering rules, kept boring on purpose:
//! - Output text is pure ASCII (the U+2500 separators in SOURCE
//!   COMMENTS are comments, not output) with fixed columns; no
//!   terminal-width queries — output must be identical wherever it
//!   is produced.
//! - Long lists are bounded with an explicit truncation count — a
//!   report is a skim surface, not a log (same doctrine as
//!   `NEAR_MISS_ROW_CAP` and `COVERAGE_NEVER_TRIED_CAP`).
//! - Mechanism attestations render `Some(false)` as an honest GAP
//!   ("requested but NOT performed"), never as a clean-looking
//!   state — see `replay_verified`'s field docs for the
//!   attestation-gap contract this mirrors.

use crate::state::PlaytestReport;

/// Parent-side env knob: when set (any non-empty value) in the
/// process running the battery (the `cargo test` process), every
/// battery run prints this module's rendering of its report to
/// stdout after the verdict logic. Read by the parent only; the
/// game child never sees it (battery children get a stripped env,
/// and the takeover's strict env contract rejects unknown
/// `BEVY_PLAYTEST_*` names — see `KNOWN_ENV_VARS`).
pub const ENV_SUMMARY: &str = "BEVY_PLAYTEST_SUMMARY";

/// Rows per section cap: findings and never-tried key lists are
/// bounded so one noisy run cannot bury the reader (counts are
/// still complete — the cap is presentation only).
const ROW_CAP: usize = 12;

/// Long-string clamp for detail columns (chars, then an ellipsis).
const DETAIL_CAP: usize = 100;

/// Whether the summary is requested in this process.
pub fn requested() -> bool {
    std::env::var_os(ENV_SUMMARY).is_some_and(|v| !v.is_empty())
}

/// The battery's print seam: what [`run_with_duration`](crate::battery::run_with_config)
/// prints for one finished run. `None` when [`ENV_SUMMARY`] is
/// unset — the byte-identical-when-unset contract lives here, so
/// it is pinnable by tests directly. `seed` is the caller's seed
/// OVERRIDE (battery `seed_override`, sweep members always set
/// one): rendered in the header and the reproduce footer so
/// per-member blocks in a seed sweep are attributable and
/// reproducible from the printed block alone. The scenario's own
/// seed (no override) is not printed — it is re-derivable from
/// the scenario document.
pub fn emit(report: &PlaytestReport, scenario: &str, seed: Option<u64>) -> Option<String> {
    if requested() {
        Some(render_summary(report, scenario, seed))
    } else {
        None
    }
}

/// Render a report's human summary. Pure: same report + scenario
/// string + seed override, same bytes — testable without spawning
/// anything.
pub fn render_summary(report: &PlaytestReport, scenario: &str, seed: Option<u64>) -> String {
    let mut out = String::new();
    let sep = "-".repeat(78);

    // ── Header ─────────────────────────────────────────────────
    out.push_str(&sep);
    out.push('\n');
    // The seed when one OVERRIDES the scenario's own (battery
    // sweeps always set one): per-member blocks in a sweep stay
    // attributable, and a summary block alone reproduces its run.
    let seed_part = seed.map(|s| format!(" (seed {s})")).unwrap_or_default();
    out.push_str(&format!(
        "playtest summary: {scenario}{seed_part} - {} over {} frames ({:.1}s simulated, {:.1}s wall)",
        report.status, report.frame_count, report.simulated_duration_s, report.wall_time_s,
    ));
    out.push('\n');
    out.push_str(&format!(
        "mode: {}, scenario source: {}",
        report.harness_mode,
        report
            .scenario_source
            .as_deref()
            .unwrap_or("(not recorded)")
    ));
    out.push('\n');

    // ── Findings, per oracle ──────────────────────────────────
    render_findings(&mut out, report);

    // ── Pass-side evidence ────────────────────────────────────
    render_held_invariants(&mut out, report);
    render_near_misses(&mut out, report);

    // ── Exploration coverage ──────────────────────────────────
    render_coverage(&mut out, report);
    render_exploration(&mut out, report);
    render_archive(&mut out, report);

    // ── Mechanism attestations ─────────────────────────────────
    render_attestations(&mut out, report);

    // ── Issue gate ─────────────────────────────────────────────
    render_issue_gate(&mut out, report);

    // ── Footer: reproduce hint (same format as the panic path) ─
    out.push_str(&sep);
    out.push('\n');
    // With a seed override, the one-line hand reproduction must
    // carry it (the sweep report's own hint does; the printed
    // block must not disagree with that practice).
    let seed_env = seed
        .map(|s| format!(" BEVY_PLAYTEST_SEED={s}"))
        .unwrap_or_default();
    out.push_str(&format!(
        "reproduce: BEVY_PLAYTEST_SCENARIO={scenario}{seed_env} cargo run --features playtest --bin <game>\n"
    ));
    out
}

/// Escalation-aware informational classification: mirror the run's
/// OWN verdict context, not a drifted approximation. The report
/// carries its stamped `escalation_context`; an absent context
/// (pre-field reports) classifies under the default (no
/// escalation), matching how that run's verdict was computed.
fn informational_under(run_context: crate::state::EscalationContext, rule: &str) -> bool {
    crate::driver::is_progress_informational_public(
        rule,
        run_context.strict_warnings,
        run_context.require_surface,
    )
}

fn clamp(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= DETAIL_CAP {
        s.to_string()
    } else {
        let head: String = chars[..DETAIL_CAP].iter().collect();
        format!("{head}...")
    }
}

fn render_findings(out: &mut String, report: &PlaytestReport) {
    if report.violations.is_empty() {
        out.push_str("findings: none\n");
        return;
    }
    out.push_str(&format!("findings: {} total\n", report.violations.len()));
    // Gating rows first (the run's own classification under its
    // stamped escalation context), then informational; rule+target
    // order inside each group.
    let ctx = report.escalation_context;
    let mut rows: Vec<(bool, &crate::state::ViolationEntry)> = report
        .violations
        .iter()
        .map(|v| (informational_under(ctx, v.rule.as_str()), v))
        .collect();
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.rule.as_str().cmp(b.1.rule.as_str()))
            .then_with(|| a.1.target.cmp(&b.1.target))
    });
    let total = rows.len();
    for (i, (informational, v)) in rows.iter().enumerate() {
        if i == ROW_CAP {
            out.push_str(&format!(
                "  ... {} more findings (see report JSON)\n",
                total - ROW_CAP
            ));
            break;
        }
        let grade = if *informational { "info" } else { "GATE" };
        out.push_str(&format!(
            "  [{grade}] {} (target: {}, frames {}-{}, x{}): {}\n",
            v.rule,
            v.target,
            v.first_frame,
            v.last_frame,
            v.count,
            clamp(&v.detail),
        ));
    }
}

fn render_held_invariants(out: &mut String, report: &PlaytestReport) {
    if report.held_invariants.is_empty() {
        return;
    }
    out.push_str(&format!(
        "held invariants: {} passing\n",
        report.held_invariants.len()
    ));
    for (i, h) in report.held_invariants.iter().enumerate() {
        if i == ROW_CAP {
            out.push_str(&format!(
                "  ... {} more (see report JSON)\n",
                report.held_invariants.len() - ROW_CAP
            ));
            break;
        }
        let mut extras: Vec<String> = Vec::new();
        if let (Some(min), Some(max)) = (h.observed_min, h.observed_max) {
            extras.push(format!("observed [{min:.3}, {max:.3}]"));
        }
        if let Some(frame) = h.met_at_frame {
            extras.push(format!("held from frame {frame}"));
        }
        if let (Some(predicate), Some(worst)) = (&h.predicate, h.worst_frame) {
            extras.push(format!("closest miss to `{predicate}` at frame {worst}"));
        }
        let extras = if extras.is_empty() {
            String::new()
        } else {
            format!(" ({})", extras.join(", "))
        };
        out.push_str(&format!(
            "  {} [{}] {}{}\n",
            h.name, h.rule, h.target, extras,
        ));
    }
}

fn render_near_misses(out: &mut String, report: &PlaytestReport) {
    let Some(summary) = &report.finding_summary else {
        return;
    };
    if summary.near_misses.is_empty() {
        return;
    }
    out.push_str(&format!(
        "near misses (passing, but came close): {}\n",
        summary.near_misses.len()
    ));
    for row in &summary.near_misses {
        // One decimal, never rounding UP to a whole 100: the field
        // contract guarantees span_vs_soak < 1 for passing runs,
        // and a passing row printed as "100%" would collide with
        // the soaked-means-failed semantics. Truncate toward zero
        // instead of rounding.
        let pct = (row.span_vs_soak * 100.0 * 10.0).floor() / 10.0;
        out.push_str(&format!(
            "  {} [{}]: worst discarded episode {:.1}% of soak ({} episodes)\n",
            row.invariant, row.rule, pct, row.discarded_subsoak_episodes,
        ));
    }
}

fn render_coverage(out: &mut String, report: &PlaytestReport) {
    let Some(cov) = &report.coverage else {
        return;
    };
    out.push_str(&format!(
        "coverage (explorer v2): {} places reached; candidates {} seen / {} tried / {} reacted / {} never tried\n",
        cov.places_reached,
        cov.candidates_seen,
        cov.candidates_tried,
        cov.candidates_reacted,
        cov.candidates_never_tried,
    ));
    for row in &cov.by_evidence {
        out.push_str(&format!(
            "  {:<10} seen {:>3}  tried {:>3}  reacted {:>3}  never {:>3}\n",
            row.evidence, row.seen, row.tried, row.reacted, row.never_tried
        ));
    }
    if !cov.never_tried.is_empty() {
        let shown = cov
            .never_tried
            .iter()
            .take(ROW_CAP)
            .cloned()
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "  never tried ({} listed): {}\n",
            cov.never_tried.len(),
            shown.join(", ")
        ));
        if cov.never_tried.len() > shown.len() {
            out.push_str(&format!(
                "    ... {} more unlisted (see report JSON)\n",
                cov.never_tried.len() - shown.len()
            ));
        }
    }
}

fn render_exploration(out: &mut String, report: &PlaytestReport) {
    let Some(ex) = &report.exploration else {
        return;
    };
    out.push_str(&format!(
        "exploration: {} screens seen, {} back-outs, {} drags, {} combos tried\n",
        ex.screens_seen, ex.back_outs, ex.drags, ex.combos_tried,
    ));
    let parts: Vec<String> = [
        (ex.widgets_never_clicked.len(), "widgets never clicked"),
        (ex.keys_never_pressed.len(), "keys never pressed"),
        (ex.keys_found.len(), "keys found"),
    ]
    .iter()
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    out.push_str(&format!("  {}\n", parts.join(", ")));
    out.push_str(&format!(
        "  last discovery: frame {} of {}; verdict: {}\n",
        ex.last_discovery_frame, ex.frames, ex.verdict,
    ));
}

fn render_archive(out: &mut String, report: &PlaytestReport) {
    let Some(arc) = &report.archive else {
        return;
    };
    out.push_str(&format!(
        "place archive: {} places seen, {} archived, {} dropped as too long\n",
        arc.places_seen, arc.places_archived, arc.dropped_too_long,
    ));
}

fn render_attestations(out: &mut String, report: &PlaytestReport) {
    let mut lines: Vec<String> = Vec::new();
    match report.replay_verified {
        None => lines.push("replay verification: not requested".to_string()),
        Some(true) => lines.push(
            "replay verification: performed (two passes compared; check status/findings for the outcome)"
                .to_string(),
        ),
        Some(false) => lines.push(
            "replay verification: REQUESTED BUT NOT PERFORMED (attestation gap)".to_string(),
        ),
    }
    for (field, present, lost) in [
        (
            "log capture",
            report.log_capture_available,
            "log_capture_lost",
        ),
        ("log bridge", report.log_bridge_available, "log_bridge_lost"),
    ] {
        match present {
            Some(true) => lines.push(format!("{field}: active")),
            Some(false) => lines.push(format!("{field}: LOST (finding `{lost}` carries details)")),
            None => lines.push(format!("{field}: not recorded")),
        }
    }
    if let Some(ensured) = &report.ensured {
        let spawned = ensured
            .entries
            .iter()
            .filter(|e| matches!(e.entity, Some(crate::state::EnsuredEntityRef::Spawned(_))))
            .count();
        let patched = ensured.entries.len() - spawned;
        lines.push(format!(
            "ensure: {} entries applied at frame {} ({} spawned, {} patched-selected)",
            ensured.entries.len(),
            ensured.seed_frame,
            spawned,
            patched
        ));
    }
    if let Some(randomness) = &report.randomness {
        lines.push(format!("os randomness: {randomness}"));
    }
    if let Some(keys) = &report.source_derived_keys {
        lines.push(format!(
            "source-derived chaos keys: {} (from the source scan)",
            keys.len()
        ));
    }
    if let Some(tier) = report.game_build_profile {
        lines.push(format!("game build profile: {tier:?}"));
    }
    out.push_str("mechanisms:\n");
    for line in lines {
        out.push_str(&format!("  {line}\n"));
    }
}

fn render_issue_gate(out: &mut String, report: &PlaytestReport) {
    let Some((new, reopened, known_open, known_muted)) = report.issue_gate_counts() else {
        return;
    };
    out.push_str(&format!(
        "issue gate: {new} new, {reopened} reopened, {known_open} known open, {known_muted} known muted\n",
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PlaytestReport;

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

    #[test]
    fn empty_report_omits_sections_and_says_no_findings() {
        let text = render_summary(&base_report(), "battery", None);
        assert!(text.contains("findings: none"), "{text}");
        // Absence doctrines: nothing explorer-shaped, nothing
        // coverage-shaped, no ensure line, no near-miss line, no
        // issue-gate line.
        assert!(!text.contains("coverage"), "{text}");
        assert!(!text.contains("exploration:"), "{text}");
        assert!(!text.contains("ensure:"), "{text}");
        assert!(!text.contains("near misses"), "{text}");
        assert!(!text.contains("issue gate"), "{text}");
        // Reproduce footer always present (self-contained block).
        assert!(
            text.contains("reproduce: BEVY_PLAYTEST_SCENARIO=battery"),
            "{text}"
        );
    }

    #[test]
    fn coverage_section_renders_from_the_report_dto() {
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
        });
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("3 places reached"), "{text}");
        assert!(
            text.contains("candidates 10 seen / 7 tried / 2 reacted / 3 never tried"),
            "{text}"
        );
        assert!(text.contains("declared"), "{text}");
        assert!(text.contains("KeyK, Space"), "{text}");
    }

    #[test]
    fn escalation_context_flips_informational_classification() {
        let mut report = base_report();
        let v = serde_json::from_value(serde_json::json!({
            "rule": "log_warn", "target": "game",
            "first_frame": 1, "last_frame": 2, "count": 1,
            "detail": "warned", "last_detail": "warned"
        }))
        .expect("violation parses");
        report.violations.push(v);
        // No escalation context: informational.
        let calm = render_summary(&report, "battery", None);
        assert!(calm.contains("[info] log_warn"), "{calm}");
        // Escalated: the same finding is a GATE row — the run's own
        // context must decide, not a hardcoded per-rule guess.
        report.escalation_context = crate::state::EscalationContext {
            strict_warnings: true,
            require_surface: false,
        };
        let strict = render_summary(&report, "battery", None);
        assert!(strict.contains("[GATE] log_warn"), "{strict}");
        assert!(!strict.contains("[info] log_warn"), "{strict}");
    }

    #[test]
    fn replay_attestation_gap_renders_as_gap_not_clean() {
        let mut report = base_report();
        report.replay_verified = Some(false);
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("REQUESTED BUT NOT PERFORMED"), "{text}");
        report.replay_verified = Some(true);
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("replay verification: performed"), "{text}");
        report.replay_verified = None;
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("not requested"), "{text}");
    }

    #[test]
    fn near_misses_render_span_against_soak() {
        let mut report = base_report();
        report.finding_summary = Some(crate::state::FindingSummary {
            gating: 0,
            warn_only: 0,
            near_misses: vec![crate::state::NearMissRow {
                invariant: "health_nonnegative".into(),
                rule: "resource_check".into(),
                discarded_subsoak_episodes: 3,
                worst_span: 8.0,
                worst_span_frame: 40,
                soak: 10.0,
                span_vs_soak: 0.8,
            }],
        });
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("health_nonnegative"), "{text}");
        assert!(text.contains("80.0% of soak"), "{text}");
        assert!(text.contains("3 episodes"), "{text}");
    }

    #[test]
    fn bounded_rows_announce_truncation() {
        let mut report = base_report();
        for i in 0..20 {
            let v = serde_json::from_value(serde_json::json!({
                "rule": "log_warn", "target": format!("t{i}"),
                "first_frame": 1, "last_frame": 2, "count": 1,
                "detail": "warned", "last_detail": "warned"
            }))
            .expect("violation parses");
            report.violations.push(v);
        }
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("20 total"), "{text}");
        assert!(text.contains("8 more findings"), "{text}");
    }

    #[test]
    fn issue_gate_and_ensured_render_when_present() {
        let mut report = base_report();
        report.ensured = Some(crate::state::EnsuredBlock {
            seed_frame: 1,
            entries: vec![crate::state::EnsuredEntryEcho {
                name: "player".into(),
                resolved: vec!["game::Health".into()],
                entity: Some(crate::state::EnsuredEntityRef::Spawned(0)),
            }],
        });
        let text = render_summary(&report, "battery", None);
        assert!(
            text.contains("ensure: 1 entries applied at frame 1"),
            "{text}"
        );
        assert!(text.contains("1 spawned, 0 patched-selected"), "{text}");
    }

    #[test]
    fn rendered_output_is_pure_ascii() {
        // Review r2 NIT-2: the doctrine comment promises pure-ASCII
        // output; pin it so no future literal (an em dash, a unicode
        // ellipsis) can quietly falsify the comment again.
        let mut report = base_report();
        for i in 0..16 {
            let v = serde_json::from_value(serde_json::json!({
                "rule": "log_warn", "target": format!("t{i}"),
                "first_frame": 1, "last_frame": 2, "count": 1,
                "detail": "warned", "last_detail": "warned"
            }))
            .expect("violation parses");
            report.violations.push(v);
        }
        report.coverage = Some(crate::state::CoverageSummary {
            places_reached: 1,
            candidates_seen: 1,
            candidates_tried: 1,
            candidates_reacted: 1,
            candidates_never_tried: 0,
            by_evidence: vec![],
            never_tried: (0..40).map(|i| format!("Key{i}")).collect(),
        });
        report.held_invariants.push(
            serde_json::from_value(serde_json::json!({
                "name": "inv", "rule": "resource_check", "target": "R",
                "frames_matched": 1
            }))
            .expect("held parses"),
        );
        let long_detail = "x".repeat(200);
        let v = serde_json::from_value(serde_json::json!({
            "rule": "log_warn", "target": "long",
            "first_frame": 1, "last_frame": 2, "count": 1,
            "detail": long_detail, "last_detail": "w"
        }))
        .expect("violation parses");
        report.violations.push(v);
        // Hit every rendering branch: findings with truncation,
        // held invariants, coverage with unlisted cap.
        let text = render_summary(&report, "battery", Some(7));
        assert!(text.is_ascii(), "summary output must be pure ASCII");
    }

    #[test]
    fn seed_override_shows_in_header_and_reproduce_footer() {
        // Sweep attribution (review r1 MINOR-1): a seed-overridden run
        // (every sweep member) must be distinguishable from its siblings
        // and reproducible from the printed block alone.
        let report = base_report();
        let text = render_summary(&report, "battery", Some(42));
        assert!(text.contains("battery (seed 42)"), "{text}");
        assert!(
            text.contains("BEVY_PLAYTEST_SEED=42"),
            "footer must carry the seed env: {text}"
        );
        // No override: no seed decoration — the scenario's own seed is
        // re-derivable from the document, absence is correct.
        let plain = render_summary(&report, "battery", None);
        assert!(!plain.contains("seed 42"), "{plain}");
        assert!(!plain.contains("BEVY_PLAYTEST_SEED"), "{plain}");
    }

    #[test]
    fn near_miss_pct_never_prints_100_for_a_passing_row() {
        // Review r1 NIT-3: span_vs_soak is guaranteed < 1 on passing
        // runs; a ratio of 0.999 must not render as a whole "100%",
        // which would collide with soaked-means-failed semantics.
        let mut report = base_report();
        report.finding_summary = Some(crate::state::FindingSummary {
            gating: 0,
            warn_only: 0,
            near_misses: vec![crate::state::NearMissRow {
                invariant: "x".into(),
                rule: "resource_check".into(),
                discarded_subsoak_episodes: 1,
                worst_span: 9.99,
                worst_span_frame: 1,
                soak: 10.0,
                span_vs_soak: 0.999,
            }],
        });
        let text = render_summary(&report, "battery", None);
        assert!(text.contains("99.9% of soak"), "{text}");
        assert!(!text.contains("100% of soak"), "{text}");
    }
}
