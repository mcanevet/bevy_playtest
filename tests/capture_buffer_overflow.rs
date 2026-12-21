//! Forced capture-buffer overflow: dropped events increment
//! capture_lost and fail the run closed as Inconclusive.

use bevy_app::App;
use bevy_playtest::report::__internal;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

fn scenario() -> Scenario {
    serde_json::from_str(r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.2,"tps":60}"#)
        .unwrap()
}

#[test]
fn forced_buffer_overflow_reports_loss_and_inconclusive() {
    let previous = __internal::set_capture_buffer_cap_for_test(1);
    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::error!(code = 7);
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    __internal::set_capture_buffer_cap_for_test(previous);

    assert!(
        report.capture_lost >= 2,
        "three emitted ERRORs with cap 1 must lose at least two, got {}",
        report.capture_lost
    );
    assert!(
        report.status.is_inconclusive(),
        "capture loss must fail closed: {:?}",
        report.status
    );
    assert_eq!(report.inconclusive_reason.as_deref(), Some("evidence lost"));
}
