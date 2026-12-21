//! Explorer end-to-end: on a small menu game (Menu → Settings / Game,
//! each with a way back), `BotType::Explorer` must reach every screen
//! and activate every button, and say so in its `coverage` summary.

#![cfg(feature = "takeover")]

use crate::common;

use bevy::prelude::*;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum Screen {
    #[default]
    Menu,
    Settings,
    Game,
}

fn button(parent: &mut ChildSpawnerCommands, label: &str, target: Screen) {
    parent
        .spawn((
            Node {
                width: Val::Px(240.0),
                height: Val::Px(60.0),
                margin: UiRect::all(Val::Px(10.0)),
                ..default()
            },
            children![Text::new(label)],
        ))
        .observe(
            move |_: On<PointerClick>, mut next: ResMut<NextState<Screen>>| {
                next.set(target.clone());
            },
        );
}

fn spawn_screen(commands: &mut Commands, screen: Screen, buttons: &[(&str, Screen)]) {
    let buttons: Vec<(String, Screen)> = buttons
        .iter()
        .map(|(l, s)| (l.to_string(), s.clone()))
        .collect();
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            DespawnOnExit(screen),
        ))
        .with_children(|parent| {
            for (label, target) in buttons {
                button(parent, &label, target);
            }
        });
}

fn menu_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_state::<Screen>()
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
    })
    .add_systems(OnEnter(Screen::Menu), |mut commands: Commands| {
        spawn_screen(
            &mut commands,
            Screen::Menu,
            &[("Play", Screen::Game), ("Settings", Screen::Settings)],
        );
    })
    .add_systems(OnEnter(Screen::Settings), |mut commands: Commands| {
        spawn_screen(&mut commands, Screen::Settings, &[("Back", Screen::Menu)]);
    })
    .add_systems(OnEnter(Screen::Game), |mut commands: Commands| {
        spawn_screen(
            &mut commands,
            Screen::Game,
            &[("Quit to menu", Screen::Menu)],
        );
    });
    app
}

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":[],"mouse_buttons":["Left"]}},
            "duration_s":10.0,"tps":60}"#,
    )
    .expect("scenario parses")
}

#[test]
fn explorer_reaches_every_screen_and_reports_it() {
    let _slot = common::run_slot();
    let mut app = menu_game();
    let report = run_scenario(&mut app, &scenario()).expect("run completes");
    crate::golden::check(
        "explorer__explorer_reaches_every_screen_and_reports_it",
        &report,
    );
    let coverage = report.coverage.expect("explorer runs carry coverage");
    assert!(coverage.places_reached >= 3, "{coverage:?}");
    let archive = report.archive.expect("explorer runs carry an archive");
    assert!(archive.places_seen >= 3, "{archive:?}");
}

#[test]
fn non_explorer_runs_carry_no_explorer_summaries() {
    let _slot = common::run_slot();
    let mut app = menu_game();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":3,"passive":true},"duration_s":1.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.coverage.is_none());
    assert!(report.archive.is_none());
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum Phase {
    #[default]
    Idle,
    Level,
}

/// A key the declared surface does not mention (the surface narrows
/// only the mouse buttons) is still found: the explorer's blind tier
/// tries the built-in prior keys, Digit3 included.
#[test]
fn explorer_finds_an_undeclared_key_through_the_prior() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_state::<Phase>()
    .add_systems(OnEnter(Phase::Level), || {})
    .add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<Phase>>| {
            if keys.just_pressed(KeyCode::Digit3) {
                next.set(Phase::Level);
            }
        },
    );
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"mouse_buttons":["Left"]}},
            "duration_s":8.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let trace = report.state_trace.expect("state trace");
    assert!(
        trace
            .schedules_run
            .iter()
            .any(|s| s.label == "OnEnter(Level)"),
        "{trace:?}"
    );
}

/// A drag is pressed on one widget, moved while held, and released on
/// another: the target's `DragDrop` fires. A click never fires it.
#[test]
fn explorer_drags_one_widget_onto_another() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_state::<Phase>()
    .add_systems(OnEnter(Phase::Level), || {})
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
        commands
            .spawn(Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceAround,
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|parent| {
                parent
                    .spawn((
                        Node {
                            width: Val::Px(120.0),
                            height: Val::Px(120.0),
                            ..default()
                        },
                        children![Text::new("Card")],
                    ))
                    .observe(|_: On<PointerDragStart>| {});
                parent
                    .spawn((
                        Node {
                            width: Val::Px(120.0),
                            height: Val::Px(120.0),
                            ..default()
                        },
                        children![Text::new("Slot")],
                    ))
                    .observe(
                        |_: On<PointerDragDrop>, mut next: ResMut<NextState<Phase>>| {
                            next.set(Phase::Level);
                        },
                    );
            });
    });
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":[],"mouse_buttons":["Left"]}},
            "duration_s":10.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let trace = report.state_trace.expect("state trace");
    assert!(
        trace
            .schedules_run
            .iter()
            .any(|s| s.label == "OnEnter(Level)"),
        "a drag from Card onto Slot fires DragDrop: {trace:?}"
    );
}

