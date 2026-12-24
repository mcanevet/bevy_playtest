//! End-to-end smoke: run_scenario against a minimal headless app.

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

fn minimal_app() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    App::new()
}

/// A moving entity: keeps the run observable for the oracles
/// (vacuity guard, frozen-world) without asserting anything about it.
fn spawn_observable_entity(app: &mut App) {
    app.add_systems(
        bevy_app::Update,
        |mut q: bevy_ecs::prelude::Query<&mut bevy_transform::prelude::Transform>| {
            for (i, mut t) in q.iter_mut().enumerate() {
                t.translation.x = (i as f32) + 1.0;
            }
        },
    );
    app.world_mut()
        .spawn(bevy_transform::prelude::Transform::from_xyz(0.0, 0.0, 0.0));
}

#[test]
fn explorer_run_passes_on_minimal_app() {
    let _slot = common::run_slot();
    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert_eq!(report.frame_count, 6);
    assert!(report.violations.is_empty());
    assert!(report.wall_time_s >= 0.0);
    assert_eq!(report.harness_mode, "in_process");
}

#[test]
fn key_presses_drive_a_real_system() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;
    // A game system that flips a resource when W is pressed.
    #[derive(Resource, Default)]
    struct ObservedPresses(u32);

    fn observe_keys(
        mut events: bevy_ecs::prelude::MessageReader<bevy_input::keyboard::KeyboardInput>,
        mut presses: ResMut<ObservedPresses>,
    ) {
        for e in events.read() {
            if e.key_code == bevy_input::keyboard::KeyCode::KeyW
                && e.state == bevy_input::ButtonState::Pressed
            {
                presses.0 += 1;
            }
        }
    }

    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":7,"key_presses":[{"key":"w","frame":3,"hold_frames":1}]},"duration_s":0.2,"tps":60}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.add_message::<bevy_input::keyboard::KeyboardInput>();
    app.insert_resource(ObservedPresses::default());
    app.add_systems(bevy_app::Update, observe_keys);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert_eq!(
        app.world().get_resource::<ObservedPresses>().unwrap().0,
        1,
        "the scheduled key press must reach the game's input system"
    );
}

#[test]
fn rejected_scenario_returns_error_not_report() {
    let _slot = common::run_slot();
    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":-1.0,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    let err = run_scenario(&mut app, &scenario).unwrap_err();
    assert!(matches!(
        err,
        bevy_playtest::scenario::ScenarioError::Rejected(_)
    ));
}

#[test]
fn reusing_app_after_run_is_rejected() {
    let _slot = common::run_slot();
    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);

    // A validation rejection happens before the app is consumed.
    let invalid: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":-1.0,"tps":60}"#)
            .unwrap();
    assert!(run_scenario(&mut app, &invalid).is_err());

    let report = run_scenario(&mut app, &scenario).expect("first run succeeds");
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);

    let err = run_scenario(&mut app, &scenario).expect_err("app must be single-use");
    assert!(
        matches!(err, bevy_playtest::scenario::ScenarioError::Rejected(_)),
        "got {err:?}"
    );
    assert!(
        err.to_string().contains("fresh App"),
        "error must explain the fresh-app requirement: {err}"
    );
}

#[test]
fn panicking_game_system_yields_crash_status_with_violation() {
    let _slot = common::run_slot();
    fn exploding_system() {
        panic!("grenade!");
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, exploding_system);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(report.status.is_crash(), "status: {:?}", report.status);
    let panic_violations: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "panic")
        .collect();
    assert!(!panic_violations.is_empty(), "{:?}", report.violations);
    assert!(panic_violations[0].detail.contains("grenade!"));
}

#[test]
fn clean_app_exit_stops_driver_and_is_reported() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;

    #[derive(Resource, Default)]
    struct UpdateCount(u32);

    fn quit_after_three(
        mut count: ResMut<UpdateCount>,
        mut exit: MessageWriter<bevy_app::AppExit>,
    ) {
        count.0 += 1;
        if count.0 == 3 {
            exit.write(bevy_app::AppExit::Success);
        }
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":1.0,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.init_resource::<UpdateCount>();
    app.add_systems(bevy_app::Update, quit_after_three);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "app_exit" && v.detail.contains("AppExit::Success")),
        "{:?}",
        report.violations
    );
    // Three updates ran (frames 0, 1, 2); the driver stopped instead
    // of driving the remaining 57 frames of the 1 s scenario.
    assert_eq!(report.frame_count, 3);
    assert_eq!(
        app.world().get_resource::<UpdateCount>().unwrap().0,
        3,
        "no app update may run after AppExit is observed"
    );
}

