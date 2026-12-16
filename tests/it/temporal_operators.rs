//! Behavioral battery for the four L4 temporal leaf operators
//! (`growing_since` / `response` / `stays` / `declared_reset`):
//! the judgement layer's resource-leaf temporal family, built on
//! the stagnant_resource recorder machinery — one state machine
//! per invariant folding episodes whose soaks are measured in
//! DRIVER units against the declared driver resource (frame
//! clock in seconds by default).
//!
//! The litmus doctrine: every operator ships its RED (the
//! incident shape the rule exists to catch) plus its negative
//! control (the well-behaved twin that must PASS — no rule is
//! trusted until it has proven it can fail AND that its passing
//! twin genuinely passes), plus the vacuity battery (never-judged
//! shapes read `vacuous_invariant`, never green) and the schema
//! boundary (ConfigRejected rejects every misauthored shape at
//! load).
//!
//! The family's real incidents:
//!   growing_since — camelback's stuck-queue (queue depth climbs
//!             and never drains within its window: the soft-lock
//!             signature);
//!   response   — a UI/heat value that rises above its arming
//!             threshold and the game never services the
//!             demand back down in time;
//!   stays      — doom's low-health-camper family: once the
//!             predicate establishes, it must HOLD, not flip;
//!   declared_reset — kickflip's session-restart counter: the
//!             signal fires, the state must restore.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::*;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// The watched resource: a queue-like scoreboard the fixtures
/// drive through scripted trajectories. Reflect is required for
/// the recorder's dynamic-type resolution; uniquely named across
/// suites (short-name resolution is ambiguous otherwise).
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub(crate) struct T4Board {
    /// The watched leaf (queue depth / heat / health).
    pub(crate) depth: f64,
    /// The declared-reset signal leaf (a monotonic restart
    /// counter the game raises when IT declares a reset).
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

fn scenario_with_invariant(inv: &str, duration_s: f32) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":{duration_s},"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

/// Duration chosen so at-tpslimit ~60 FPS... use 2.0 s (≈120
/// frames) for all behavioral runs — windows of 1.0 s elapse
/// mid-run, leaving room for post-window behavior.
const DURATION_S: f32 = 2.0;

// ---------------------------------------------------------------------------
// growing_since
// ---------------------------------------------------------------------------

/// RED: the stuck queue. Depth rests at 1, climbs to 5 around
/// frame 30, and STAYS there — a backlog that never drains within
/// its 1.0 s window. The script holds the level past the last
/// entry (the drain judges the still-open episode at run end).
#[test]
fn growing_since_stuck_queue_fails() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 40];
    depth.extend(std::iter::repeat_n(5.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let inv = r#"
    "name": "queue_backlog_drains",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
    crate::golden::check(
        "temporal_operators__growing_since_stuck_queue_fails",
        &report,
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "growing_since")
        .expect("expected a growing_since finding");
    assert!(
        v.detail.contains("rose from baseline") && v.detail.contains("stayed elevated"),
        "{}",
        v.detail
    );
}

/// Negative control: the FLY-BOB. Depth rises to 5 for ~0.5 s
/// (well under the 1.0 s window) then returns to baseline — a
/// transient burst that drains in time. The episode closes
/// sub-window: discarded, PASS.
#[test]
fn growing_since_fly_by_bobble_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(5.0, 30));
    depth.extend(std::iter::repeat_n(1.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let inv = r#"
    "name": "queue_backlog_drains",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "growing_since"));
}

/// Boundary: the elevated episode drains at ALMOST the window —
/// closing at ~0.99 s of advance, sub-window by a hair. PASS (a
/// strict `< window` closure is a drained backlog). Frames 30..90
/// elevated: 60 frames = 1.0 s... use 30..89 = 59 frames ≈ 0.983 s.
#[test]
fn growing_since_sub_window_by_a_hair_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(5.0, 59));
    depth.extend(std::iter::repeat_n(1.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let inv = r#"
    "name": "queue_backlog_drains",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
}

/// Drain boundary: elevated through run END, the last sample far
/// past the rise — the open episode accrues past the 1.0 s window
/// and the DRAIN reports it as a value that stayed elevated
/// through the end of the run.
#[test]
fn growing_since_never_drains_through_run_end() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 30];
    depth.extend(std::iter::repeat_n(5.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let inv = r#"
    "name": "queue_backlog_drains",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "growing_since")
        .expect("drain finding expected");
    assert!(
        v.detail.contains("END OF THE RUN"),
        "the drain wording must name run end: {}",
        v.detail
    );
}

