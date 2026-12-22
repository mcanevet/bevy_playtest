//! Crash outranks evidence loss, while capture_lost remains reported.

use bevy_app::App;
use bevy_playtest::report::__internal;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;
use std::sync::atomic::{AtomicUsize, Ordering};

fn scenario() -> Scenario {
    serde_json::from_str(r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.2,"tps":60}"#)
        .unwrap()
}

static TICKS: AtomicUsize = AtomicUsize::new(0);

#[test]
fn crash_outranks_capture_loss_and_reports_loss() {
    TICKS.store(0, Ordering::SeqCst);
    let previous = __internal::set_capture_buffer_cap_for_test(1);
    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        let tick = TICKS.fetch_add(1, Ordering::SeqCst);
        if tick < 3 {
            tracing::error!(code = 9);
        } else {
            panic!("boom after overflow");
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    __internal::set_capture_buffer_cap_for_test(previous);

    assert!(
        report.status.is_crash(),
        "crash must outrank capture loss: {:?}",
        report.status
    );
    assert!(
        report.capture_lost > 0,
        "capture loss must still be reported on a crash"
    );
    assert_eq!(report.inconclusive_reason.as_deref(), Some("evidence lost"));
}
