#![cfg(feature = "takeover")]

//! Item-10 litmus (roundtable v0.26): informational disclosures must
//! not break golden-verdict pins. The v0.25 disclosure pair —
//! `cursor_teleport` (every legacy x/y scripted click's synthesized
//! frame delta) and `input_undelivered` (every press the seeded
//! engine channel never registered) — emits informational
//! `violations[]` entries on exactly the scenarios downstream users
//! pin (scripted clicks in pinned suites). Informational entries
//! structurally cannot gate run status (driver.rs filters them from
//! every status flip) and are skipped by sweep fingerprints
//! (sweep.rs `of_blocking`), but the battery's golden-verdict APIs
//! enforced set-equality over ALL entries — so a pinned finding
//! "staying alone" was broken by REPORT NOISE, not by any verdict
//! change. Failure shape is one-sided: the pinned finding is
//! untouched, run status unchanged, detection intact — pure
//! false-regression CI churn on a public API.
//!
//! The fix (same precedent as the informational-fingerprint skip):
//! the UNEXPECTED/"stay alone" loop exempts entries the run's OWN
//! verdict classified as non-gating, under the SAME escalation
//! context the verdict used (`strict_warnings` escalates
//! `log_warn`/`frozen_world_idle` — stamped on the report so the
//! parent-side classifier cannot drift from the child-side one;
//! `driver::is_violation_informational_public` is the shared
//! phase-aware classifier). Presence clauses are NOT weakened: a PINNED
//! informational finding must still be present (over-pinning stays
//! legal), and an unexpected GATING finding still fails the pin.
//!
//! Vehicle: takeover_demo (headless, one entity at x=1.0 moving
//! +0.1/frame, no InputPlugin — the harness fallback translator
//! delivers scripted clicks, so the informational noise here is the
//! cursor_teleport disclosure of the SECOND positioned click; the
//! first only parks the cursor).

// Shared test harness (run-slot serialization)
use crate::common;

/// The litmus scenario: a scripted run with TWO legacy-form x/y
/// clicks (the second teleports the parked cursor → one merged
/// `cursor_teleport` disclosure entry) and a `nodes_in_bounds`
/// invariant the moving entity violates from the first Update — a
/// guaranteed GATING finding to pin.
const TELEPORT_AND_BOUNDS_SCENARIO: &str = r#"{
    "bot": {"type": "scripted", "seed": 42,
            "mouse_clicks": [{"frame": 2, "x": 10.0, "y": 10.0},
                              {"frame": 5, "x": 40.0, "y": 30.0}]},
    "duration_s": 0.3,
    "tps": 60,
    "invariants": [{"name": "bounds", "rule": "nodes_in_bounds",
                    "min_x": -100.0, "max_x": 1.0}]
}"#;

/// The noise-only scenario: same clicks, no invariant — the report
/// carries the informational teleport disclosure and (this app
/// registers no reflected types, and progress is undeclared) nothing
/// else, but no GATING finding. A clean
/// golden-verdict target whose only surprises can be informational.
const TELEPORT_ONLY_SCENARIO: &str = r#"{
    "bot": {"type": "scripted", "seed": 42,
            "mouse_clicks": [{"frame": 2, "x": 10.0, "y": 10.0},
                              {"frame": 5, "x": 40.0, "y": 30.0}]},
    "duration_s": 0.3,
    "tps": 60
}"#;

fn write_scenario(contents: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_item10_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scenario.json");
    std::fs::write(&path, contents).unwrap();
    path
}

/// THE RED LITMUS: a golden-verdict pin on the gating finding must
/// tolerate the run's informational disclosures. Pre-fix this panics
/// with `UNEXPECTED finding cursor_teleport` (report noise breaking
/// the pin); post-fix it is green.
#[test]
fn golden_verdict_tolerates_informational_noise() {
    let _slot = common::run_slot();
    let scenario = write_scenario(TELEPORT_AND_BOUNDS_SCENARIO);
    bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_takeover_demo"),
        scenario.to_str().unwrap(),
        &[("nodes_in_bounds", "bounds", "out of bounds")],
    );
}

