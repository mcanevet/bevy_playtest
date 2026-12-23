//! Journey-contract semantics on in-process synthetic worlds: dependent
//! miss suppression, early completion gating, expected-failure behavior,
//! and the unrelated-ERROR regression making a twin control invalid.

use crate::common;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use bevy_input::prelude::ButtonInput;
use bevy_playtest::report::{InputConsumptionWitness, PlaytestReport, PlaytestStatus};
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;

#[derive(Resource, Reflect, Default, Debug)]
#[reflect(Resource, no_auto_register)]
struct Progress {
    stage: u8,
}

#[derive(Component)]
struct Actor;

#[derive(Resource, Default)]
struct EmitError {
    frame: u64,
    fired: bool,
}

fn advance_on_key(
    keys: Res<ButtonInput<KeyCode>>,
    mut progress: ResMut<Progress>,
    mut err: ResMut<EmitError>,
    mut consumption: ResMut<InputConsumptionWitness>,
) {
    if keys.pressed(KeyCode::KeyW) && progress.stage == 0 {
        consumption.consume("KeyW");
        progress.stage = 1;
    }
    if !err.fired && err.frame == 0 {
        log::error!("synthetic journey unrelated error");
        err.fired = true;
    }
}

fn tick_error_at_three(mut err: ResMut<EmitError>) {
    if err.frame == 3 && !err.fired {
        log::error!("synthetic journey unrelated error");
        err.fired = true;
    }
    err.frame = err.frame.saturating_add(1);
}

fn app_with(progress_stage: u8, emit_error_at: Option<u64>) -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.init_resource::<InputConsumptionWitness>();
    app.register_type::<Progress>();
    app.insert_resource(Progress {
        stage: progress_stage,
    });
    app.insert_resource(EmitError {
        frame: emit_error_at.unwrap_or(u64::MAX),
        fired: false,
    });
    app.world_mut()
        .spawn((Actor, bevy_transform::prelude::Transform::default()));
    app.add_systems(
        Update,
        (
            |mut q: Query<&mut bevy_transform::prelude::Transform, With<Actor>>| {
                for mut t in q.iter_mut() {
                    t.translation.x += 0.05;
                }
            },
            advance_on_key.run_if(|_b: Res<ButtonInput<KeyCode>>| true),
            tick_error_at_three,
        ),
    );
    app
}

fn scenario(json: &str) -> Scenario {
    serde_json::from_str(json).expect("scenario parses")
}

const WITNESSED: &str = r#"{
  "name": "journey_contract",
  "bot": {"type": "scripted", "key_presses": [
    {"frame": 5, "key": "KeyW", "hold_frames": 1},
    {"frame": 50, "key": "KeyW", "hold_frames": 1}
  ]},
  "tps": 60,
  "duration_s": 3.0,
  "end_when_all_witnessed": true,
  "observation_window_s": 0.2,
  "liveness": {"timeout_s": 3.0},
  "invariants": [
    {"name": "entered", "rule": "resource_check", "resource": "Progress",
     "path": "stage", "check": "ge", "value": 1, "eventually_s": 1.0}
  ]
}"#;

#[test]
fn early_completion_waits_for_all_inputs_and_observation_window() {
    let _slot = common::run_slot();
    let scenario = scenario(WITNESSED);
    let mut app = app_with(0, None);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert_eq!(report.status, PlaytestStatus::Pass, "{report:?}");
    // Witness held at frame 5, but the second scheduled press is frame 50;
    // then a 0.2s (12-frame) window. Must not stop at the first witness.
    assert!(
        report.frame_count >= 50 + 12,
        "early stop ran before scheduled input + observation window: {} frames",
        report.frame_count
    );
    assert!(
        report.frame_count < 150,
        "early stop did not end the run early: {} frames",
        report.frame_count
    );
    let first_press = report
        .input_trace
        .iter()
        .find(|t| t.code == "KeyW" && t.frame == 5)
        .expect("first press traced");
    assert_eq!(
        first_press.consumed_frame,
        Some(5),
        "game-side witness must stamp consumed_frame"
    );
}

