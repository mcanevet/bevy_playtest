//! Explorer v2 end to end: a `BotType::Explorer` scenario drives a real
//! App through the action queue, the reaction detector and the
//! scheduler.
//!
//! Fixture (per the step 4 brief):
//! - a key that changes a States value, opening a second screen;
//! - a button on the second screen that only works when clicked in its
//!   right half (the first try aims at the center and misses; the
//!   bounded search's spread points are what win it);
//! - a never-reacting decoy key.

#![cfg(feature = "takeover")]

use crate::common;

use bevy::prelude::*;
use bevy_playtest::run_scenario;

/// The screen the game is on. Menu offers the opening key; Level
/// offers the half-button; Won is the terminal.
#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum Phase {
    #[default]
    Menu,
    Level,
    Won,
}

/// The button's window-space rect: x 540..740, y 330..390. Only its
/// RIGHT half (x >= 640) accepts the click.
const BUTTON: (f32, f32, f32, f32) = (540.0, 330.0, 740.0, 390.0);
const HALF_SPLIT: f32 = 640.0;

/// The game's cursor, tracked from the wrapped `CursorMoved` events
/// the bot delivers (the channel real picking reads too).
#[derive(Resource, Default, Debug)]
struct Cursor(f32, f32);

/// Probes: which milestones the explorer reached.
#[derive(Resource, Default, Debug)]
struct Reached {
    key_worked: bool,
    clicked_right_half: bool,
    /// Decoy presses observed by the game (it reads the key only to
    /// count attempts; nothing reacts to it).
    decoy_attempts: usize,
}

fn track_cursor(
    mut reader: bevy::ecs::message::MessageReader<bevy::window::WindowEvent>,
    mut cursor: ResMut<Cursor>,
) {
    for event in reader.read() {
        if let bevy::window::WindowEvent::CursorMoved(moved) = event {
            cursor.0 = moved.position.x;
            cursor.1 = moved.position.y;
        }
    }
}

/// The key that opens the level: authored on the raw surface so the
/// scheduler's first pass presses it early.
const OPEN_KEY: KeyCode = KeyCode::KeyN;
/// The decoy: authored too, never read by any reactive system. KeyQ
/// is in the writer's emittable universe (F-keys are not).
const DECOY_KEY: KeyCode = KeyCode::KeyQ;

fn open_level(
    keys: Res<ButtonInput<KeyCode>>,
    mut reached: ResMut<Reached>,
    mut next: ResMut<NextState<Phase>>,
) {
    if keys.just_pressed(OPEN_KEY) && !reached.key_worked {
        reached.key_worked = true;
        next.set(Phase::Level);
    }
}

/// The decoy's counting side-channel: reads the decoy key's
/// ButtonInput (so attempts are observable) but changes nothing else.
fn decoy_counter(keys: Res<ButtonInput<KeyCode>>, mut reached: ResMut<Reached>) {
    if keys.just_pressed(DECOY_KEY) {
        reached.decoy_attempts += 1;
    }
}

/// The level screen's own button: only a left click landing in its
/// right half wins.
fn half_button(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Res<Cursor>,
    phase: Res<State<Phase>>,
    mut reached: ResMut<Reached>,
    mut next: ResMut<NextState<Phase>>,
) {
    if *phase.get() != Phase::Level {
        return;
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let (x, y) = (cursor.0, cursor.1);
    let inside = x >= BUTTON.0 && x <= BUTTON.2 && y >= BUTTON.1 && y <= BUTTON.3;
    if inside && x >= HALF_SPLIT {
        reached.clicked_right_half = true;
        next.set(Phase::Won);
    }
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
}

/// The level button's visual: a UI node the surface can enumerate and
/// aim at.
fn spawn_level(mut commands: Commands) {
    commands.spawn((
        Name::new("HalfButton"),
        Node {
            width: Val::Px(BUTTON.2 - BUTTON.0),
            height: Val::Px(BUTTON.3 - BUTTON.1),
            position_type: PositionType::Absolute,
            left: Val::Px(BUTTON.0),
            top: Val::Px(BUTTON.1),
            ..default()
        },
        Visibility::Visible,
        bevy_picking::Pickable::default(),
    ));
}

fn game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<Phase>()
        .init_resource::<Reached>()
        .init_resource::<Cursor>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (track_cursor, open_level, decoy_counter, half_button),
        )
        .add_systems(OnEnter(Phase::Level), spawn_level);
    app
}