#[derive(Component)]
struct Cell;

#[derive(Component)]
struct Revealed;

#[derive(Resource, Default)]
struct RevealedCount(u32);

/// Cells with no click declaration, handled by ONE global observer (the
/// mines pattern): random clicks that land on a cell make the game
/// react, the explorer learns the cell archetype, then targets every
/// cell like a widget.
#[test]
fn explorer_learns_undeclared_click_targets() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_resource::<RevealedCount>()
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
        commands
            .spawn(Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(5, 60.0),
                grid_template_rows: RepeatedGridTrack::px(5, 60.0),
                margin: UiRect::all(Val::Auto),
                ..default()
            })
            .with_children(|grid| {
                // A label inside each cell: clicks land on the label,
                // and the credit must go to the cell around it.
                for _ in 0..25 {
                    grid.spawn((Cell, Node::default(), children![Text::new("?")]));
                }
            });
    })
    .add_observer(
        |click: On<PointerClick>,
         cells: Query<(), (With<Cell>, Without<Revealed>)>,
         mut commands: Commands,
         mut count: ResMut<RevealedCount>| {
            // The click bubbles from the label up through the cell.
            let target = click.event_target();
            if cells.get(target).is_ok() {
                commands.entity(target).insert(Revealed);
                count.0 += 1;
            }
        },
    );
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":[],"mouse_buttons":["Left"]}},
            "duration_s":10.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let coverage = report.coverage.expect("explorer runs carry coverage");
    let revealed = app.world().resource::<RevealedCount>().0;
    assert!(
        coverage
            .by_evidence
            .iter()
            .any(|e| e.evidence == "learned" && e.seen >= 1),
        "learned cells are surfaced: {coverage:?}"
    );
    assert!(
        revealed >= 8,
        "learned cells are targeted: {revealed}/25 revealed; {coverage:?}"
    );
}

#[test]
fn learned_policy_reaches_every_screen_and_reports_stats() {
    let _slot = common::run_slot();
    let mut app = menu_game();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,"policy":"learned",
            "raw_surface":{"keys":[],"mouse_buttons":["Left"]}},
            "duration_s":10.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let coverage = report.coverage.expect("explorer runs carry coverage");
    assert!(coverage.places_reached >= 3, "{coverage:?}");
    let archive = report.archive.expect("explorer runs carry an archive");
    assert!(archive.places_seen >= 3, "{archive:?}");
    let learned = report.learned.expect("learned runs carry stats");
    assert_eq!(learned.policy, "learned");
    assert!(learned.actions_selected > 0, "{learned:?}");
    assert!(learned.candidates_tried > 0, "{learned:?}");
    assert!(learned.states_seen > 0, "{learned:?}");
    assert!(learned.updates > 0, "{learned:?}");
    assert!(learned.attributed_reactions > 0, "{learned:?}");
    assert_eq!(learned.decay_frames, 300);
    assert_eq!(learned.place_quantization_cell, 32.0);
}

#[test]
fn scheduler_policy_runs_carry_no_learned_block() {
    let _slot = common::run_slot();
    let mut app = menu_game();
    let report = run_scenario(&mut app, &scenario()).expect("run completes");
    assert!(
        report.learned.is_none(),
        "default scheduler report stays additive-byte-identical"
    );
}

/// A declared text-input widget is typed into: the explorer clicks it
/// first (focus), then emits the declared text probe through Action::Text,
/// and the coverage report lists the text input kind as exercised.
#[test]
fn explorer_types_into_a_text_input_and_reports_text_coverage() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
        commands.spawn((
            Node {
                width: Val::Px(240.0),
                height: Val::Px(60.0),
                position_type: PositionType::Absolute,
                left: Val::Px(520.0),
                top: Val::Px(330.0),
                ..default()
            },
            bevy_ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
        ));
    });
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":[],"mouse_buttons":["Left"]}},
            "duration_s":8.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let world = app.world_mut();
    let mut query = world.query::<&bevy::text::EditableText>();
    let values: Vec<String> = query
        .iter(world)
        .map(|editable| editable.value().to_string())
        .collect();
    assert!(
        values.iter().any(|value| value.contains("test")),
        "explorer must type the probe into the text input: {values:?}, actions: {:?}",
        report.action_log
    );
    let coverage = report.coverage.expect("explorer runs carry coverage");
    assert!(
        coverage.input_kinds_exercised.iter().any(|k| k == "text"),
        "coverage must report text as exercised: {coverage:?}"
    );
    assert!(
        !coverage
            .input_kinds_never_exercised
            .iter()
            .any(|k| k == "text"),
        "text must not be listed as never exercised: {coverage:?}"
    );
}