#[test]
fn button_input_without_game_witness_is_not_consumed() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_no_consume_witness",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 1}
          ]},
          "tps": 60,
          "duration_s": 0.3,
          "liveness": {"timeout_s": 0.3},
          "invariants": []
        }"#,
    );
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut()
        .spawn((Actor, bevy_transform::prelude::Transform::default()));
    app.add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>,
         mut q: Query<&mut bevy_transform::prelude::Transform, With<Actor>>| {
            if keys.just_pressed(KeyCode::KeyW) {
                for mut t in q.iter_mut() {
                    t.translation.x += 1.0;
                }
            }
        },
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let entry = report
        .input_trace
        .iter()
        .find(|t| t.code == "KeyW")
        .expect("press traced");
    assert_eq!(entry.translated_frame, Some(5));
    assert_eq!(
        entry.consumed_frame, None,
        "ButtonInput alone must never mark a command consumed"
    );
}

#[test]
fn end_when_all_witnessed_rejects_unsupported_invariant_kind() {
    let scenario: Scenario = serde_json::from_str(
        r#"{
          "name": "journey_contract_bad_kind",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 1}
          ]},
          "tps": 60,
          "duration_s": 0.5,
          "end_when_all_witnessed": true,
          "invariants": [
            {"name": "bounds", "rule": "nodes_in_bounds",
             "min_x": -1.0, "max_x": 1.0}
          ]
        }"#,
    )
    .expect("scenario parses");
    let err = bevy_playtest::scenario::validate_scenario(&scenario)
        .expect_err("unsupported invariant kind must reject");
    let msg = err.to_string();
    assert!(
        msg.contains("end_when_all_witnessed") && msg.contains("bounds"),
        "rejection must name the knob and invariant: {msg}"
    );
}

#[test]
fn expected_failure_runs_to_last_deadline_and_preserves_independent_misses() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_fail",
          "bot": {"type": "scripted", "passive": true},
          "tps": 60,
          "duration_s": 0.6,
          "end_when_all_witnessed": true,
          "observation_window_s": 0.0,
          "liveness": {"timeout_s": 0.6},
          "invariants": [
            {"name": "entered", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.1},
            {"name": "moved", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 2, "eventually_s": 0.2}
          ]
        }"#,
    );
    let mut app = app_with(0, None);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    match &report.status {
        PlaytestStatus::GameFailure { first_unmet, .. } => {
            assert_eq!(first_unmet.as_deref(), Some("resource_check @ entered"))
        }
        other => panic!("expected GameFailure, got {other:?}"),
    }
    let moved = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_check" && v.target == "moved")
        .expect("moved miss present");
    assert_eq!(
        moved.suppressed_by, None,
        "cross-deadline misses must stay independent"
    );
    assert_eq!(
        report.finding_summary.as_ref().map(|s| s.gating),
        Some(2),
        "both cross-deadline misses are independent gating findings"
    );
    assert!(
        report.frame_count >= 36,
        "expected failure must run to the last deadline: {} frames",
        report.frame_count
    );
}

#[test]
fn equivalent_missed_expectations_do_not_suppress_each_other_to_pass() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_equivalent_miss",
          "bot": {"type": "scripted", "passive": true},
          "tps": 60,
          "duration_s": 0.6,
          "liveness": {"timeout_s": 0.6},
          "invariants": [
            {"name": "entered", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.1},
            {"name": "confirmed", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.1}
          ]
        }"#,
    );
    let mut app = app_with(0, None);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    match &report.status {
        PlaytestStatus::GameFailure { first_unmet, .. } => {
            assert_eq!(first_unmet.as_deref(), Some("resource_check @ confirmed"))
        }
        other => panic!("equivalent missed expectations must fail, got {other:?}"),
    }
    let entered = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_check" && v.target == "entered")
        .expect("entered miss present");
    let confirmed = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_check" && v.target == "confirmed")
        .expect("confirmed miss present");
    assert_eq!(entered.suppressed_by.as_deref(), Some("confirmed"));
    assert_eq!(confirmed.suppressed_by, None);
}

