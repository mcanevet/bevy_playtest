//! Replay certification withdrawal and the surviving record_digest observation.

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::*;

fn scenario_json(extra: &str) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":0.1,"tps":60{extra}}}"#
    ))
    .unwrap()
}

fn moving_cube_app() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_systems(
        bevy_app::Update,
        |mut q: bevy_ecs::prelude::Query<&mut Transform>| {
            for mut t in q.iter_mut() {
                t.translation.x += 0.1;
            }
        },
    );
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app
}

/// verify_replay is withdrawn: the request must be rejected before a run,
/// pointing at the withdrawal explanation.
#[test]
fn verify_replay_is_rejected_in_process() {
    let _slot = common::run_slot();
    let scenario = scenario_json(r#","verify_replay":true"#);
    let mut app = moving_cube_app();
    let err = run_scenario(&mut app, &scenario).expect_err("verify_replay must be rejected");
    assert!(
        matches!(err, bevy_playtest::scenario::ScenarioError::Rejected(_)),
        "must be the Rejected variant: {err:?}"
    );
    let msg = err.to_string();
    assert!(msg.contains("withdrawn"), "{msg}");
    assert!(
        msg.contains("how-to-prove-a-scenario-is-deterministic"),
        "{msg}"
    );
}

/// End-to-end: `record_digest: true` alone must populate
/// `report.state_digest`, one entry per frame starting at 0, and the
/// digests must evolve as game state changes.
#[test]
fn digest_recording_opt_in_populates_report() {
    let _slot = common::run_slot();

    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,"record_digest":true}"#,
    )
    .unwrap();

    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    app.add_systems(
        bevy_app::Update,
        |mut q: bevy_ecs::prelude::Query<&mut Transform>| {
            for mut t in q.iter_mut() {
                t.translation.x += 0.1;
            }
        },
    );

    let report = run_scenario(&mut app, &scenario).unwrap();

    assert!(
        !report.state_digest.is_empty(),
        "state_digest must be populated when record_digest is enabled"
    );
    assert_eq!(
        report.state_digest[0].frame, 0,
        "first digest must be at frame 0"
    );
    assert_eq!(
        report.state_digest.len(),
        report.frame_count as usize,
        "one state digest per recorded frame"
    );
    for w in report.state_digest.windows(2) {
        assert_eq!(w[1].frame, w[0].frame + 1, "frames must be consecutive");
    }
    let distinct = report
        .state_digest
        .iter()
        .map(|d| d.hash)
        .collect::<std::collections::HashSet<_>>();
    assert!(
        distinct.len() > 1,
        "moving-world digests must change across frames"
    );
}

/// Without `record_digest`, the report carries no state-digest series.
#[test]
fn digest_recording_absent_by_default() {
    let _slot = common::run_slot();

    let scenario = scenario_json(r"");
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.state_digest.is_empty(),
        "state_digest must stay empty when record_digest is unset"
    );
}

/// The report schema no longer carries a replay attestation field.
#[test]
fn replay_verified_field_is_gone_from_wire_format() {
    let _slot = common::run_slot();
    let mut app = moving_cube_app();
    let report = run_scenario(&mut app, &scenario_json("")).unwrap();
    let json = serde_json::to_value(&report).unwrap();
    assert!(json.get("replay_verified").is_none(), "{json}");
}
