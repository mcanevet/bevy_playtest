//! Game-side consumption attribution: repeated consumption during an
//! acknowledged hold must not acknowledge an older ignored press, and
//! consumption resolves only the current active press interval.

use crate::common;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use bevy_input::prelude::ButtonInput;
use bevy_playtest::report::{InputConsumptionWitness, PlaytestReport, PlaytestStatus};
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

#[derive(Resource, Default)]
struct ConsumeDriver {
    frame: u64,
    while_pressed: Option<KeyCode>,
    consume_pressed_from: u64,
    at: Vec<(u64, String)>,
}

fn drive_consumption(
    mut driver: ResMut<ConsumeDriver>,
    keys: Res<ButtonInput<KeyCode>>,
    mut witness: ResMut<InputConsumptionWitness>,
) {
    let frame = driver.frame;
    if let Some(code) = driver.while_pressed {
        if frame >= driver.consume_pressed_from && keys.pressed(code) {
            witness.consume(format!("{code:?}"));
        }
    }
    for (at, code) in &driver.at {
        if *at == frame {
            witness.consume(code.clone());
        }
    }
    driver.frame = driver.frame.saturating_add(1);
}

fn move_observable(mut q: Query<&mut Transform>) {
    for mut t in q.iter_mut() {
        t.translation.x += 1.0;
    }
}

fn app(driver: ConsumeDriver) -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.init_resource::<InputConsumptionWitness>();
    app.insert_resource(driver);
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, (drive_consumption, move_observable));
    app
}

fn scenario(json: &str) -> Scenario {
    serde_json::from_str(json).expect("scenario parses")
}

fn entries<'a>(
    report: &'a PlaytestReport,
    code: &str,
) -> Vec<&'a bevy_playtest::report::InputTraceEntry> {
    report
        .input_trace
        .iter()
        .filter(|entry| entry.code == code)
        .collect()
}

#[test]
fn ignored_press_is_not_acknowledged_by_later_consumed_hold() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "ignored_then_consumed_hold",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 1},
            {"frame": 20, "key": "KeyW", "hold_frames": 10}
          ]},
          "tps": 60,
          "duration_s": 0.6,
          "liveness": {"timeout_s": 0.6},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        while_pressed: Some(KeyCode::KeyW),
        consume_pressed_from: 20,
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert_eq!(report.status, PlaytestStatus::Pass, "{report:?}");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 2, "{key_w:?}");
    let ignored = key_w.iter().find(|e| e.frame == 5).expect("frame 5 press");
    let consumed = key_w
        .iter()
        .find(|e| e.frame == 20)
        .expect("frame 20 press");
    assert_eq!(
        ignored.consumed_frame, None,
        "older ignored press must stay unconsumed"
    );
    assert_eq!(
        consumed.consumed_frame,
        Some(20),
        "the active hold is stamped on its first consumed frame"
    );
}

#[test]
fn repeated_consumption_during_acknowledged_hold_is_idempotent() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "repeated_consume_hold",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 12}
          ]},
          "tps": 60,
          "duration_s": 0.5,
          "liveness": {"timeout_s": 0.5},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        while_pressed: Some(KeyCode::KeyW),
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 1, "{key_w:?}");
    assert_eq!(
        key_w[0].consumed_frame,
        Some(5),
        "later calls during the same hold must not move the stamp"
    );
}

#[test]
fn release_and_repress_attributes_each_consumed_press_separately() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "release_repress",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 2},
            {"frame": 10, "key": "KeyW", "hold_frames": 2}
          ]},
          "tps": 60,
          "duration_s": 0.4,
          "liveness": {"timeout_s": 0.4},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        while_pressed: Some(KeyCode::KeyW),
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 2, "{key_w:?}");
    assert_eq!(key_w[0].consumed_frame, Some(5));
    assert_eq!(key_w[1].consumed_frame, Some(10));
}

#[test]
fn consumption_after_release_expiry_does_not_mark_the_press() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "consume_after_expiry",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 2}
          ]},
          "tps": 60,
          "duration_s": 0.6,
          "liveness": {"timeout_s": 0.6},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        at: vec![(20, "KeyW".into())],
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 1, "{key_w:?}");
    assert_eq!(
        key_w[0].consumed_frame, None,
        "consumption after the active press interval ended is unresolved"
    );
}

#[test]
fn earlier_consumption_stamp_is_not_replaced_after_expiry() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "stamp_stays_first",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 2}
          ]},
          "tps": 60,
          "duration_s": 0.6,
          "liveness": {"timeout_s": 0.6},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        at: vec![(5, "KeyW".into()), (20, "KeyW".into())],
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 1, "{key_w:?}");
    assert_eq!(key_w[0].consumed_frame, Some(5));
}

#[test]
fn unknown_consumption_is_ignored_without_attaching_to_other_presses() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "unknown_consumption",
          "bot": {"type": "scripted", "key_presses": [
            {"frame": 5, "key": "KeyW", "hold_frames": 5}
          ]},
          "tps": 60,
          "duration_s": 0.3,
          "liveness": {"timeout_s": 0.3},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        at: vec![(5, "KeyZ".into()), (5, "KeyA".into()), (6, "KeyW".into())],
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 1, "{key_w:?}");
    assert_eq!(
        key_w[0].consumed_frame,
        Some(6),
        "only the matching active press is attributed at frame 6"
    );
    assert_eq!(
        entries(&report, "KeyZ").len() + entries(&report, "KeyA").len(),
        0,
        "unknown codes create no synthetic trace entries"
    );
}

#[test]
fn simultaneous_multi_bot_same_code_does_not_retroactively_ack_the_other_bot() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "multi_bot_same_code",
          "bots": [
            {"type": "scripted", "key_presses": [
              {"frame": 10, "key": "KeyW", "hold_frames": 2}
            ]},
            {"type": "scripted", "key_presses": [
              {"frame": 10, "key": "KeyW", "hold_frames": 10}
            ]}
          ],
          "tps": 60,
          "duration_s": 0.7,
          "liveness": {"timeout_s": 0.7},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        at: vec![(10, "KeyW".into()), (30, "KeyW".into())],
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_w = entries(&report, "KeyW");
    assert_eq!(key_w.len(), 2, "{key_w:?}");
    assert_eq!(
        key_w[0].consumed_frame, None,
        "the older/earlier author-order press is not acked by the shared code"
    );
    assert_eq!(
        key_w[1].consumed_frame,
        Some(10),
        "the most recent active press owns consumption for the code"
    );
}

#[test]
fn simultaneous_multi_bot_distinct_codes_attribute_independently() {
    let _slot = common::run_slot();
    let scenario = scenario(
        r#"{
          "name": "multi_bot_distinct_codes",
          "bots": [
            {"type": "scripted", "key_presses": [
              {"frame": 10, "key": "KeyD", "hold_frames": 5}
            ]},
            {"type": "scripted", "key_presses": [
              {"frame": 10, "key": "ArrowRight", "hold_frames": 5}
            ]}
          ],
          "tps": 60,
          "duration_s": 0.5,
          "liveness": {"timeout_s": 0.5},
          "invariants": []
        }"#,
    );
    let mut app = app(ConsumeDriver {
        at: vec![(10, "KeyD".into()), (11, "ArrowRight".into())],
        ..Default::default()
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let d = entries(&report, "KeyD");
    let right = entries(&report, "ArrowRight");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(right.len(), 1, "{right:?}");
    assert_eq!(d[0].consumed_frame, Some(10));
    assert_eq!(right[0].consumed_frame, Some(11));
}
