//! Input-boundary placement regressions: injection happens in PreUpdate
//! before `InputSystems`, with the fallback translator after injection.
//! These pin same-frame delivery to Update/FixedUpdate, including frame 0
//! and the final frame, and same-frame click + motion ordering.

use crate::common;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::{AccumulatedMouseMotion, MouseButton};
use bevy_input::prelude::ButtonInput;
use bevy_math::Vec2;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;

fn scenario(json: &str) -> Scenario {
    serde_json::from_str(json).expect("scenario parses")
}

fn observable_entity(app: &mut App) {
    app.add_systems(
        Update,
        |mut q: Query<&mut bevy_transform::prelude::Transform>| {
            for mut t in q.iter_mut() {
                t.translation.x += 0.05;
            }
        },
    );
    app.world_mut()
        .spawn(bevy_transform::prelude::Transform::default());
}

#[derive(Resource, Default, Debug)]
struct KeyProbe {
    frames: u64,
    just_pressed_frames: Vec<u64>,
    pressed_frames: Vec<u64>,
}

fn key_probe(keys: Res<ButtonInput<KeyCode>>, mut probe: ResMut<KeyProbe>) {
    let frame = probe.frames;
    probe.frames += 1;
    if keys.just_pressed(KeyCode::KeyW) {
        probe.just_pressed_frames.push(frame);
    }
    if keys.pressed(KeyCode::KeyW) {
        probe.pressed_frames.push(frame);
    }
}

#[test]
fn press_on_frame_zero_reaches_update_in_same_frame() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{"bot":{"type":"scripted","key_presses":[{"frame":0,"key":"KeyW","hold_frames":1}]},
            "duration_s":0.2,"tps":60,"liveness":{"timeout_s":0.2}}"#,
    );
    let mut app = App::new();
    observable_entity(&mut app);
    app.insert_resource(KeyProbe::default());
    app.add_systems(Update, key_probe);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.status.is_pass(), "{report:?}");
    let probe = app.world().resource::<KeyProbe>();
    assert_eq!(
        probe.just_pressed_frames,
        vec![0],
        "frame-0 press must reach Update on frame 0: {probe:?}"
    );
}

#[test]
fn press_on_final_frame_reaches_button_input() {
    let _slot = common::run_slot();
    // 0.1s at 60 tps = 6 ticks; frame 5 is the final frame.
    let scenario = scenario(
        r#"{"bot":{"type":"scripted","key_presses":[{"frame":5,"key":"KeyW","hold_frames":1}]},
            "duration_s":0.1,"tps":60,"liveness":{"timeout_s":0.1}}"#,
    );
    let mut app = App::new();
    observable_entity(&mut app);
    app.insert_resource(KeyProbe::default());
    app.add_systems(Update, key_probe);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.status.is_pass(), "{report:?}");
    let probe = app.world().resource::<KeyProbe>();
    assert_eq!(
        probe.just_pressed_frames,
        vec![5],
        "final-frame press must reach ButtonInput on the final frame: {probe:?}"
    );
    let entry = report
        .input_trace
        .iter()
        .find(|t| t.code == "KeyW")
        .expect("input trace entry");
    assert_eq!(entry.frame, 5);
    assert_eq!(entry.translated_frame, Some(5));
    assert_eq!(
        entry.status,
        bevy_playtest::report::InputDeliveryStatus::Delivered
    );
}

#[derive(Resource, Default, Debug)]
struct ClickMotionProbe {
    clicked: bool,
    motion: Vec2,
    cursor: Option<Vec2>,
}

fn click_motion_probe(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    windows: Query<&bevy_window::Window, With<bevy_window::PrimaryWindow>>,
    mut probe: ResMut<ClickMotionProbe>,
) {
    if buttons.just_pressed(MouseButton::Left) {
        probe.clicked = true;
    }
    probe.motion += motion.delta;
    probe.cursor = windows.single().ok().and_then(|w| w.cursor_position());
}

#[test]
fn click_plus_motion_in_one_frame_both_arrive_same_frame() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{"bot":{"type":"scripted",
            "mouse_clicks":[{"frame":2,"x":100.0,"y":100.0,"button":"left","hold_frames":1}],
            "mouse_motion":[{"frame":2,"dx":10.0,"dy":5.0,"repeat_frames":1}]},
            "duration_s":0.2,"tps":60,"liveness":{"timeout_s":0.2}}"#,
    );
    let mut app = App::new();
    app.add_plugins(bevy::MinimalPlugins);
    app.world_mut()
        .spawn((bevy_window::Window::default(), bevy_window::PrimaryWindow));
    observable_entity(&mut app);
    app.insert_resource(ClickMotionProbe::default());
    app.add_systems(Update, click_motion_probe);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.status.is_pass(), "{report:?}");
    let probe = app.world().resource::<ClickMotionProbe>();
    assert!(
        probe.clicked,
        "same-frame click must reach Update: {probe:?}"
    );
    assert_eq!(
        probe.motion,
        Vec2::new(10.0, 5.0),
        "same-frame motion must arrive intact: {probe:?}"
    );
    assert_eq!(probe.cursor, Some(Vec2::new(110.0, 105.0)));
}

#[derive(Resource, Default, Debug)]
struct FixedProbe {
    ticks: u64,
    pressed_ticks: u64,
}

fn fixed_probe(keys: Res<ButtonInput<KeyCode>>, mut probe: ResMut<FixedProbe>) {
    probe.ticks += 1;
    if keys.pressed(KeyCode::KeyW) {
        probe.pressed_ticks += 1;
    }
}

#[test]
fn fixed_update_reader_sees_input_at_30_60_120_tps() {
    for tps in [30u32, 60, 120] {
        let _slot = common::run_slot();
        let json = format!(
            r#"{{"bot":{{"type":"scripted","key_presses":[{{"frame":2,"key":"KeyW","hold_frames":30}}]}},
                "duration_s":0.5,"tps":{tps},"liveness":{{"timeout_s":0.5}}}}"#
        );
        let scenario = scenario(&json);
        let mut app = App::new();
        app.add_plugins(bevy::MinimalPlugins);
        observable_entity(&mut app);
        app.insert_resource(FixedProbe::default());
        app.add_systems(bevy_app::FixedUpdate, fixed_probe);
        let report = run_scenario(&mut app, &scenario).expect("run completes");
        assert!(report.status.is_pass(), "tps {tps}: {report:?}");
        let probe = app.world().resource::<FixedProbe>();
        assert!(
            probe.ticks > 0,
            "tps {tps}: FixedUpdate did not run: {probe:?}"
        );
        assert!(
            probe.pressed_ticks > 0,
            "tps {tps}: FixedUpdate reader never observed ButtonInput: {probe:?}"
        );
    }
}