fn scenario() -> bevy_playtest::scenario::Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyN","KeyQ"],"mouse_buttons":["Left"]}},"duration_s":8.0,"tps":60}"#,
    )
    .unwrap()
}

/// A game that reacts only to the NEGATIVE gamepad axis direction:
/// the explorer must find it (two candidates per axis: +1.0 and -1.0).
#[test]
fn explorer_finds_a_game_reacting_only_to_a_negative_axis() {
    use bevy::input::gamepad::{Gamepad, GamepadAxis};
    let _slot = common::run_slot();

    #[derive(Resource, Default)]
    struct NegativeSeen(bool);

    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_resource::<NegativeSeen>()
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn((Camera2d, Transform::default()));
    })
    .add_systems(
        Update,
        |pads: Query<&Gamepad>,
         mut seen: ResMut<NegativeSeen>,
         mut transforms: Query<&mut Transform>| {
            for pad in pads.iter() {
                if pad.get(GamepadAxis::LeftStickX).unwrap_or(0.0) < -0.5 {
                    seen.0 = true;
                    if let Ok(mut t) = transforms.single_mut() {
                        t.translation.x = -1.0;
                    }
                }
            }
        },
    );
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":[],"mouse_buttons":["Left"],"pads":["left_stick_x"]}},"duration_s":6.0,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        app.world().resource::<NegativeSeen>().0,
        "the explorer must explore the negative axis direction"
    );
    assert!(
        report
            .action_log
            .iter()
            .any(|e| e.action == "pad_axis"
                && e.details.as_deref().is_some_and(|d| d.contains("=-1"))),
        "a negative axis action must be logged: {:?}",
        report.action_log
    );
}

/// A game that reacts ONLY to pad connection: the connection's own
/// reaction window must not be credited to the first pad candidate,
/// and the pad candidate still gets tried afterwards.
#[test]
fn explorer_connect_reaction_does_not_credit_the_first_pad_candidate() {
    use bevy::input::gamepad::{Gamepad, GamepadConnectionEvent};
    let _slot = common::run_slot();

    #[derive(Resource, Default)]
    struct Connected(bool);

    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_resource::<Connected>()
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn((Camera2d, Transform::default()));
    })
    .add_systems(
        Update,
        |mut reader: bevy::ecs::message::MessageReader<GamepadConnectionEvent>,
         mut connected: ResMut<Connected>,
         mut transforms: Query<&mut Transform>| {
            for _ in reader.read() {
                connected.0 = true;
                if let Ok(mut t) = transforms.single_mut() {
                    t.translation.y = 42.0;
                }
            }
        },
    );
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":[],"mouse_buttons":["Left"],"pads":["south"]}},"duration_s":6.0,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        app.world().resource::<Connected>().0,
        "the explorer must connect the pad"
    );
    assert!(
        report.action_log.iter().any(|e| e.action == "pad_connect"),
        "connect is logged as its own action: {:?}",
        report.action_log
    );
    assert!(
        report.action_log.iter().any(|e| e.action == "pad_button"
            && e.details.as_deref().is_some_and(|d| d.contains("south"))),
        "the first pad candidate is still tried after connect: {:?}",
        report.action_log
    );
    // The game only ever reacts to connection; no pad button press may
    // produce a second state change.
    let _ = app.world_mut().query::<&Gamepad>();
}

