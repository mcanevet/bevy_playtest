//! Behavioral battery for the top-level `finding_summary` block
//! (anti-false-confidence): the skim-guard counts joined over the
//! report's own rows — gating vs informational/warn-only entries.
//!
//! The incident class behind the block: a warn-only finding hid among
//! gating-shaped rows. The summary puts the split at the top of the
//! report where a skimmer cannot miss it.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::run_scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::{Transform, TransformPlugin};

fn scenario_with_invariants(invs: &str) -> bevy_playtest::scenario::Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{invs}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const COINS_NONNEGATIVE: &str = r#"
    "name": "coins_nonnegative",
    "rule": "resource_check",
    "resource": "SummaryBoard",
    "path": "score",
    "check": "ge",
    "value": 0"#;

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct SummaryBoard {
    score: f64,
}

/// Informational entries (`log_warn` by default) count as
/// `warn_only`, never `gating` — the two classes a skimmer most easily
/// merges are split in the summary itself.
#[test]
fn informational_note_counts_warn_only_not_gating() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<SummaryBoard>();
    app.register_type::<Transform>();
    app.insert_resource(SummaryBoard { score: 1.0 });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.01;
        }
    });
    app.add_systems(Update, || tracing::warn!("deliberate warn"));
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let summary = report.finding_summary.as_ref().expect("summary present");
    assert_eq!(summary.gating, 0);
    assert!(summary.warn_only >= 1, "the warn entry counts warn_only");
}

/// A CLEAN pass — nothing warned — carries an honest zero-block, not an
/// absent one: absence is reserved for crash stubs and pre-field
/// reports, never for "nothing to say".
#[test]
fn clean_pass_carries_zero_summary() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<SummaryBoard>();
    app.register_type::<Transform>();
    app.insert_resource(SummaryBoard { score: 1.0 });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let summary = report.finding_summary.as_ref().expect("summary present");
    assert_eq!(summary.gating, 0);
    assert_eq!(summary.warn_only, 0);
}

/// The summary serializes with stable wire names and deserializes
/// back — consumers parse it as structured data.
#[test]
fn summary_serializes_stably() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<SummaryBoard>();
    app.register_type::<Transform>();
    app.insert_resource(SummaryBoard { score: 1.0 });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    let json = serde_json::to_value(&report).unwrap();
    let fs = json.get("finding_summary").expect("finding_summary key");
    for key in ["gating", "warn_only"] {
        assert!(fs.get(key).is_some(), "summary key {key}");
    }
    let back: serde_json::Value = serde_json::from_value(fs.clone()).unwrap();
    assert_eq!(back["gating"], 0);
}

/// Crash stubs never claim a summary: absence is "not summarized",
/// never "clean".
#[test]
fn crash_stub_has_no_summary() {
    let report = bevy_playtest::report::PlaytestReport::crashed_empty();
    assert!(report.finding_summary.is_none());
}

/// A scenario_error report is its own gating finding: the summary
/// counts it as gating even though the run never executed (the
/// public-API contract — no escalation context applies).
#[test]
fn scenario_error_summary_counts_itself_gating() {
    let report = bevy_playtest::report::PlaytestReport::scenario_error("bad scenario");
    let summary = report
        .finding_summary
        .as_ref()
        .expect("a scenario_error report summarizes its own row");
    assert_eq!(summary.gating, 1);
    assert_eq!(summary.warn_only, 0);
}

/// A moving entity: keeps the run observable for the oracles
/// (vacuity guard, frozen-world) without asserting anything about
/// it — same shape as the driver-smoke suite's fixture.
fn observable_moving_entity(app: &mut App) {
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for (i, mut t) in q.iter_mut().enumerate() {
            t.translation.x = (i as f32) + 1.0;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
}

/// THE ESCALATION CONTRACT: a `strict_warnings` run that fails on a
/// `log_warn` entry must count that entry as GATING — the summary
/// uses the same contextual classifier as the verdict, so it can
/// never tell a skimmer "these didn't gate" about the very findings
/// that failed the run.
#[test]
fn strict_escalated_warn_counts_gating_on_fail_report() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.add_systems(Update, || tracing::warn!("deliberate warn"));
    observable_moving_entity(&mut app);
    let scen: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":1.0,"tps":60,
            "invariants":[],"strict_warnings":true}"#,
    )
    .unwrap();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert!(
        report.violations.iter().any(|v| v.rule == "log_warn"),
        "the warn entry must be present for its escalation to be the story"
    );
    assert!(report.status.is_game_failure());
    let summary = report
        .finding_summary
        .as_ref()
        .expect("a failing run carries the summary");
    assert!(
        summary.gating >= 1,
        "an escalated log_warn must count GATING (the findings that \
         failed the run), got gating={} warn_only={}",
        summary.gating,
        summary.warn_only
    );
    assert_eq!(summary.warn_only, 0, "the warn entry is the gating one");
}

/// The context cuts the other way by default: the SAME warn-shaped
/// entry on a NON-escalated run is informational — counted warn_only
/// while the run still passes. The two tests together pin that the
/// classifier is CONTEXTUAL, not name-only.
#[test]
fn non_escalated_warn_stays_warn_only_on_pass_report() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.add_systems(Update, || tracing::warn!("deliberate warn"));
    observable_moving_entity(&mut app);
    let scen: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":1.0,"tps":60,
            "invariants":[]}"#,
    )
    .unwrap();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let summary = report.finding_summary.as_ref().expect("summary present");
    assert_eq!(summary.gating, 0);
    assert!(
        summary.warn_only >= 1,
        "the non-escalated log_warn entry counts warn_only"
    );
}