#[derive(Resource, Default)]
struct ModifierEvidence {
    shift_click: bool,
    ctrl_drag: bool,
}

/// Declared ShiftLeft and ControlLeft unlock modifier gestures on
/// discovered targets: a shift-click reaches the widget with Shift
/// held and a ctrl-drag reaches the drag observer with Ctrl held; the
/// coverage report lists both input kinds as exercised.
#[test]
fn explorer_delivers_shift_click_and_ctrl_drag_on_declared_surfaces() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_resource::<ModifierEvidence>()
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
        commands
            .spawn(Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceAround,
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|parent| {
                parent
                    .spawn((
                        Node {
                            width: Val::Px(120.0),
                            height: Val::Px(120.0),
                            ..default()
                        },
                        children![Text::new("ShiftTarget")],
                    ))
                    .observe(
                        |_: On<PointerClick>,
                         keys: Res<ButtonInput<KeyCode>>,
                         mut seen: ResMut<ModifierEvidence>| {
                            if keys.pressed(KeyCode::ShiftLeft) {
                                seen.shift_click = true;
                            }
                        },
                    );
                parent
                    .spawn((
                        Node {
                            width: Val::Px(120.0),
                            height: Val::Px(120.0),
                            ..default()
                        },
                        children![Text::new("Card")],
                    ))
                    .observe(|_: On<PointerDragStart>| {})
                    .observe(
                        |_: On<PointerDrag>,
                         keys: Res<ButtonInput<KeyCode>>,
                         mut seen: ResMut<ModifierEvidence>| {
                            if keys.pressed(KeyCode::ControlLeft) {
                                seen.ctrl_drag = true;
                            }
                        },
                    );
                parent
                    .spawn((
                        Node {
                            width: Val::Px(120.0),
                            height: Val::Px(120.0),
                            ..default()
                        },
                        children![Text::new("Slot")],
                    ))
                    .observe(|_: On<PointerDragDrop>| {});
            });
    });
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":["ShiftLeft","ControlLeft"],"mouse_buttons":["Left"]}},
            "duration_s":8.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let evidence = app.world().resource::<ModifierEvidence>();
    assert!(
        evidence.shift_click,
        "shift-click must reach the widget with Shift held; actions: {:?}",
        report.action_log
    );
    assert!(
        evidence.ctrl_drag,
        "ctrl-drag must reach the drag observer with Ctrl held; actions: {:?}",
        report.action_log
    );
    let coverage = report.coverage.expect("explorer runs carry coverage");
    for kind in ["shift_click", "ctrl_drag"] {
        assert!(
            coverage.input_kinds_exercised.iter().any(|k| k == kind),
            "coverage must report {kind} as exercised: {coverage:?}"
        );
        assert!(
            !coverage
                .input_kinds_never_exercised
                .iter()
                .any(|k| k == kind),
            "{kind} must not be listed as never exercised: {coverage:?}"
        );
    }
}

/// Without a declared modifier, no modifier candidates are generated:
/// the explorer neither invents ShiftLeft/ControlLeft input nor reports
/// those kinds as exercised.
#[test]
fn explorer_does_not_spray_modifier_gestures_without_declaration() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Camera2d);
        commands
            .spawn((
                Node {
                    width: Val::Px(240.0),
                    height: Val::Px(60.0),
                    position_type: PositionType::Absolute,
                    left: Val::Px(520.0),
                    top: Val::Px(330.0),
                    ..default()
                },
                children![Text::new("Plain")],
            ))
            .observe(|_: On<PointerClick>| {});
    });
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":3,
            "raw_surface":{"keys":["KeyA"],"mouse_buttons":["Left"]}},
            "duration_s":3.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let coverage = report.coverage.expect("explorer runs carry coverage");
    for kind in ["shift_click", "ctrl_drag"] {
        assert!(
            !coverage.input_kinds_exercised.iter().any(|k| k == kind),
            "{kind} must not be exercised without its modifier declaration: {coverage:?}"
        );
        assert!(
            coverage
                .input_kinds_never_exercised
                .iter()
                .any(|k| k == kind),
            "{kind} must be disclosed as never exercised: {coverage:?}"
        );
    }
}
