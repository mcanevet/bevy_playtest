//! Behavioral battery for the L4 temporal leaf operator
//! (`response`, the temporal family's surviving sibling):
//! built on the stagnant_resource recorder machinery — one state
//! machine per invariant folding episodes whose soaks are measured
//! in DRIVER units against the declared driver resource (frame
//! clock in seconds by default).
//!
//! The test discipline: the operator ships its RED (the
//! incident shape the rule exists to catch) plus its negative
//! control (the well-behaved twin that must PASS — no rule is
//! trusted until it has proven it can fail AND that its passing
//! twin genuinely passes), plus the vacuity battery and the schema
//! boundary (ConfigRejected rejects every misauthored shape at
//! load).
//!
//! The family's real incident:
//!   response   — a UI/heat value that rises above its arming
//!             threshold and the game never services the
//!             demand back down in time. (growing_since, stays and
//!             declared_reset were retired by the tier-B rules
//!             audit: no scenario-level catch anywhere in the
//!             validation campaigns.)

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::{Scenario, ScenarioError};
use bevy_reflect::Reflect;
use bevy_transform::prelude::*;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const DURATION_S: f32 = 4.0;

fn scenario_with_invariant(inv: &str, duration_s: f32) -> Scenario {
    // "passive": observe-only — the behavioral fixtures are pure
    // game-system stories.
    let json = format!(
        r#"{{"bot":{{"type":"scripted","passive":true}},"duration_s":{duration_s},"tps":60,
            "liveness":{{"progress":{{"mode":"off"}}}},
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const RESPONSE_INV: &str = r#"
    "name": "heat_peaks_get_serviced",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 2.0,
    "window_s": 2.0"#;

fn validate_scenario(scenario: &Scenario) -> Result<(), ScenarioError> {
    bevy_playtest::scenario::validate_scenario(scenario)
}

/// The watched resource: a queue-like scoreboard the fixtures
/// drive through scripted trajectories. Reflect is required for
/// the recorder's dynamic-type resolution; uniquely named across
/// suites (short-name resolution is ambiguous otherwise).
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub(crate) struct T4Board {
    /// The watched leaf (queue depth / heat).
    pub(crate) depth: f64,
    /// Inert sibling leaf kept for the scripting fixture's shape.
    pub(crate) restarts: f64,
    /// Optional declared driver clock for deadline-boundary fixtures.
    pub(crate) clock: f64,
}

/// The canonical frame-advance fixture: an indexer entity whose
/// translation.x increments once per update — the script index.
/// The OTHER entity mirrors it so the world churns.
fn scripted_app(depth: Vec<f64>, restarts: Vec<f64>) -> App {
    scripted_app_clocked(depth, restarts, None)
}

fn scripted_app_clocked(depth: Vec<f64>, restarts: Vec<f64>, clock: Option<Vec<f64>>) -> App {
    let mut app = App::new();
    app.register_type::<T4Board>();
    app.register_type::<Transform>();
    let depth_arc = depth;
    let restarts_arc = restarts;
    let clock_arc = clock;
    app.add_systems(
        Update,
        move |mut q: Query<&mut Transform>, mut board: ResMut<T4Board>| {
            let mut iter = q.iter_mut();
            let mut indexer = iter.next().expect("indexer entity");
            let i = indexer.translation.x as usize;
            indexer.translation.x += 1.0;
            // Micro-churn so the world never reads frozen.
            indexer.translation.z = (i as f32 * 0.9).sin() * 0.01;
            if let Some(mut other) = iter.next() {
                other.translation.z = -(i as f32 * 0.7).sin() * 0.01;
            }
            board.depth = *depth_arc.get(i).unwrap_or(depth_arc.last().unwrap_or(&0.0));
            board.restarts = *restarts_arc
                .get(i)
                .unwrap_or(restarts_arc.last().unwrap_or(&0.0));
            if let Some(clock) = clock_arc.as_ref() {
                board.clock = *clock.get(i).unwrap_or(clock.last().unwrap_or(&0.0));
            }
        },
    );
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app.insert_resource(T4Board::default());
    app
}

#[test]
fn response_unserviced_demand_fails() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(4.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert!(report.status.is_game_failure());
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "response")
        .expect("expected a response finding");
    assert!(
        v.detail.contains("armed") && v.detail.contains("shortfall"),
        "{}",
        v.detail
    );
}

/// Negative control: the same rise, serviced in time — heat
/// climbs to 4.0 for 0.5 s then falls to 1.5 (fall 2.5 ≥ drop
/// 2.0). Fulfilled: PASS.
#[test]
fn response_serviced_demand_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(4.0, 30));
    depth.extend(std::iter::repeat_n(1.5, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
}

/// Never armed: the leaf never rises above arm_above — the
/// trigger-proof stays green (the fixture owns trigger-proof;
/// nothing to service means nothing owed). Clean PASS, no
/// vacuity (the resource resolved and the machine ran).
#[test]
fn response_never_armed_passes_clean() {
    let _slot = common::run_slot();
    let depth: Vec<f64> = vec![2.0; 240];
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "vacuous_invariant" && v.target == "heat_peaks_get_serviced"));
}

