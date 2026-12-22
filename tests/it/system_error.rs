//! Bevy ECS system-error finding twins (`system_error`): the harness wraps the
//! app's error handler, records `BevyError` + `ErrorContext::System`, and
//! delegates to the original handler unchanged.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::error::{BevyError, ErrorContext, Severity};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":42,"passive":true},
            "duration_s":0.2,"tps":60}"#,
    )
    .expect("scenario parses")
}

fn observable_app() -> App {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default());
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, |mut q: Query<&mut Transform>, mut t: Local<f32>| {
        *t += 0.05;
        for mut tr in q.iter_mut() {
            tr.translation.y = 0.01 * t.sin();
        }
    });
    app
}

fn failing_system() -> Result<(), BevyError> {
    Err(BevyError::new(Severity::Error, "score went negative: -42"))
}

static CALLS: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<(String, String)>> = Mutex::new(None);

fn recording_custom_handler(error: BevyError, ctx: ErrorContext) {
    CALLS.fetch_add(1, Ordering::SeqCst);
    *LAST.lock().unwrap() = Some((ctx.name().to_string(), error.to_string()));
}

#[test]
fn system_error_is_detected_and_original_handler_still_runs() {
    let _slot = common::run_slot();
    CALLS.store(0, Ordering::SeqCst);
    *LAST.lock().unwrap() = None;

    let mut app = observable_app();
    app.add_systems(Update, failing_system);
    app.set_error_handler(recording_custom_handler);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report.status.is_game_failure(),
        "system_error must gate like panic/log_error: {:?}",
        report.violations
    );
    let findings: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "system_error")
        .collect();
    assert_eq!(
        findings.len(),
        1,
        "one aggregated finding per system/error: {:?}",
        report.violations
    );
    let finding = findings[0];
    assert!(
        finding.target.contains("failing_system"),
        "target names the failing system: {}",
        finding.target
    );
    assert!(
        finding.detail.contains("score went negative: -42"),
        "{}",
        finding.detail
    );
    assert!(
        finding.detail.contains("severity Error"),
        "{}",
        finding.detail
    );
    assert!(
        finding.count >= 2,
        "runs every frame: count={}",
        finding.count
    );

    let calls = CALLS.load(Ordering::SeqCst);
    assert!(calls >= 2, "original custom handler must keep executing");
    let last = LAST.lock().unwrap().clone().expect("handler saw the error");
    assert!(last.0.contains("failing_system"), "{:?}", last);
    assert!(last.1.contains("score went negative: -42"), "{:?}", last);
}

#[test]
fn ignore_handler_is_preserved_while_error_is_still_reported() {
    let _slot = common::run_slot();
    let mut app = observable_app();
    // Severity::Panic would crash under the default handler; the game chose
    // ignore, which must stay non-crashing while the harness still records it.
    fn fatal_but_ignored() -> Result<(), BevyError> {
        Err(BevyError::new(Severity::Panic, "ignored system failure"))
    }
    app.add_systems(Update, fatal_but_ignored);
    app.set_error_handler(bevy_ecs::error::ignore);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(!report.status.is_crash(), "ignore stays non-panicking");
    assert!(report.status.is_game_failure());
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "system_error")
        .expect("system_error must be recorded despite ignore");
    assert!(
        finding.target.contains("fatal_but_ignored"),
        "{}",
        finding.target
    );
    assert!(
        finding.detail.contains("ignored system failure"),
        "{}",
        finding.detail
    );
}

#[test]
fn panic_handler_still_panics_after_recording() {
    let _slot = common::run_slot();
    let mut app = observable_app();
    fn panicking_system() -> Result<(), BevyError> {
        Err(BevyError::new(Severity::Error, "handler will panic"))
    }
    app.add_systems(Update, panicking_system);
    app.set_error_handler(bevy_ecs::error::panic);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report.status.is_crash(),
        "original panic handler must still crash the run"
    );
    assert!(
        report.violations.iter().any(|v| v.rule == "system_error"),
        "recorded before delegating: {:?}",
        report.violations
    );
    assert!(
        report.violations.iter().any(|v| v.rule == "panic"),
        "panic hook still observes the panic: {:?}",
        report.violations
    );
}

