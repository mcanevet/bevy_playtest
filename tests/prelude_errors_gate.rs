//! Scenario-level prelude ERROR gating choice: default gate, optional
//! non-gating reporting, issue-gate agreement, and EscalationContext
//! backward-compatible serialization.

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
fn prelude_errors_gate_false_reports_phase_but_passes_and_agrees_with_issue_gate() {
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

    // Issue gate agreement: a non-empty issues file forces adjudication;
    // the informational prelude log_error must not count as NEW and flip
    // the opted-out run to GameFailure.
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_prelude_gate_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let issues_path = dir.join("bevy_playtest.issues.json");
    std::fs::write(
        &issues_path,
        r#"{"schema_version":1,"issues":[{"id":"BP-001","fingerprint":"deadbeef","scenario_key":"other","rule":"log_error","target":"whatever","status":"open"}]}"#,
    )
    .unwrap();
    let _env = EnvGuard::set("BEVY_PLAYTEST_ISSUES_FILE", issues_path.to_str().unwrap());
    let named = scenario(Some("prelude-nongating"), false);
    let report = run_scenario(&mut app(), &named).expect("run with issues file");
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "non-gating prelude log_error must not be NEW in the issue gate: {:?}",
        report.violations
    );
    assert!(report.issue_gate.is_some(), "issues file must be consulted");
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("prelude log_error reported");
    assert_eq!(finding.phase.as_deref(), Some("prelude"));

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
