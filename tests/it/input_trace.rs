//! Input-delivery trace (B1, roundtable v0.25, cheap tier per the
//! slice owner's disposition): every injected press is checked the
//! frame after injection against the harness-seeded ENGINE channel
//! (`ButtonInput<KeyCode>` / `ButtonInput<MouseButton>`), disclosed
//! per-entry in `report.input_trace` and aggregated as one
//! informational `input_undelivered` finding per undelivered code.
//!
//! Anchor: overmind's misattributed incident (a console opened on
//! `ButtonInput` but its own game bug left the channel blind —
//! letters typed, nothing arrived; two hours of harness suspicion
//! that a delivery line would have prevented) and its still-standing
//! swallowed-click sibling. The failure mode is INVISIBILITY: a
//! status-pass report with input that never reached
//! `ButtonInput`-reading code.
//!
//! Scope honesty (the cheap tier): the trace resolves against the
//! ENGINE channel the harness seeds, never against game message
//! readers — a game reading only raw messages (a chat console)
//! legitimately shows `delivered` while ignoring nothing is wrong.
//! Per-reader attribution is the polish tier, deliberately not
//! built (the slice owner's rider: it would downgrade the item if
//! it required static-scan machinery).

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_playtest::report::{InputDeliveryStatus, InputTraceEntry};
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;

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

fn trace_of<'a>(
    report: &'a bevy_playtest::report::PlaytestReport,
    code: &str,
) -> Vec<&'a InputTraceEntry> {
    report
        .input_trace
        .iter()
        .filter(|t| t.code == code)
        .collect()
}

/// RED side: the WIPE class. A game system that clears
/// `ButtonInput<KeyCode>` in `Update` (before the press translates,
/// or wiping fresh state) erases the injection — pre-trace this run
/// looks PERFECTLY healthy: input_count counts the writes, no oracle
/// complains, the report implies the game heard the keys. Post-trace
/// every scripted press reads `undelivered` and the aggregate
/// finding names the blind channel.
#[test]
fn wiped_channel_marks_every_press_undelivered() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,
             "key_presses":[{"frame":2,"key":"w"},{"frame":4,"key":"a"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    // The wipe: a game system clearing the keyboard channel in
    // Update, before/after translation — the exact interference
    // class the input_delivery suite documents (a second InputPlugin
    // copy, a mis-ordered clear).
    app.add_systems(
        bevy_app::Update,
        |mut keys: bevy_ecs::prelude::ResMut<
            bevy_input::ButtonInput<bevy_input::keyboard::KeyCode>,
        >| {
            keys.clear();
        },
    );
    let report = run_scenario(&mut app, &scenario).unwrap();
    crate::golden::check(
        "input_trace__wiped_channel_marks_every_press_undelivered",
        &report,
    );

    for code in ["KeyW", "KeyA"] {
        let entries = trace_of(&report, code);
        assert!(
            entries
                .iter()
                .any(|t| t.status == InputDeliveryStatus::Undelivered),
            "'{code}' must trace undelivered under the wipe: {entries:?}"
        );
    }
    // The aggregate disclosure: one informational finding per code.
    for code in ["KeyW", "KeyA"] {
        let row = report
            .violations
            .iter()
            .find(|v| v.rule == "input_undelivered" && v.target == code);
        assert!(
            row.is_some(),
            "undelivered '{code}' must carry an input_undelivered finding: {:?}",
            report.violations,
        );
    }
    // Informational posture: never gates — the run still passes
    // (the trace names the channel fact; the game may legitimately
    // read raw messages instead).
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "input_undelivered is informational: {report:?}"
    );
}

/// Negative control: the same scripted presses on a healthy graph
/// (MinimalPlugins + the harness-seeded fallback translation) trace
/// `delivered`, carry NO input_undelivered findings, and the trace
/// names the codes in the KeyCode spelling.
#[test]
fn healthy_presses_trace_delivered() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,
             "key_presses":[{"frame":2,"key":"w"},{"frame":4,"key":"a"},
                             {"frame":6,"key":"space"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    let report = run_scenario(&mut app, &scenario).unwrap();

    for code in ["KeyW", "KeyA", "Space"] {
        let entries = trace_of(&report, code);
        assert!(
            entries
                .iter()
                .any(|t| t.status == InputDeliveryStatus::Delivered),
            "'{code}' must trace delivered on the healthy graph: {entries:?}"
        );
    }
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "input_undelivered"),
        "no finding on the healthy graph: {:?}",
        report.violations,
    );
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
}

/// Mouse clicks ride the same trace: a delivered in-place click
/// traces `delivered` with the lowercase canonical spelling.
#[test]
fn scripted_click_traces_delivered() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,
             "mouse_clicks":[{"frame":2,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    let report = run_scenario(&mut app, &scenario).unwrap();

    let entries = trace_of(&report, "left");
    assert!(
        entries
            .iter()
            .any(|t| t.status == InputDeliveryStatus::Delivered),
        "click must trace delivered: {entries:?}"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "input_undelivered"),
        "delivered click carries no finding: {:?}",
        report.violations,
    );
}

/// Same-frame boundary: injection and translation both complete before
/// the post-update trace check, so a press injected on the run's LAST
/// frame is delivered, not unresolved.
#[test]
fn last_frame_press_is_delivered_same_frame() {
    let _slot = common::run_slot();
    // duration 0.1s @ 60tps = 6 ticks; press lands on frame 5, the
    // check frame (6) never runs.
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,
             "key_presses":[{"frame":5,"key":"w"}]},
           "duration_s":0.1,"tps":60}"#,
    )
    .unwrap();

    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    let report = run_scenario(&mut app, &scenario).unwrap();

    let entries = trace_of(&report, "KeyW");
    assert!(
        entries
            .iter()
            .any(|t| t.status == InputDeliveryStatus::Delivered),
        "a final-frame press must resolve delivered on that frame: {entries:?}"
    );
    assert!(
        !entries
            .iter()
            .any(|t| t.status == InputDeliveryStatus::Undelivered),
        "delivered must never masquerade as undelivered: {entries:?}"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "input_undelivered"),
        "a delivered final-frame press carries no finding: {:?}",
        report.violations,
    );
}