#[test]
fn no_error_means_no_system_error_and_no_handler_call() {
    let _slot = common::run_slot();
    CALLS.store(0, Ordering::SeqCst);
    let mut app = observable_app();
    app.set_error_handler(recording_custom_handler);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report.violations.iter().any(|v| v.rule == "system_error"),
        "{:?}",
        report.violations
    );
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
}

struct FinishHandlerPlugin;
impl Plugin for FinishHandlerPlugin {
    fn build(&self, _app: &mut App) {}
    fn finish(&self, app: &mut App) {
        app.set_error_handler(recording_custom_handler);
    }
}

#[test]
fn handler_set_during_plugin_finish_is_wrapped() {
    let _slot = common::run_slot();
    CALLS.store(0, Ordering::SeqCst);
    let mut app = observable_app();
    app.add_plugins(FinishHandlerPlugin);
    app.add_systems(Update, failing_system);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report.violations.iter().any(|v| v.rule == "system_error"),
        "a handler installed by plugin finish must be wrapped: {:?}",
        report.violations
    );
    assert!(
        CALLS.load(Ordering::SeqCst) > 0,
        "finish handler must still run"
    );
}

struct EnvGuard {
    key: &'static str,
    prev: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let prev = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, prev }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

#[test]
fn early_return_restores_handler_resource_absence_or_value() {
    let _slot = common::run_slot();

    // Absent originally: force_single_threaded fails on missing Schedules.
    let mut app = observable_app();
    app.world_mut().remove_resource::<Schedules>();
    let mut single = scenario();
    single.single_threaded = true;
    let err = run_scenario(&mut app, &single).unwrap_err();
    assert!(err.to_string().contains("Schedules"), "{err}");
    assert!(
        app.world()
            .get_resource::<bevy_ecs::error::FallbackErrorHandler>()
            .is_none(),
        "absent handler resource must be absent again after early return"
    );

    // Present originally: named scenario + explicitly-set empty issues path
    // reaches the gate-tail `LoadOutcome::resolve` error (after install).
    let mut app = observable_app();
    app.set_error_handler(recording_custom_handler);
    let before = app.world().fallback_error_handler();
    let named: Scenario = serde_json::from_str(
        r#"{"name":"early_return_restores",
            "bot":{"type":"scripted","seed":42,"passive":true},
            "duration_s":0.2,"tps":60}"#,
    )
    .expect("scenario parses");
    let _env = EnvGuard::set(bevy_playtest::battery::ENV_ISSUES_FILE, "");
    let err = run_scenario(&mut app, &named).unwrap_err();
    assert!(
        err.to_string()
            .contains("BEVY_PLAYTEST_ISSUES_FILE is empty"),
        "{err}"
    );
    let after = app.world().fallback_error_handler();
    assert!(
        std::ptr::fn_addr_eq(after, before),
        "custom handler must be restored after early return"
    );
    assert!(
        app.world()
            .get_resource::<bevy_ecs::error::FallbackErrorHandler>()
            .is_some(),
        "originally-present resource must remain present"
    );
}

#[cfg(feature = "ensure")]
#[test]
fn setup_panic_restores_handler_and_reports_setup_crash() {
    let _slot = common::run_slot();
    let mut app = observable_app();
    app.set_error_handler(recording_custom_handler);
    let before = app.world().fallback_error_handler();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"panic_restore",
            "bot":{"type":"scripted","seed":42,"passive":true},
            "duration_s":0.2,"tps":60,
            "ensure":{"entries":[{"name":"x","op":{"resource":{
                "resource":"Whatever","value":{}}}}]}}"#,
    )
    .expect("scenario parses");
    // Force the setup-time registry expect to panic after wrapper install.
    app.world_mut()
        .remove_resource::<bevy_ecs::reflect::AppTypeRegistry>();
    let report = run_scenario(&mut app, &scenario).expect("setup panic becomes a report");
    match &report.status {
        PlaytestStatus::Crash {
            phase,
            message,
            location,
        } => {
            assert_eq!(phase, "setup", "setup panic phase");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("AppTypeRegistry")),
                "panic message preserved: {message:?}"
            );
            assert!(location.is_some());
        }
        other => panic!("expected Crash{{phase:setup}}, got {other:?}"),
    }
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "panic" && v.phase.as_deref() == Some("setup")),
        "captured setup panic must carry phase setup: {:?}",
        report.violations
    );
    let after = app.world().fallback_error_handler();
    assert!(
        std::ptr::fn_addr_eq(after, before),
        "setup unwind must restore the custom handler"
    );
}

