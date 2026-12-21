//! Evidence-capture fail-closed contracts: message-less events are
//! captured from their fields and gate as log_error.

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Res;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

static RUN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn scenario() -> Scenario {
    serde_json::from_str(r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.2,"tps":60}"#)
        .unwrap()
}

#[test]
fn message_less_error_with_fields_gates() {
    let _slot = RUN_LOCK.lock().unwrap();
    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::error!(code = 3);
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.capture_lost, 0, "no drops expected");
    assert!(
        report.status.is_game_failure(),
        "message-less ERROR must gate: {:?}",
        report.violations
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("message-less log_error must be captured");
    assert!(
        finding.detail.contains("code=3"),
        "field list must be recorded: {}",
        finding.detail
    );
    assert_eq!(finding.phase.as_deref(), Some("run"));
}

struct SetupErrorLogPlugin;

impl Plugin for SetupErrorLogPlugin {
    fn build(&self, _app: &mut App) {}
    fn finish(&self, _app: &mut App) {
        tracing::error!(setup_code = 4);
    }
}

#[test]
fn setup_phase_log_is_captured_with_phase() {
    let _slot = RUN_LOCK.lock().unwrap();
    let mut app = App::new();
    app.add_plugins(SetupErrorLogPlugin);
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.capture_lost, 0, "no drops expected");
    assert!(
        report.status.is_game_failure(),
        "setup ERROR must gate: {:?}",
        report.violations
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("setup log_error must be captured");
    assert!(
        finding.detail.contains("setup_code=4"),
        "{}",
        finding.detail
    );
    assert_eq!(finding.phase.as_deref(), Some("setup"));
}

#[test]
fn finalize_phase_log_carries_phase_label() {
    let _slot = RUN_LOCK.lock().unwrap();
    let mut app = App::new();
    app.add_systems(
        bevy_app::Update,
        |state: Res<bevy_playtest::report::__internal::RunState>| {
            // Force the finalize phase label on a captured event and verify
            // it survives into the report.
            if state.frame == 0 {
                bevy_playtest::report::__internal::set_capture_phase_for_test("finalize");
                tracing::error!(finalize_code = 11);
            }
        },
    );
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("finalize log_error must be captured");
    assert!(
        finding.detail.contains("finalize_code=11"),
        "{}",
        finding.detail
    );
    assert_eq!(finding.phase.as_deref(), Some("finalize"));
    assert!(!matches!(report.status, PlaytestStatus::Pass));
}