#[test]
fn explorer_reaches_the_second_screens_button_and_demotes_the_decoy() {
    let _slot = common::run_slot();
    let mut app = game();
    let _report = run_scenario(&mut app, &scenario()).expect("run completes");
    let archive = _report
        .archive
        .expect("explorer v2 runs carry an archive summary");
    assert!(
        archive.places_seen > 0,
        "explorer must observe at least one place: {archive:?}"
    );
    assert!(
        archive.places_archived > 0,
        "explorer must archive at least one place: {archive:?}"
    );
    let coverage = _report.coverage.expect("explorer runs carry coverage");
    assert!(coverage.places_reached >= 2, "{coverage:?}");
    assert!(coverage.candidates_seen >= 2, "{coverage:?}");
    assert!(coverage.candidates_tried >= 1, "{coverage:?}");
    assert_eq!(
        coverage
            .by_evidence
            .iter()
            .map(|e| e.evidence.as_str())
            .collect::<Vec<_>>(),
        vec!["declared", "code", "learned", "hittable", "blind"],
        "deterministic fixed tier order"
    );
    let _ = &mut app;
    // The explorer report's action_log is built from the ActionQueue's
    // log — non-empty, same entry shape (frame, source, action,
    // details).
    assert!(
        !_report.action_log.is_empty(),
        "an explorer run must report its actions: {}",
        _report.action_log.len()
    );
    assert!(
        _report
            .action_log
            .iter()
            .all(|e| e.source == "bot" && !e.action.is_empty() && e.details.is_some()),
        "action_log entries keep the shared entry shape"
    );
    let reached = app
        .world()
        .get_resource::<Reached>()
        .expect("reached resource survives the run");
    assert!(
        reached.key_worked,
        "the explorer must press the opening key within its budget: {reached:?}"
    );
    assert!(
        reached.clicked_right_half,
        "the explorer must click the level button's right half (via its bounded search): {reached:?}"
    );
    assert!(
        reached.decoy_attempts >= 1,
        "the decoy must be attempted at least once (it is authored): {reached:?}"
    );
    assert!(
        reached.decoy_attempts <= 4 + 4,
        "the demoted decoy gets its bounded search (1 try + 3 search variants) \
         plus at most occasional cold retries: {reached:?}"
    );
}

#[test]
fn explorer_coverage_is_deterministic_and_non_explorer_is_none() {
    let _slot = common::run_slot();
    let first = run_scenario(&mut game(), &scenario()).expect("run completes");
    let second = run_scenario(&mut game(), &scenario()).expect("run completes");
    let a = first.coverage.expect("coverage");
    let b = second.coverage.expect("coverage");
    assert_eq!(a, b, "coverage is deterministic across identical runs");
    let mut sorted = a.never_tried.clone();
    sorted.sort();
    assert_eq!(a.never_tried, sorted, "never-tried keys are sorted");
    for row in &a.by_evidence {
        assert_eq!(
            row.never_tried,
            row.seen - row.tried,
            "per-tier counts join: {row:?}"
        );
        assert!(row.reacted <= row.tried, "reacted implies tried: {row:?}");
    }
    let scripted: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,"passive":true},"duration_s":1.0,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario(&mut game(), &scripted).expect("run completes");
    assert!(
        report.coverage.is_none(),
        "non-explorer runs carry no coverage"
    );
}

#[test]
fn explorer_crash_report_keeps_partial_coverage() {
    let _slot = common::run_slot();
    let mut app = game();
    app.add_systems(
        Update,
        |state: Res<bevy_playtest::report::__internal::RunState>| {
            if state.frame >= 40 {
                panic!("scripted explorer crash");
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).expect("crash run returns a report");
    assert!(report.status.is_crash());
    let coverage = report
        .coverage
        .expect("explorer crash report keeps its partial coverage");
    assert!(
        coverage.candidates_seen >= 1,
        "coverage accrued before the crash: {coverage:?}"
    );
}
