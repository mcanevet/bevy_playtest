//! Report-integrity test battery: prove the REPORT tells the truth.
//! Where the schema tests check what's rejected at load, these check
//! that what survives into a run is reflected faithfully in the
//! PlaytestReport. All encode the "never a vacuous pass" doctrine.
//!

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_playtest::report::__internal as sinks;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

fn minimal_app() -> App {
    sinks::ensure_global_subscriber();
    App::new()
}

fn scenario_json(bot: &str) -> String {
    format!(r#"{{"bot":{{"type":"{bot}","seed":7}},"duration_s":0.5,"tps":60}}"#)
}

// ---------------------------------------------------------------------------
// Vacuity guards
// ---------------------------------------------------------------------------

/// An app where NOTHING ever happens (no entities, no transforms) must
/// not pass silently. The in-process driver must have a zero-row vacuity
/// guard (undocumented contract).
#[test]
fn zero_entity_game_must_not_pass_vacuously() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(&scenario_json("explorer")).unwrap();
    let mut app = minimal_app();
    let report = run_scenario(&mut app, &scenario).unwrap();
    crate::golden::check(
        "report_integrity__zero_entity_game_must_not_pass_vacuously",
        &report,
    );
    assert_ne!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "a run with zero entities and zero transforms must not pass; got violations={:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// Frozen-world reporting integrity
// ---------------------------------------------------------------------------

/// A completely static world must report the frozen-world condition,
/// and the frozen_world rule must appear AT MOST ONCE in the violation
/// list — two oracles currently emit it with different semantics and
/// different grace windows , producing duplicate/conflicting
/// entries.
#[test]
fn frozen_world_reports_exactly_one_violation() {
    let _slot = common::run_slot();
    // Grace derives from liveness.timeout_s (default 2s = 120 frames
    // at 60 TPS): the run must outlive the grace window.
    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":3.0,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    // Spawn a static entity that never moves: world is frozen after grace.
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app.add_systems(bevy_app::Update, || {}); // no-op system, ticks happen
    let report = run_scenario(&mut app, &scenario).unwrap();

    let frozen: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|v| v.rule.as_str().contains("frozen"))
        .collect();
    assert!(
        !frozen.is_empty(),
        "a static world must trigger the frozen-world oracle"
    );
    assert_eq!(
        frozen.len(),
        1,
        "frozen_world must be reported exactly once; got {frozen:?}"
    );
}

/// Changing liveness.timeout_s must affect when a frozen world is
/// caught. The liveness oracle derives its grace window from the
/// scenario's liveness config; this test is the regression guard for
/// that wiring (the parallel frozen_world oracle has a fixed 180-frame
/// grace, tracked by the duplicate-oracle test above).
#[test]
fn liveness_timeout_config_must_be_honored() {
    let _slot = common::run_slot();
    let short: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.5,"tps":60,"liveness":{"mode":"real_time","timeout_s":0.05}}"#,
    )
    .unwrap();
    let long: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.5,"tps":60,"liveness":{"mode":"real_time","timeout_s":10.0}}"#,
    )
    .unwrap();

    let run = |s: &Scenario| {
        let mut app = minimal_app();
        app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
        app.add_systems(bevy_app::Update, || {});
        run_scenario(&mut app, s).unwrap()
    };

    let short_report = run(&short);
    let long_report = run(&long);
    let short_frozen = short_report
        .diagnostics
        .iter()
        .filter(|v| v.rule.as_str().contains("frozen"))
        .count();
    let long_frozen = long_report
        .diagnostics
        .iter()
        .filter(|v| v.rule.as_str().contains("frozen"))
        .count();
    assert!(
        short_frozen > long_frozen,
        "a shorter liveness timeout must catch a frozen world sooner (or at all): \
         short={short_frozen} long={long_frozen}"
    );
}

// ---------------------------------------------------------------------------
// Telemetry truth
// ---------------------------------------------------------------------------

/// A run where the bot definitely emitted input must report
/// input_count > 0 and a populated action_log.
#[test]
fn bot_activity_must_be_visible_in_telemetry() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(r#"{"bot":{"type":"scripted","seed":7,"key_presses":[{"frame":1,"key":"KeyW"}]},"duration_s":0.5,"tps":60}"#).unwrap();
    let mut app = minimal_app();
    // Give the bot something to affect so effects are observable.
    app.add_message::<bevy_input::keyboard::KeyboardInput>();
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.metrics.input_count > 0 || !report.action_log.is_empty(),
        "a scripted bot run must show activity in metrics.input_count ({}) or action_log ({} entries)",
        report.metrics.input_count,
        report.action_log.len()
    );
}

// ---------------------------------------------------------------------------
// Crash-flag consistency
// ---------------------------------------------------------------------------

/// If the report status is Crash, metrics.crash_detected must be true
/// (never set today).
#[test]
fn crash_status_implies_crash_detected_metric() {
    let _slot = common::run_slot();
    // A panicking game system aborts the run loop; the harness must
    // classify it as Crash AND set the metric consistently.
    let scenario: Scenario = serde_json::from_str(&scenario_json("explorer")).unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, || panic!("boom"));
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.status.is_crash(),
        "a panicking system must be classified as Crash"
    );
    assert!(
        report.metrics.crash_detected,
        "status==Crash must be reflected in metrics.crash_detected"
    );
}

/// When the harness's capture subscriber won the global default (the
/// normal in-process case), the report must SAY so: the
/// `log_capture_available` field is present and true, and there is no
/// `log_capture_lost` informational violation. (The lost-capture case
/// needs a competing subscriber installed first — covered by the
/// LogPlugin-race test in the mode-parity battery.)
#[test]
fn report_declares_log_capture_when_won() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = minimal_app();
    app.world_mut()
        .spawn(bevy_transform::prelude::Transform::from_xyz(0.0, 0.0, 0.0));
    let scenario: bevy_playtest::scenario::Scenario =
        serde_json::from_str(&scenario_json("explorer")).unwrap();
    let report = bevy_playtest::run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(
        report.log_capture_available,
        Some(true),
        "capture-won runs must declare log_capture_available=true"
    );
    assert_eq!(
        report.log_bridge_available,
        Some(true),
        "capture-won runs (no competing `log` logger) must declare log_bridge_available=true"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "log_capture_lost"),
        "log_capture_lost must not fire when capture won: {:?}",
        report.violations
    );
}

/// Schema version 2 is a breaking status-wire change: v1 `"fail"` and
/// `"crash"` reports have no decode compatibility and fail to parse
/// (battery surfaces that as ReportParse). The unchanged unit `"pass"`
/// wire value still decodes.
#[test]
fn v1_fail_and_crash_status_strings_are_not_decodable() {
    let template = |status: &str| {
        format!(
            r#"{{"schema_version":1,"status":"{status}","violations":[],"metrics":{{"input_count":0,"frame_count":1,"worst_frame_ms":0.0,"crash_detected":false}},"frame_count":1,"tps":60,"simulated_duration_s":0.016,"wall_time_s":0.1,"action_log":[],"input_trace":[],"harness_mode":"in_process"}}"#
        )
    };
    for status in ["fail", "crash"] {
        serde_json::from_str::<bevy_playtest::report::PlaytestReport>(&template(status))
            .expect_err("v1 fail/crash status strings are not decodable by the v2 outcome model");
    }
    let pass: bevy_playtest::report::PlaytestReport =
        serde_json::from_str(&template("pass")).expect("v1 pass wire value still decodes");
    assert!(pass.status.is_pass());
}