/// Presence is NOT weakened by the exemption: a pinned informational
/// finding that never occurred still fails the pin with "is missing".
/// Under a scripted bot (fully authored — no autonomous cursor
/// motion), one positioned click only parks the cursor (no delta to
/// disclose), so
/// pinning cursor_teleport here is pinning an absent finding — the
/// pin must reject it. The "is missing" message is asserted, not
/// just any panic: an exemption bug that silently dropped presence
/// would green this test.
#[test]
fn pinned_informational_finding_must_actually_be_present() {
    let _slot = common::run_slot();
    let scenario = write_scenario(
        r#"{
        "bot": {"type": "scripted", "seed": 42,
                "mouse_clicks": [{"frame": 2, "x": 10.0, "y": 10.0}]},
        "duration_s": 0.3,
        "tps": 60}"#,
    );
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_findings(
            env!("CARGO_BIN_EXE_takeover_demo"),
            scenario.to_str().unwrap(),
            &[("cursor_teleport", "cursor", "synthesized a")],
        );
    });
    let panic_msg = panic_message(&result);
    assert!(
        panic_msg.contains("cursor_teleport") && panic_msg.contains("is missing"),
        "presence clause must name the missing pinned informational finding: {panic_msg}"
    );
}

/// The exemption never swallows GATING findings: pinning NOTHING on a
/// run that HAS a gating finding must still fail, naming it. Guards
/// the fix from overreach (an exemption that ate nodes_in_bounds
/// would green this test).
#[test]
fn unexpected_gating_finding_still_fails_the_pin() {
    let _slot = common::run_slot();
    let scenario = write_scenario(TELEPORT_AND_BOUNDS_SCENARIO);
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_findings(
            env!("CARGO_BIN_EXE_takeover_demo"),
            scenario.to_str().unwrap(),
            &[],
        );
    });
    let panic_msg = panic_message(&result);
    assert!(
        panic_msg.contains("UNEXPECTED finding nodes_in_bounds"),
        "a gating finding with an empty pin must stay UNEXPECTED: {panic_msg}"
    );
}

/// Over-pinning stays valid: enumerating the informational disclosure
/// alongside the gating finding (the pre-0.25-era workaround) must
/// keep working — the exemption only removes the OBLIGATION to
/// enumerate, never the right to.
#[test]
fn over_pinning_informational_noise_stays_valid() {
    let _slot = common::run_slot();
    let scenario = write_scenario(TELEPORT_AND_BOUNDS_SCENARIO);
    bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_takeover_demo"),
        scenario.to_str().unwrap(),
        &[
            ("nodes_in_bounds", "bounds", "out of bounds"),
            ("cursor_teleport", "cursor", "synthesized a"),
        ],
    );
}

/// The scoped-expectation API shares the exemption: informational
/// noise beyond the declared expectations must not fail a
/// declared-clean run. Pre-fix this panics with `UNEXPECTED
/// violation` naming the teleport disclosure; post-fix green.
#[test]
fn scoped_expectations_tolerate_informational_noise() {
    let _slot = common::run_slot();
    let scenario = write_scenario(TELEPORT_ONLY_SCENARIO);
    bevy_playtest::battery::run_and_expect_scoped_findings(
        env!("CARGO_BIN_EXE_takeover_demo"),
        scenario.to_str().unwrap(),
        &[],
    );
}

/// An opted-out prelude ERROR is reported but informational: both
/// expected-findings helpers must tolerate it as non-gating and not
/// report it as UNEXPECTED.
#[test]
fn expected_findings_helpers_agree_on_non_gating_prelude_error() {
    let _slot = common::run_slot();
    let scenario = write_scenario(
        r#"{
        "bot": {"type": "explorer", "seed": 42},
        "duration_s": 0.2,
        "tps": 60,
        "settle_assets": true,
        "prelude_errors_gate": false}"#,
    );
    bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_takeover_demo_prelude_log"),
        scenario.to_str().unwrap(),
        &[],
    );
    bevy_playtest::battery::run_and_expect_scoped_findings(
        env!("CARGO_BIN_EXE_takeover_demo_prelude_log"),
        scenario.to_str().unwrap(),
        &[],
    );
}