struct FinishPanicPlugin;
impl Plugin for FinishPanicPlugin {
    fn build(&self, _app: &mut App) {}
    fn finish(&self, _app: &mut App) {
        panic!("finish bomb");
    }
}

struct CleanupPanicPlugin;
impl Plugin for CleanupPanicPlugin {
    fn build(&self, _app: &mut App) {}
    fn cleanup(&self, _app: &mut App) {
        panic!("cleanup bomb");
    }
}

#[test]
fn finish_panic_becomes_setup_crash_report() {
    let _slot = common::run_slot();
    let mut app = observable_app();
    app.add_plugins(FinishPanicPlugin);
    let report = run_scenario(&mut app, &scenario()).expect("panic becomes a report");
    match &report.status {
        PlaytestStatus::Crash { phase, message, .. } => {
            assert_eq!(phase, "setup");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("finish bomb")),
                "{message:?}"
            );
        }
        other => panic!("expected setup Crash, got {other:?}"),
    }
}

#[test]
fn cleanup_panic_becomes_setup_crash_report() {
    let _slot = common::run_slot();
    let mut app = observable_app();
    app.add_plugins(CleanupPanicPlugin);
    let report = run_scenario(&mut app, &scenario()).expect("panic becomes a report");
    match &report.status {
        PlaytestStatus::Crash { phase, message, .. } => {
            assert_eq!(phase, "setup");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("cleanup bomb")),
                "{message:?}"
            );
        }
        other => panic!("expected setup Crash, got {other:?}"),
    }
}

#[derive(bevy_app::AppLabel, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SubAppLabel;

static SUB_CALLS: AtomicUsize = AtomicUsize::new(0);
static MAIN_CALLS: AtomicUsize = AtomicUsize::new(0);

fn main_distinct_handler(_error: BevyError, _ctx: ErrorContext) {
    MAIN_CALLS.fetch_add(1, Ordering::SeqCst);
}

fn sub_distinct_handler(_error: BevyError, _ctx: ErrorContext) {
    SUB_CALLS.fetch_add(1, Ordering::SeqCst);
}

fn sub_failing_system() -> Result<(), BevyError> {
    Err(BevyError::new(Severity::Error, "sub-app boom"))
}

#[test]
fn preexisting_subapp_distinct_handler_is_wrapped_and_restored() {
    let _slot = common::run_slot();
    MAIN_CALLS.store(0, Ordering::SeqCst);
    SUB_CALLS.store(0, Ordering::SeqCst);
    let mut app = observable_app();
    app.add_systems(Update, failing_system);
    app.set_error_handler(main_distinct_handler);

    let mut sub = bevy_app::SubApp::new();
    sub.update_schedule = Some(bevy_app::First.intern());
    sub.insert_resource(bevy_ecs::error::FallbackErrorHandler(sub_distinct_handler));
    sub.add_systems(bevy_app::First, sub_failing_system);
    app.insert_sub_app(SubAppLabel, sub);

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "system_error" && v.target.contains("sub_failing_system")),
        "sub-app system error must be captured: {:?}",
        report.violations
    );
    assert!(
        MAIN_CALLS.load(Ordering::SeqCst) > 0,
        "main handler must run"
    );
    assert!(SUB_CALLS.load(Ordering::SeqCst) > 0, "sub handler must run");

    assert!(
        std::ptr::fn_addr_eq(
            app.world().fallback_error_handler(),
            main_distinct_handler as bevy_ecs::error::ErrorHandler,
        ),
        "main handler restored"
    );
    let sub_world = app.get_sub_app(SubAppLabel).unwrap().world();
    assert!(
        std::ptr::fn_addr_eq(
            sub_world.fallback_error_handler(),
            sub_distinct_handler as bevy_ecs::error::ErrorHandler,
        ),
        "distinct sub-app handler restored"
    );
}