#[test]
fn error_app_exit_gates_instead_of_passing() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;

    #[derive(Resource, Default)]
    struct ErrorExitCount(u32);

    fn fail_after_three(
        mut count: ResMut<ErrorExitCount>,
        mut exit: MessageWriter<bevy_app::AppExit>,
    ) {
        count.0 += 1;
        if count.0 == 3 {
            exit.write(bevy_app::AppExit::Error(
                std::num::NonZero::<u8>::new(9).unwrap(),
            ));
        }
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":1.0,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.init_resource::<ErrorExitCount>();
    app.add_systems(bevy_app::Update, fail_after_three);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.status.is_game_failure(),
        "error exit must not pass: {:?}",
        report.status
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "app_exit_error")
        .expect("error exit must produce a gating finding");
    assert!(
        finding.detail.contains("AppExit::Error(9)"),
        "{}",
        finding.detail
    );
    assert_eq!(report.frame_count, 3);
}

#[test]
fn game_log_error_yields_log_error_violation() {
    let _slot = common::run_slot();
    fn noisy_system() {
        tracing::error!("score went negative: {}", -5);
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, noisy_system);
    let report = run_scenario(&mut app, &scenario).unwrap();
    let log_violations: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "log_error")
        .collect();
    assert!(!log_violations.is_empty(), "{:?}", report.violations);
    assert!(log_violations[0].detail.contains("score went negative"));
    assert!(
        report.status.is_game_failure(),
        "log_error must gate by default"
    );
}

#[test]
fn log_warn_is_informational_by_default() {
    let _slot = common::run_slot();
    fn nagging_system() {
        tracing::warn!("fps is low: {}", 12);
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.add_systems(bevy_app::Update, nagging_system);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(report.violations.iter().any(|v| v.rule == "log_warn"));
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "log_warn must NOT gate unless strict_warnings"
    );
}

#[test]
fn nan_transform_yields_finite_transforms_violation() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;

    // Spawn an entity with a NaN transform via a system.
    fn spawn_nan_entity(mut commands: Commands) {
        commands.spawn(Transform::from_xyz(f32::NAN, 0.0, 0.0));
    }

    let scenario: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60}"#)
            .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, spawn_nan_entity);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "finite_transforms"),
        "{:?}",
        report.violations
    );
    assert!(report.status.is_game_failure());
}

#[test]
fn out_of_bounds_entity_yields_nodes_in_bounds_violation() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;

    fn spawn_far_entity(mut commands: Commands) {
        commands.spawn(Transform::from_xyz(5000.0, 0.0, 0.0));
    }

    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60,"invariants":[{"name":"stay_in_arena","rule":"nodes_in_bounds","min_x":-1000,"max_x":1000}]}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, spawn_far_entity);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "{:?}",
        report.violations
    );
}

#[test]
fn custom_invariant_is_rejected_at_parse_time() {
    let _slot = common::run_slot();
    // "custom" is not a known InvariantRule variant anymore; it fails
    // serde deserialization with an unknown-variant error.
    let err = serde_json::from_str::<Scenario>(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.1,"tps":60,"invariants":[{"name":"score_cap","rule":"custom","path":"TestApi.score","value":100,"check":"le"}]}"#,
    ).unwrap_err();
    assert!(
        err.to_string().contains("custom"),
        "serde error must name the unknown variant 'custom': {err}"
    );
}

#[test]
fn scenario_bounds_are_enforced_per_axis() {
    let _slot = common::run_slot();
    fn spawn_far_entity(mut commands: bevy_ecs::prelude::Commands) {
        commands.spawn(Transform::from_xyz(50.0, 9000.0, 0.0));
    }

    // Y breach only: x within [-100, 100], y limited to [-100, 100].
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.05,"tps":60,"invariants":[{"name":"arena","rule":"nodes_in_bounds","min_x":-100,"max_x":100,"min_y":-100,"max_y":100}]}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, spawn_far_entity);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "{:?}",
        report.violations
    );
    assert!(report.status.is_game_failure());
}