fn twin_is_valid(report: &PlaytestReport, expected_first: &str) -> bool {
    let expected = format!("resource_check @ {expected_first}");
    let first_ok = matches!(
        &report.status,
        PlaytestStatus::GameFailure { first_unmet: Some(f), .. } if f == &expected
    );
    if !first_ok || report.capture_lost != 0 || report.log_capture_available != Some(true) {
        return false;
    }
    let (expected_targets, expected_gating): (&[&str], usize) = if expected_first == "entered" {
        (&["entered", "moved"], 2)
    } else {
        (&["moved"], 1)
    };
    let ctx = report.escalation_context;
    let mut gating = 0;
    for v in &report.violations {
        if v.suppressed_by.is_some() {
            continue;
        }
        if v.rule == "resource_check" && expected_targets.contains(&v.target.as_str()) {
            gating += 1;
        } else if !bevy_playtest::report::__internal::is_violation_informational_public(
            v.rule.as_str(),
            v.phase.as_deref(),
            ctx.strict_warnings,
            ctx.require_surface,
            ctx.prelude_errors_gate,
        ) {
            return false;
        }
    }
    gating == expected_gating
}

#[test]
fn unrelated_error_makes_expected_failure_twin_fail() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_error",
          "bot": {"type": "scripted", "passive": true},
          "tps": 60,
          "duration_s": 0.6,
          "liveness": {"timeout_s": 0.6},
          "invariants": [
            {"name": "entered", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.1}
          ]
        }"#,
    );
    let mut app = app_with(0, Some(3));
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.violations.iter().any(|v| v.rule == "log_error"));
    assert!(
        !twin_is_valid(&report, "entered"),
        "an unrelated gating ERROR must invalidate the expected-failure control: {report:?}"
    );
}
#[derive(Resource, Default)]
struct LateWitness {
    tick: u64,
}

#[test]
fn late_witness_does_not_complete_run_early() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_late_witness",
          "bot": {"type": "scripted", "passive": true},
          "tps": 60,
          "duration_s": 0.5,
          "end_when_all_witnessed": true,
          "observation_window_s": 0.0,
          "liveness": {"timeout_s": 0.5},
          "invariants": [
            {"name": "entered", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.1}
          ]
        }"#,
    );
    let mut app = app_with(0, None);
    app.insert_resource(LateWitness::default());
    app.add_systems(
        Update,
        |mut late: ResMut<LateWitness>, mut progress: ResMut<Progress>| {
            late.tick = late.tick.saturating_add(1);
            if late.tick == 11 {
                progress.stage = 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(matches!(report.status, PlaytestStatus::GameFailure { .. }));
    assert!(
        report.frame_count >= 30,
        "late witness past its 0.1s deadline must not satisfy early completion: {} frames",
        report.frame_count
    );
}

#[test]
fn undelivered_scheduled_input_does_not_complete_run_early() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "journey_contract_undelivered_input",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 1}
          ]},
          "tps": 60,
          "duration_s": 0.5,
          "end_when_all_witnessed": true,
          "observation_window_s": 0.0,
          "liveness": {"timeout_s": 0.5},
          "invariants": [
            {"name": "entered", "rule": "resource_check", "resource": "Progress",
             "path": "stage", "check": "ge", "value": 1, "eventually_s": 0.5}
          ]
        }"#,
    );
    let mut app = app_with(1, None);
    app.add_systems(Update, |mut keys: ResMut<ButtonInput<KeyCode>>| {
        keys.clear();
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        report.input_trace.iter().any(|t| t.code == "KeyW"
            && t.status == bevy_playtest::report::InputDeliveryStatus::Undelivered),
        "scheduled press must be traced as undelivered: {:?}",
        report.input_trace
    );
    assert!(
        report.frame_count >= 30,
        "scheduled-but-undelivered input must not satisfy early completion: {} frames",
        report.frame_count
    );
}
