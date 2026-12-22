//! Panic-hook `try_lock` contention drop path: when the active-run lock
//! is held while a panic fires, the panic hook cannot capture the event.
//! The drop must increment capture_lost and fail the run closed.

use bevy_app::App;
use bevy_playtest::report::__internal;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;
use std::sync::atomic::{AtomicBool, Ordering};

static FIRED: AtomicBool = AtomicBool::new(false);

fn scenario() -> Scenario {
    serde_json::from_str(r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.2,"tps":60}"#)
        .unwrap()
}

#[test]
fn panic_hook_try_lock_failure_counts_loss_and_is_inconclusive() {
    FIRED.store(false, Ordering::SeqCst);
    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        if !FIRED.swap(true, Ordering::SeqCst) {
            __internal::with_active_run_mutex_locked_for_test(|| {
                let handle = std::thread::spawn(|| panic!("contended panic"));
                assert!(handle.join().is_err(), "thread must panic");
            });
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = bevy_playtest::run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report.capture_lost > 0,
        "try_lock failure must increment capture_lost"
    );
    assert!(
        report.status.is_inconclusive(),
        "capture loss must fail closed: {:?}",
        report.status
    );
    assert_eq!(report.inconclusive_reason.as_deref(), Some("evidence lost"));
}