/// An entity escaping along the Z axis must be caught like X/Y escapes.
/// The standalone bounds oracle checks all three axes (oracles.rs:34-36);
/// this test is a regression guard that the oracle remains wired.
#[test]
fn z_axis_escape_is_caught_by_nodes_in_bounds() {
    let _slot = common::run_slot();
    fn spawn_high_entity(mut commands: bevy_ecs::prelude::Commands) {
        commands.spawn(Transform::from_xyz(0.0, 0.0, 1e9));
    }

    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7},"duration_s":0.05,"tps":60,"invariants":[{"name":"arena","rule":"nodes_in_bounds","min_x":-1000,"max_x":1000,"min_y":-1000,"max_y":1000}]}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    app.add_systems(bevy_app::Update, spawn_high_entity);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "an entity at z=1e9 must not pass a bounds invariant unflagged; got {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// Mouse input
// ---------------------------------------------------------------------------

/// Scripted clicks: `mouse_clicks` entries drive ButtonInput at the
/// scheduled frame.
#[test]
fn scripted_mouse_clicks_fire_on_schedule() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;
    #[derive(Resource, Default)]
    struct ObservedClicks(Vec<(bevy_input::mouse::MouseButton, bevy_input::ButtonState)>);

    fn observe_messages(
        mut events: bevy_ecs::prelude::MessageReader<bevy_input::mouse::MouseButtonInput>,
        mut clicks: ResMut<ObservedClicks>,
    ) {
        for e in events.read() {
            clicks.0.push((e.button, e.state));
        }
    }

    // Only the scripted clicks and key press fire.
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":7,"key_presses":[{"frame":0,"key":"w"}],"mouse_clicks":[{"frame":5,"button":"right","x":100.0,"y":200.0,"hold_frames":3}]},"duration_s":0.2,"tps":60}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.add_message::<bevy_input::mouse::MouseButtonInput>();
    app.insert_resource(ObservedClicks::default());
    app.add_systems(bevy_app::Update, observe_messages);
    run_scenario(&mut app, &scenario).unwrap();
    let clicks = app.world().get_resource::<ObservedClicks>().unwrap();
    // Press + release of the right button, hold 3 frames.
    let right_clicks: Vec<_> = clicks
        .0
        .iter()
        .filter(|(b, _)| *b == bevy_input::mouse::MouseButton::Right)
        .collect();
    assert!(
        right_clicks
            .iter()
            .any(|(_, s)| *s == bevy_input::ButtonState::Pressed),
        "scripted right-click press must fire"
    );
    assert!(
        right_clicks
            .iter()
            .any(|(_, s)| *s == bevy_input::ButtonState::Released),
        "scripted right-click release must fire after hold_frames"
    );
    // No other buttons fired (both surfaces emptied in the scenario).
    assert!(
        clicks
            .0
            .iter()
            .all(|(b, _)| *b == bevy_input::mouse::MouseButton::Right),
        "no other mouse button may fire"
    );
}

/// Multiple scripted clicks must all fire — same-frame entries AND
/// entries scheduled while another scripted hold is active. Every
/// declared click gets a matching press+release pair; nothing is
/// dropped or stuck held.
#[test]
fn multiple_scripted_clicks_queue_without_dropping() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;
    use bevy_input::mouse::MouseButton;
    use bevy_input::ButtonState;

    #[derive(Resource, Default)]
    struct ObservedClicks(Vec<(MouseButton, ButtonState)>);

    fn observe_messages(
        mut events: bevy_ecs::prelude::MessageReader<bevy_input::mouse::MouseButtonInput>,
        mut clicks: ResMut<ObservedClicks>,
    ) {
        for e in events.read() {
            clicks.0.push((e.button, e.state));
        }
    }

    // Three clicks: two on the SAME frame (different buttons), one
    // scheduled mid-hold (while the frame-5 right hold is still
    // active). Only the scripted clicks fire.
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":7,"key_presses":[{"frame":0,"key":"w"}],"mouse_clicks":[{"frame":5,"button":"right","hold_frames":10},{"frame":5,"button":"left","hold_frames":2},{"frame":8,"button":"middle","hold_frames":2}]},"duration_s":0.3,"tps":60}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.add_message::<bevy_input::mouse::MouseButtonInput>();
    app.insert_resource(ObservedClicks::default());
    app.add_systems(bevy_app::Update, observe_messages);
    run_scenario(&mut app, &scenario).unwrap();
    let clicks = app.world().get_resource::<ObservedClicks>().unwrap();

    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let presses = clicks
            .0
            .iter()
            .filter(|(b, s)| *b == button && *s == ButtonState::Pressed)
            .count();
        let releases = clicks
            .0
            .iter()
            .filter(|(b, s)| *b == button && *s == ButtonState::Released)
            .count();
        assert_eq!(
            presses, 1,
            "{button:?} must press exactly once (got {presses})"
        );
        assert_eq!(
            releases, 1,
            "{button:?} must release exactly once (got {releases}) — dropped \
             or stuck holds are both failures"
        );
    }
}

