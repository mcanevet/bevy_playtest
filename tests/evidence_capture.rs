//! Evidence-capture fail-closed contracts: message-less events are
//! captured from their fields and gate as log_error.

use bevy_app::App;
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