// ---------------------------------------------------------------------------
// response
// ---------------------------------------------------------------------------

const RESPONSE_INV: &str = r#"
    "name": "heat_peaks_get_serviced",
    "rule": "response",
    "resource": "T4Board",
    "path": "depth",
    "arm_above": 3.0,
    "drop": 2.0,
    "window_s": 1.0"#;

/// RED: heat rises above arm_above (3.0) at frame 30, and the
/// game never services it — the value stays at 4.0 for the whole
/// run. Window elapses unserviced: ONE finding with the
/// shortfall.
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
fn response_armed_late_window_unelapsed_by_run_end_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![1.0; 60];
    depth.extend(std::iter::repeat_n(4.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report =
        run_scenario(&mut app, &scenario_with_invariant(RESPONSE_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "response"));
    // Held evidence: the unserviced arming ships a held record —
    // frames observed, the driver trace, no vacuity.
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "heat_peaks_get_serviced")
        .expect("the late arming ships held evidence");
    assert!(held.frames_matched > 0);
    assert!(held.driver_advanced.unwrap_or(0.0) > 0.0);
}

// ---------------------------------------------------------------------------
// stays
// ---------------------------------------------------------------------------

const STAYS_INV: &str = r#"
    "name": "health_stays_low",
    "rule": "stays",
    "resource": "T4Board",
    "path": "depth",
    "check": "le",
    "value": 10.0,
    "window_s": 1.0"#;

/// RED: health rests at 10.0 (predicate le 10 holds), then
/// ESCAPES to 15.0 mid-run — the flip the rule exists to catch.
/// ONE finding AT the escape frame, the excursion the signature.
#[test]
fn stays_flip_after_establishment_fails() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![10.0; 30];
    depth.extend(std::iter::repeat_n(15.0, 200));
    let mut app = scripted_app(depth, vec![0.0]);
    let report = run_scenario(&mut app, &scenario_with_invariant(STAYS_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "stays")
        .expect("expected a stays finding");
    assert!(v.detail.contains("escaped"), "{}", v.detail);
}

/// Negative control: the predicate establishes and HOLDS past the
/// full window — fulfilled, re-arms, holds again, renews...
/// forever. PASS.
#[test]
fn stays_holding_leaf_passes() {
    let _slot = common::run_slot();
    let depth: Vec<f64> = vec![9.0; 240];
    let mut app = scripted_app(depth, vec![0.0]);
    let report = run_scenario(&mut app, &scenario_with_invariant(STAYS_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "stays"));
}