/// Overlapping holds on the same physical button must refcount: two
/// scripted clicks can hold `Left` at the same time, and neither's
/// release may clear the other's hold prematurely. Observable
/// consequence: from the first press until the long release, the button
/// stays CONTINUOUSLY pressed in `ButtonInput`.
#[test]
fn overlapping_mouse_holds_refcount_per_button() {
    let _slot = common::run_slot();
    use bevy_ecs::prelude::*;

    #[derive(Resource, Default)]
    struct ObservedFrames(Vec<bool>);

    fn observe_pressed(
        buttons: Res<bevy_input::prelude::ButtonInput<bevy_input::mouse::MouseButton>>,
        mut obs: ResMut<ObservedFrames>,
    ) {
        obs.0
            .push(buttons.pressed(bevy_input::mouse::MouseButton::Left));
    }

    // Two overlapping scripted holds on Left: the second (frame 5,
    // hold 2) releases while the first (frame 2, hold 20) is still
    // active and must NOT clear it.
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":7,"key_presses":[{"frame":0,"key":"w"}],"mouse_clicks":[{"frame":2,"button":"left","x":50.0,"y":50.0,"hold_frames":20},{"frame":5,"button":"left","x":50.0,"y":50.0,"hold_frames":2}]},"duration_s":0.5,"tps":60}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.insert_resource(ObservedFrames::default());
    app.add_systems(bevy_app::Update, observe_pressed);
    run_scenario(&mut app, &scenario).unwrap();

    let frames = app.world().get_resource::<ObservedFrames>().unwrap();
    // Scripted press fires at frame 2 and releases at frame 22.
    assert!(
        frames.0.len() > 22,
        "run must cover the scripted hold window (got {} frames)",
        frames.0.len()
    );
    // The press must actually reach ButtonInput (polling observer runs
    // in Update, so the press written during frame 2 is first visible
    // at frame 3 — search rather than index).
    let first_pressed = frames
        .0
        .iter()
        .position(|&p| p)
        .expect("some frame must observe Left pressed");
    assert!(
        first_pressed <= 4,
        "scripted press at frame 2 must be observed promptly (first pressed at \
         frame {first_pressed}): {:?}",
        frames.0
    );
    // Core property: from the FIRST observed press until the scripted
    // release (frame 22), the button never goes un-pressed. An early
    // release clearing the other hold would show up as a `false`.
    let mut went_unpressed = false;
    for (f, &pressed) in frames.0.iter().enumerate().take(22) {
        if f >= first_pressed && !pressed {
            went_unpressed = true;
        }
    }
    assert!(
        !went_unpressed,
        "overlapping holds must refcount: Left went un-pressed while the \
         scripted hold was active (sequence: {:?})",
        frames.0
    );
}

// ---------------------------------------------------------------------------
// Passive mode: the observe-only escape hatch
// ---------------------------------------------------------------------------

/// `"passive": true` must mean what it says at RUNTIME, not just at
/// load: no keys, no clicks, no motion — an empty action log on an
/// observable world.
#[test]
fn passive_bot_emits_no_inputs_and_its_run_still_observes() {
    let _slot = common::run_slot();
    // Active explorer on an observable world (would act without the
    // passive guard) — the strongest runtime proof.
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":7,"passive":true},"duration_s":1.0,"tps":60}"#,
    )
    .unwrap();
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.action_log.is_empty(),
        "a passive bot must emit no key actions: {:?}",
        report.action_log
    );
    // The run itself is real and observable: 60 frames ran, the
    // moving entity keeps the vacuity guard quiet, and the run
    // passes — observation, not emptiness.
    assert_eq!(report.frame_count, 60);
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
}