/// Boundary (negative side): armed at frame 180 of 240, the 2.0 s
/// window needs more advance than the run has left — at run end
/// only ~0.983 s elapsed, sub-window. The drain judges ACCRUED
/// spans against the window: an obligation the run didn't outlive
/// is not a violation (passing-with-evidence, not laundered guilt).
#[test]
fn response_sub_window_obligation_at_run_end_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 180];
    depth.extend(std::iter::repeat_n(4.0, 60));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
}

const CLOCKED_RESPONSE_INV: &str = r#"
    "name": "heat_peaks_get_serviced",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 2.0,
    "window_s": 2.0,
    "driver_resource": "T4Board",
    "driver_path": "clock""#;

fn clocked_response_report(
    clock: Vec<f64>,
    depth: Vec<f64>,
) -> bevy_playtest::report::PlaytestReport {
    let mut app = scripted_app_clocked(depth, vec![0.0], Some(clock));
    run_scenario(
        &mut app,
        &scenario_with_invariant(CLOCKED_RESPONSE_INV, DURATION_S),
    )
    .unwrap()
}

/// Inclusive deadline: a fall observed at exactly elapsed ==
/// window_s fulfils the obligation.
#[test]
fn response_service_at_exact_deadline_passes() {
    let _slot = common::run_slot();
    // armed at clock 1; service at clock 3 = exactly window_s 2.0.
    let report = clocked_response_report(vec![0.0, 1.0, 2.0, 3.0], vec![1.0, 5.0, 5.0, 2.0]);
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "{:?}",
        report.violations
    );
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
}

/// Unserviced at exactly elapsed == window_s fails at the deadline.
#[test]
fn response_unserviced_at_exact_deadline_fails() {
    let _slot = common::run_slot();
    let report = clocked_response_report(vec![0.0, 1.0, 2.0, 3.0], vec![1.0, 5.0, 5.0, 5.0]);
    assert!(report.status.is_game_failure());
    assert!(report.violations.iter().any(|v| v.rule == "response"));
}

/// A late service (drop observed after the deadline) must not pass.
/// A clock jump lands directly on the servicing frame with elapsed 4
/// past window 2: previously the service branch won and cleared the
/// obligation; now the deadline is evaluated and the finding fires.
#[test]
fn response_late_service_after_clock_jump_fails() {
    let _slot = common::run_slot();
    let report = clocked_response_report(vec![0.0, 1.0, 2.0, 5.0], vec![1.0, 5.0, 5.0, 2.0]);
    assert!(report.status.is_game_failure(), "{:?}", report.status);
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "response")
        .expect("late service must produce a response finding");
    assert!(
        finding.detail.contains("late service") && finding.detail.contains("elapsed 4.000"),
        "{}",
        finding.detail
    );
    assert!(
        !finding.detail.contains("shortfall"),
        "late service must not report a (negative) shortfall: {}",
        finding.detail
    );
}

/// A frozen driver clock never elapses the window: the open
/// obligation is harmless through run end.
#[test]
fn response_frozen_clock_keeps_window_open() {
    let _slot = common::run_slot();
    let report = clocked_response_report(vec![0.0, 1.0, 1.0, 1.0], vec![1.0, 5.0, 5.0, 5.0]);
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "{:?}",
        report.violations
    );
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
}

fn validated(inv: &str, duration_s: f32) -> Result<(), ScenarioError> {
    let scenario = scenario_with_invariant(inv, duration_s);
    validate_scenario(&scenario)
}

fn expect_rejected(inv: &str, needle: &str) {
    match validated(inv, DURATION_S) {
        Err(ScenarioError::Rejected(msg)) => assert!(
            msg.to_lowercase().contains(needle),
            "expected the message to mention '{needle}': {msg}"
        ),
        other => panic!("expected Rejected for {inv}, got {other:?}"),
    }
}

#[test]
fn response_rejects_nonpositive_drop() {
    let inv = r#"
    "name": "w",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 0.0,
    "window_s": 1.0"#;
    expect_rejected(inv, "drop");
}
