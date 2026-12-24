//! Scenario-level prelude ERROR gating choice: default gate, optional
//! non-gating reporting, and EscalationContext backward-compatible
//! serialization.

use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_playtest::report::{EscalationContext, PlaytestStatus};
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::{PlaytestSettleReady, Scenario};
use bevy_transform::prelude::Transform;

static RUN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn app() -> App {
    let mut app = App::new();
    app.add_systems(Startup, |world: &mut World| {
        tracing::error!(boot_code = 5);
        world.spawn(Transform::from_xyz(1.0, 2.0, 0.0));
        PlaytestSettleReady::mark_ready(world);
    });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.1;
        }
    });
    app
}

fn scenario(name: Option<&str>, gate: bool) -> Scenario {
    let name = name
        .map(|n| format!("\"name\": \"{n}\","))
        .unwrap_or_default();
    serde_json::from_str(&format!(
        r#"{{{name}"bot":{{"type":"scripted","seed":42,"passive":true}},
            "duration_s":0.2,"tps":60,"settle_assets":true,
            "prelude_errors_gate":{gate}}}"#
    ))
    .expect("scenario parses")
}

#[test]
fn informational_prelude_error_does_not_suppress_vacuous_run() {
    let _slot = RUN_LOCK.lock().unwrap();
    let mut app = App::new();
    app.add_systems(Startup, |world: &mut World| {
        tracing::error!(boot_code = 5);
        PlaytestSettleReady::mark_ready(world);
    });
    let report = run_scenario(&mut app, &scenario(None, false)).expect("run");
    assert!(
        report.status.is_game_failure(),
        "an informational prelude error must not hide vacuous_run: {:?}",
        report.violations
    );
    assert!(
        report.violations.iter().any(|v| v.rule == "vacuous_run"),
        "vacuous_run must gate when nothing was observable: {:?}",
        report.violations
    );
}

#[test]
fn prelude_errors_gate_false_reports_phase_but_passes() {
    let _slot = RUN_LOCK.lock().unwrap();

    // Default: prelude ERROR gates.
    let default_report = run_scenario(&mut app(), &scenario(None, true)).expect("run");
    assert!(
        default_report.status.is_game_failure(),
        "default must gate prelude ERROR: {:?}",
        default_report.violations
    );
    let finding = default_report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("prelude log_error");
    assert_eq!(finding.phase.as_deref(), Some("prelude"));
    let default_ctx = serde_json::to_value(default_report.escalation_context).unwrap();
    assert!(
        default_ctx.get("prelude_errors_gate").is_none(),
        "true must be omitted for compatibility: {default_ctx}"
    );

    // Opted out: reported with phase, informational, Pass.
    let report = run_scenario(&mut app(), &scenario(None, false)).expect("run");
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "{:?}",
        report.violations
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("prelude log_error must still be reported");
    assert_eq!(finding.phase.as_deref(), Some("prelude"));
    let summary = report.finding_summary.as_ref().expect("summary");
    assert_eq!(summary.gating, 0, "{summary:?}");
    assert!(summary.warn_only >= 1, "{summary:?}");
    let ctx = serde_json::to_value(report.escalation_context).unwrap();
    assert_eq!(
        ctx.get("prelude_errors_gate"),
        Some(&serde_json::json!(false))
    );

    // Explicit serialization shape (true omitted, false emitted).
    let mut ctx = EscalationContext::default();
    let json = serde_json::to_value(ctx).unwrap();
    assert!(json.get("prelude_errors_gate").is_none(), "{json}");
    ctx.prelude_errors_gate = false;
    let json = serde_json::to_value(ctx).unwrap();
    assert_eq!(
        json.get("prelude_errors_gate"),
        Some(&serde_json::json!(false))
    );
}