/// Extract the panic payload as displayable text (tests/it precedent:
/// sweep.rs's gate-panic assertions).
fn panic_message(result: &std::thread::Result<()>) -> String {
    match result {
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| "<non-string panic payload>".to_string()),
        Ok(()) => panic!("expected run_and_expect_* to panic, but it passed"),
    }
}

/// Review F4 (roundtable v0.26 backlog → v0.26.x batch-1): a CRASHED
/// run is never a satisfied one, even when the crash happened late
/// enough that the report still carries rows and the pins happen to
/// cover them. Pre-fix behavior: `run_and_expect_findings` had no
/// crash hard-clause (its scoped sibling did, battery.rs), so a
/// crashed report whose rows matched the pins — or an empty pin on a
/// crash stub with only informational-shaped rows — would GREEN the
/// pin on a crashed run. The child crashes on the very first Update
/// tick with its observable world intact, so its report is a normal
/// crash-preserved report (real rows or none beyond the panic
/// entry), exercising the exact hole: the panic row is gating, but
/// this pin pretends nothing was expected and the crashed status
/// alone must fail it — post-fix the panic message must name the
/// crash clause, not merely coincidence with an unexpected row.
#[test]
fn crashed_run_fails_golden_verdict_regardless_of_pins() {
    let _slot = common::run_slot();
    let scenario = write_scenario(
        r#"{
        "bot": {"type": "explorer", "seed": 42},
        "duration_s": 0.3,
        "tps": 60}"#,
    );
    // Discriminating shape: PIN the crash's panic row, so the
    // presence/UNEXPECTED bookkeeping has NOTHING to complain about
    // pre-fix — the only thing that can fail this pin is the crash
    // clause itself (the exact hole the reviewer's correction named:
    // a crashed run whose rows are all pinned or informational would
    // have greened pre-fix).
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_findings(
            env!("CARGO_BIN_EXE_takeover_demo_crash"),
            scenario.to_str().unwrap(),
            // Target 'world': panic rows hardcode that target in the
            // capture sink (sinks.rs) — pinning any other target
            // would fail the litmus on presence complaints pre-fix
            // and make it non-discriminating (review F1).
            &[("panic", "world", "demo crash")],
        );
    });
    let panic_msg = panic_message(&result);
    assert!(
        panic_msg.contains("RUN CRASHED"),
        "a crashed run must fail the golden verdict with the crash clause even when every row is pinned: {panic_msg}"
    );
}

/// Inconclusive can never satisfy an expected-findings pin, even when
/// the report happens to carry the pinned violation rows. Missing
/// readiness produces an Inconclusive report with a `settle_deadline`
/// row; Pass remains legal for informational scoped expectations.
#[test]
fn inconclusive_outcome_fails_expected_findings_helpers() {
    let _slot = common::run_slot();
    let scenario = write_scenario(
        r#"{
        "bot": {"type": "explorer", "seed": 42},
        "duration_s": 0.05,
        "tps": 60,
        "settle_assets": true,
        "settle_deadline_s": 0.1}"#,
    );
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_findings(
            env!("CARGO_BIN_EXE_takeover_demo"),
            scenario.to_str().unwrap(),
            &[("settle_deadline", "settle", "never marked")],
        );
    });
    let panic_msg = panic_message(&result);
    assert!(
        panic_msg.contains("RUN INCONCLUSIVE")
            && panic_msg.contains("expected findings cannot certify an inconclusive run"),
        "Inconclusive must fail run_and_expect_findings: {panic_msg}"
    );

    let expect = bevy_playtest::battery::ExpectFinding::new(
        bevy_playtest::report::Rule::SettleDeadline,
        "missing readiness is the expected row but not a GameFailure",
    )
    .target("settle");
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_scoped_findings(
            env!("CARGO_BIN_EXE_takeover_demo"),
            scenario.to_str().unwrap(),
            &[expect],
        );
    });
    let panic_msg = panic_message(&result);
    assert!(
        panic_msg.contains("RUN INCONCLUSIVE")
            && panic_msg.contains("expected findings cannot certify an inconclusive run"),
        "Inconclusive must fail run_and_expect_scoped_findings: {panic_msg}"
    );
}