/// Vacuity: the predicate NEVER becomes true across the whole
/// run — a stays rule that verified nothing. GATING
/// `vacuous_invariant`, never green.
#[test]
fn stays_never_established_is_vacuous() {
    let _slot = common::run_slot();
    let depth: Vec<f64> = vec![50.0; 240];
    let mut app = scripted_app(depth, vec![0.0]);
    let report = run_scenario(&mut app, &scenario_with_invariant(STAYS_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "health_stays_low")
        .expect("expected a stays vacuity finding");
    assert!(
        v.detail.contains("never satisfied") || v.detail.contains("stays predicate"),
        "{}",
        v.detail
    );
}

// ---------------------------------------------------------------------------
// declared_reset
// ---------------------------------------------------------------------------

const RESET_INV: &str = r#"
    "name": "session_restart_restores_state",
    "rule": "declared_reset",
    "resource": "T4Board",
    "path": "depth",
    "signal_path": "restarts",
    "restore_to": 0.0,
    "window_s": 1.0"#;

/// RED: the restart counter increments at frame 30 (the game
/// declared a reset) but the state NEVER restores (stays at 7.0).
/// Window elapses unrestored: ONE finding, worst deviation the
/// signature.
#[test]
fn declared_reset_unrestored_fails() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![0.0; 30];
    depth.extend(std::iter::repeat_n(7.0, 200));
    let mut restarts: Vec<f64> = vec![0.0; 30];
    restarts.extend(std::iter::repeat_n(1.0, 200));
    let mut app = scripted_app(depth, restarts);
    let report = run_scenario(&mut app, &scenario_with_invariant(RESET_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "declared_reset")
        .expect("expected a declared_reset finding");
    assert!(
        v.detail.contains("did not reach restore_to"),
        "{}",
        v.detail
    );
}

/// Negative control: the counter increments at frame 30, the
/// state restores to 0.0 within the window (frame 45). Fulfilled:
/// PASS.
#[test]
fn declared_reset_restored_in_time_passes() {
    let _slot = common::run_slot();
    let mut depth: Vec<f64> = vec![0.0; 30];
    depth.extend(std::iter::repeat_n(7.0, 15));
    depth.extend(std::iter::repeat_n(0.0, 200));
    let mut restarts: Vec<f64> = vec![0.0; 30];
    restarts.extend(std::iter::repeat_n(1.0, 200));
    let mut app = scripted_app(depth, restarts);
    let report = run_scenario(&mut app, &scenario_with_invariant(RESET_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(!report.violations.iter().any(|v| v.rule == "declared_reset"));
}

/// Vacuity: the signal never increments — no reset ever happened
/// to owe a restore. GATING `vacuous_invariant`.
#[test]
fn declared_reset_signal_never_incremented_is_vacuous() {
    let _slot = common::run_slot();
    let depth: Vec<f64> = vec![0.0; 240];
    let restarts: Vec<f64> = vec![0.0; 240];
    let mut app = scripted_app(depth, restarts);
    let report = run_scenario(&mut app, &scenario_with_invariant(RESET_INV, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "session_restart_restores_state")
        .expect("expected a declared_reset vacuity finding");
    assert!(v.detail.contains("never incremented"), "{}", v.detail);
}

// ---------------------------------------------------------------------------
// Vacuity + oracle-error battery (all four rules)
// ---------------------------------------------------------------------------

/// The resource never exists: never-resolved = vacuous for every
/// operator (the O1 doctrine — a rule judging nothing reads
/// vacuous, never green). ABSENT means REGISTERED-but-never-
/// inserted (an unregistered name is a loud oracle_error, the
/// sibling test below).
#[test]
fn temporal_operators_on_an_absent_resource_are_vacuous() {
    let _slot = common::run_slot();
    for inv in [
        r#""name": "gs", "rule": "growing_since", "resource": "T4Board", "path": "depth", "window_s": 1.0"#,
        r#""name": "rs", "rule": "response", "resource": "T4Board", "path": "depth", "arm_above": 3.0, "drop": 2.0, "window_s": 1.0"#,
        r#""name": "st", "rule": "stays", "resource": "T4Board", "path": "depth", "check": "le", "value": 10.0, "window_s": 1.0"#,
        r#""name": "dr", "rule": "declared_reset", "resource": "T4Board", "path": "depth", "signal_path": "restarts", "restore_to": 0.0, "window_s": 1.0"#,
    ] {
        let mut app = App::new();
        app.register_type::<T4Board>();
        app.register_type::<Transform>();
        app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
        let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
        assert_eq!(
            report.status,
            PlaytestStatus::Fail,
            "absent-resource {inv} must read vacuous, not pass"
        );
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == "vacuous_invariant"),
            "absent-resource {inv} must carry a vacuous_invariant finding"
        );
    }
}

/// An unregistered resource type name: a loud oracle_error at
/// run time (the recorder's resolution failure), never a silent
/// vacuous green.
#[test]
fn temporal_operators_on_an_unregistered_resource_error_loudly() {
    let _slot = common::run_slot();
    let inv = r#"
    "name": "gs",
    "rule": "growing_since",
    "resource": "NeverRegisteredResource",
    "path": "depth",
    "window_s": 1.0"#;
    let mut app = App::new();
    app.register_type::<Transform>();
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariant(inv, DURATION_S)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Fail);
    assert!(
        report.violations.iter().any(|v| v.rule == "oracle_error"),
        "an unregistered resource must fail loudly, not vacuously"
    );
}

// ---------------------------------------------------------------------------
// Schema boundary: ConfigRejected rejects at load
// ---------------------------------------------------------------------------

use bevy_playtest::scenario::{validate_scenario, ScenarioError};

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
fn window_s_is_required_for_all_four() {
    for rule in ["growing_since", "response", "stays", "declared_reset"] {
        let inv =
            format!(r#""name": "w", "rule": "{rule}", "resource": "T4Board", "path": "depth""#);
        let scenario = scenario_with_invariant(&inv, DURATION_S);
        match validate_scenario(&scenario) {
            Err(ScenarioError::Rejected(msg)) => assert!(
                msg.contains("window_s"),
                "{rule} windowless must name window_s: {msg}"
            ),
            other => panic!("{rule} without window_s must reject, got {other:?}"),
        }
    }
}

#[test]
fn window_exceeding_duration_is_rejected() {
    let inv = r#"
    "name": "w",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 5.0"#;
    expect_rejected(inv, "duration");
}

#[test]
fn lone_driver_half_is_rejected() {
    let inv = r#"
    "name": "w",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0,
    "driver_resource": "T4Board""#;
    expect_rejected(inv, "driver");
}

#[test]
fn driver_rate_without_driver_is_rejected() {
    let inv = r#"
    "name": "w",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0,
    "driver_units_per_second": 2.0"#;
    expect_rejected(inv, "driver");
}

#[test]
fn stays_rejects_equals_check() {
    let inv = r#"
    "name": "w",
    "rule": "stays",
    "resource": "T4Board",
    "path": "depth",
    "check": "equals",
    "value": 10.0,
    "window_s": 1.0"#;
    expect_rejected(inv, "band");
}

#[test]
fn declared_reset_rejects_signal_path_equal_to_path() {
    let inv = r#"
    "name": "w",
    "rule": "declared_reset",
    "resource": "T4Board",
    "path": "depth",
    "signal_path": "depth",
    "restore_to": 0.0,
    "window_s": 1.0"#;
    expect_rejected(inv, "signal_path");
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

#[test]
fn foreign_operator_fields_are_rejected_cross_rule() {
    // arm_above on growing_since: foreign.
    expect_rejected(
        r#""name": "w", "rule": "growing_since", "resource": "T4Board", "path": "depth",
           "window_s": 1.0, "arm_above": 3.0"#,
        "arm_above",
    );
    // signal_path on growing_since: foreign.
    expect_rejected(
        r#""name": "w", "rule": "growing_since", "resource": "T4Board", "path": "depth",
           "window_s": 1.0, "signal_path": "restarts""#,
        "signal_path",
    );
    // tolerance on stays: foreign (no slack in a band predicate).
    expect_rejected(
        r#""name": "w", "rule": "stays", "resource": "T4Board", "path": "depth",
           "check": "le", "value": 10.0, "window_s": 1.0, "tolerance": 0.1"#,
        "tolerance",
    );
    // drop on stays: foreign.
    expect_rejected(
        r#""name": "w", "rule": "stays", "resource": "T4Board", "path": "depth",
           "check": "le", "value": 10.0, "window_s": 1.0, "drop": 1.0"#,
        "drop",
    );
    // restore_to on response: foreign.
    expect_rejected(
        r#""name": "w", "rule": "response", "resource": "T4Board", "path": "depth",
           "arm_above": 3.0, "drop": 2.0, "window_s": 1.0, "restore_to": 0.0"#,
        "restore_to",
    );
    // arm_above on declared_reset: foreign.
    expect_rejected(
        r#""name": "w", "rule": "declared_reset", "resource": "T4Board", "path": "depth",
           "signal_path": "restarts", "restore_to": 0.0, "window_s": 1.0, "arm_above": 3.0"#,
        "arm_above",
    );
}

#[test]
fn check_value_are_rejected_on_baseline_operators() {
    // growing_since: baseline is OBSERVED, never declared.
    expect_rejected(
        r#""name": "w", "rule": "growing_since", "resource": "T4Board", "path": "depth",
           "window_s": 1.0, "check": "le", "value": 10.0"#,
        "check",
    );
    // declared_reset: restore_to declares the target, not check/value.
    expect_rejected(
        r#""name": "w", "rule": "declared_reset", "resource": "T4Board", "path": "depth",
           "signal_path": "restarts", "restore_to": 0.0, "window_s": 1.0, "check": "le",
           "value": 10.0"#,
        "check",
    );
}

#[test]
fn tolerance_is_legal_on_growing_since_and_declared_reset() {
    // tolerance is AUTHORED (not defaulted) on the two jitter-
    // guard operators — the guard must not reject it as a
    // foreign DTC knob. A regression here is the reserved-field
    // hole in reverse: the author writes a legal knob, the
    // harness rejects the whole scenario.
    let growing = r#"
    "name": "w",
    "rule": "growing_since",
    "resource": "T4Board",
    "path": "depth",
    "window_s": 1.0,
    "tolerance": 0.25"#;
    match validated(growing, DURATION_S) {
        Ok(()) => {}
        other => panic!(
            "tolerance on growing_since must validate (the jitter guard is \
             authored grammar): {other:?}"
        ),
    }
    let reset = r#"
    "name": "w",
    "rule": "declared_reset",
    "resource": "T4Board",
    "path": "depth",
    "signal_path": "restarts",
    "restore_to": 0.0,
    "window_s": 1.0,
    "tolerance": 0.05"#;
    match validated(reset, DURATION_S) {
        Ok(()) => {}
        other => panic!(
            "tolerance on declared_reset must validate (the restore slack is \
             authored grammar): {other:?}"
        ),
    }
    // And the negative control: tolerance stays FOREIGN on
    // response/stays (no slack in an armed-demand window or a
    // band predicate — the band IS the declaration).
    expect_rejected(
        r#""name": "w", "rule": "response", "resource": "T4Board", "path": "depth",
           "arm_above": 3.0, "drop": 2.0, "window_s": 1.0, "tolerance": 0.1"#,
        "tolerance",
    );
    expect_rejected(
        r#""name": "w", "rule": "stays", "resource": "T4Board", "path": "depth",
           "check": "le", "value": 10.0, "window_s": 1.0, "tolerance": 0.1"#,
        "tolerance",
    );
}

#[test]
fn radius_cap_watch_path_and_other_foreign_knobs_reject() {
    // Per-field foreign-knob rejections: each is either routed
    // to its owning rule's error or to the combined guard —
    // either way, load-time Rejected, never a silent ignore.
    expect_rejected(
        r#""name": "w", "rule": "growing_since", "resource": "T4Board", "path": "depth",
           "window_s": 1.0, "radius": 1.0"#,
        "radius",
    );
    expect_rejected(
        r#""name": "w", "rule": "response", "resource": "T4Board", "path": "depth",
           "arm_above": 3.0, "drop": 2.0, "window_s": 1.0, "cap": 5"#,
        "cap",
    );
    expect_rejected(
        r#""name": "w", "rule": "stays", "resource": "T4Board", "path": "depth",
           "check": "le", "value": 10.0, "window_s": 1.0, "watch_path": "other""#,
        "watch_path",
    );
    expect_rejected(
        r#""name": "w", "rule": "declared_reset", "resource": "T4Board", "path": "depth",
           "signal_path": "restarts", "restore_to": 0.0, "window_s": 1.0,
           "order_selector": {"with_component": {"name": "X"}}"#,
        "order_selector",
    );
    // target_selector: the resource-leaf vocabulary belongs to
    // component tiers.
    expect_rejected(
        r#""name": "w", "rule": "stays", "resource": "T4Board", "path": "depth",
           "check": "le", "value": 10.0, "window_s": 1.0,
           "target_selector": {"with_component": {"name": "X"}}"#,
        "target_selector",
    );
}
