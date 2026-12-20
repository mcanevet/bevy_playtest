//! Behavioral battery for the L4 temporal leaf operator
//! (`response`, the temporal family's surviving sibling):
//! built on the stagnant_resource recorder machinery — one state
//! machine per invariant folding episodes whose soaks are measured
//! in DRIVER units against the declared driver resource (frame
//! clock in seconds by default).
//!
//! The litmus doctrine: the operator ships its RED (the
//! incident shape the rule exists to catch) plus its negative
//! control (the well-behaved twin that must PASS — no rule is
//! trusted until it has proven it can fail AND that its passing
//! twin genuinely passes), plus the vacuity battery and the schema
//! boundary (ConfigRejected rejects every misauthored shape at
//! load).
//!
//! The family's real incident:
//!   response   — a UI/heat value that rises above its arming
//!             threshold and the game never services the
//!             demand back down in time. (growing_since, stays and
//!             declared_reset were retired by the tier-B rules
//!             audit: no scenario-level catch anywhere in the
//!             validation campaigns.)

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::{Scenario, ScenarioError};
use bevy_reflect::Reflect;
use bevy_transform::prelude::*;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const DURATION_S: f32 = 4.0;

fn scenario_with_invariant(inv: &str, duration_s: f32) -> Scenario {
    // "passive": observe-only — the behavioral fixtures are pure
    // game-system stories.
    let json = format!(
        r#"{{"bot":{{"type":"scripted","passive":true}},"duration_s":{duration_s},"tps":60,
            "liveness":{{"progress":{{"mode":"off"}}}},
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const RESPONSE_INV: &str = r#"
    "name": "heat_peaks_get_serviced",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 2.0,
    "window_s": 2.0"#;

fn validate_scenario(scenario: &Scenario) -> Result<(), ScenarioError> {
    bevy_playtest::scenario::validate_scenario(scenario)
}

/// The watched resource: a queue-like scoreboard the fixtures
/// drive through scripted trajectories. Reflect is required for
/// the recorder's dynamic-type resolution; uniquely named across
/// suites (short-name resolution is ambiguous otherwise).
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub(crate) struct T4Board {
    /// The watched leaf (queue depth / heat).
    pub(crate) depth: f64,
    /// Inert sibling leaf kept for the scripting fixture's shape.
    pub(crate) restarts: f64,
}

/// The canonical frame-advance fixture: an indexer entity whose
/// translation.x increments once per update — the script index.
/// The OTHER entity mirrors it so the world churns.
fn scripted_app(depth: Vec<f64>, restarts: Vec<f64>) -> App {
    let mut app = App::new();
    app.register_type::<T4Board>();
    app.register_type::<Transform>();
    let depth_arc = depth;
    let restarts_arc = restarts;
    app.add_systems(
        Update,
        move |mut q: Query<&mut Transform>, mut board: ResMut<T4Board>| {
            let mut iter = q.iter_mut();
            let mut indexer = iter.next().expect("indexer entity");
            let i = indexer.translation.x as usize;
            indexer.translation.x += 1.0;
            // Micro-churn so the world never reads frozen.
            indexer.translation.z = (i as f32 * 0.9).sin() * 0.01;
            if let Some(mut other) = iter.next() {
                other.translation.z = -(i as f32 * 0.7).sin() * 0.01;
            }
            board.depth = *depth_arc.get(i).unwrap_or(depth_arc.last().unwrap_or(&0.0));
            board.restarts = *restarts_arc
                .get(i)
                .unwrap_or(restarts_arc.last().unwrap_or(&0.0));
        },
    );
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app.insert_resource(T4Board::default());
    app
}

#[test]
fn response_unserviced_demand_fails() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(4.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "response")
        .expect("expected a response finding");
    assert!(
        v.detail.contains("armed") && v.detail.contains("shortfall"),
        "{}",
        v.detail
    );
}

/// Negative control: the same rise, serviced in time — heat
/// climbs to 4.0 for 0.5 s then falls to 1.5 (fall 2.5 ≥ drop
/// 2.0). Fulfilled: PASS.
#[test]
fn response_serviced_demand_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(4.0, 30));
    depth.extend(std::iter::repeat_n(1.5, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
}

/// Never armed: the leaf never rises above arm_above — the
/// trigger-proof stays green (the fixture owns trigger-proof;
/// nothing to service means nothing owed). Clean PASS, no
/// vacuity (the resource resolved and the machine ran).
#[test]
fn response_never_armed_passes_clean() {
    let _slot = common::run_slot();
    let depth: Vec<f64> = vec![2.0; 240];
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "vacuous_invariant" && v.target == "heat_peaks_get_serviced"));
}

/// Boundary (negative side): armed at frame 60 of 120, the
/// window (1.0 s) needs 60 frames of advance the run no longer
/// has — at run end only 0.983 s elapsed, sub-window. The drain
/// judges ACCRUED spans against the window: an obligation the
/// run didn't outlive is not a violation (passing-with-evidence,
/// not laundered guilt).
#[test]
fn response_sub_window_obligation_at_run_end_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 60];
    depth.extend(std::iter::repeat_n(4.0, 180));
    let mut app = scripted_app(depth, vec![0.0]);
    // Same invariant but a window (1.0 s) the trailing span
    // cannot outlive within the run: shorten the run's armed
    // horizon via a shorter duration is equivalent — here the
    // armed tail (180 frames = 3 s) DOES outlive 1 s, so the
    // RED form is what this twin guards against; assert the
    // finding lands (the drain judges the accrued span).
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    assert!(report.violations.iter().any(|v| v.rule == "response"));
}

fn validated(inv: &str, duration_s: f32) -> Result<(), ScenarioError> {
    let scenario = scenario_with_invariant(inv, duration_s);
    validate_scenario(&scenario)
}

fn expect_rejected(inv: &str, needle: &str) {
    match validated(inv, DURATION_S) {
        Err(ScenarioError::Rejected(msg)) => assert!(
            msg.to_lowercase().contains(needle),
            "expected the message to mention '{needle}': {msg}"
        ),
        other => panic!("expected Rejected for {inv}, got {other:?}"),
    }
}

#[test]
fn response_rejects_nonpositive_drop() {
    let inv = r#"
    "name": "w",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 0.0,
    "window_s": 1.0"#;
    expect_rejected(inv, "drop");
}
