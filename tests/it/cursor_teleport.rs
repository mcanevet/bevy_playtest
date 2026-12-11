//! Cursor-teleport slice (B2, roundtable v0.25): the click authoring
//! form and its disclosures.
//!
//! Blocker anchored on doom's banked incident: a scripted click in
//! the legacy teleport form (x/y present) jumped the harness cursor,
//! and the synthesized compensating `MouseMotion` was summed by a
//! pitch-camera game as a player drag — corrupting the camera's own
//! compass bearing. Two shipped behaviors pin the fix:
//!
//! - **Click-in-place form**: a `mouse_clicks` entry with NO x/y
//!   fires at the current cursor position and writes NO cursor
//!   events — real-OS parity (a click without a preceding move
//!   moves nothing). Motion-reader games see no drag, ever.
//! - **Teleport disclosure**: the legacy form is preserved for
//!   compatibility, but every jump that synthesizes a frame delta
//!   is reported as an informational `cursor_teleport` finding —
//!   the hazard is loud, never silent.
//!
//! Litmus pairs throughout: each RED-side behavior is asserted
//! against its negative control (the in-place click produces no
//! motion; the disclosure fires ONLY when a delta is synthesized —
//! a first-appearance positioned click has no prior position and
//! discloses nothing, exactly as winit's first move has no delta).

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;

fn minimal_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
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

/// Observe every mouse-related message the game could read.
#[derive(bevy_ecs::prelude::Resource, Default)]
struct ObservedMouse {
    motions: Vec<bevy::math::Vec2>,
    clicks: Vec<(bevy::input::mouse::MouseButton, bevy::input::ButtonState)>,
}

fn observe_mouse(
    mut motion: bevy_ecs::prelude::MessageReader<bevy::input::mouse::MouseMotion>,
    mut click: bevy_ecs::prelude::MessageReader<bevy::input::mouse::MouseButtonInput>,
    mut observed: bevy_ecs::prelude::ResMut<ObservedMouse>,
) {
    for e in motion.read() {
        observed.motions.push(e.delta);
    }
    for e in click.read() {
        observed.clicks.push((e.button, e.state));
    }
}

fn observed_mouse_app() -> App {
    let mut app = minimal_app();
    spawn_observable_entity(&mut app);
    app.add_message::<bevy::input::mouse::MouseMotion>();
    app.add_message::<bevy::input::mouse::MouseButtonInput>();
    app.insert_resource(ObservedMouse::default());
    app.add_systems(bevy_app::Update, observe_mouse);
    app
}

/// Click-in-place RED side: no x/y → the press fires at the current
/// cursor position AND no MouseMotion is ever synthesized. Against
/// the pre-slice driver this fails on the motion assertion (every
/// click teleported the cursor to the (0,0) default and once ANY
/// position existed each subsequent click synthesized the full
/// jump as a drag).
#[test]
fn click_in_place_writes_no_motion() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":1,
             "mouse_clicks":[{"frame":2,"button":"left"},
                              {"frame":4,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = observed_mouse_app();
    run_scenario(&mut app, &scenario).unwrap();

    let observed = app.world().get_resource::<ObservedMouse>().unwrap();
    // RED side: the presses DID fire — the click path is live.
    assert!(
        observed
            .clicks
            .iter()
            .any(|(b, s)| *b == bevy::input::mouse::MouseButton::Left
                && *s == bevy::input::ButtonState::Pressed),
        "in-place clicks must still fire presses: {:?}",
        observed.clicks,
    );
    // NEGATIVE CONTROL: zero motion synthesized by either click.
    assert!(
        observed.motions.is_empty(),
        "in-place clicks must synthesize no MouseMotion: {:?}",
        observed.motions,
    );
}

/// Click-in-place after a scripted MOTION establishes a position:
/// the click fires at the moved-to position and STILL writes no
/// motion. This is the exact shape of doom's incident minus the
/// corruption — the camera can keep its bearing because the click
/// contributes nothing to `AccumulatedMouseMotion`.
#[test]
fn click_in_place_after_motion_writes_no_motion() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":1,
             "mouse_motion":[{"frame":1,"dx":100.0,"dy":50.0}],
             "mouse_clicks":[{"frame":5,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = observed_mouse_app();
    run_scenario(&mut app, &scenario).unwrap();

    let observed = app.world().get_resource::<ObservedMouse>().unwrap();
    // Exactly the motion entry's own delta — nothing from the click.
    assert_eq!(
        observed.motions,
        vec![bevy::math::Vec2::new(100.0, 50.0)],
        "only the scripted motion's delta may appear: {:?}",
        observed.motions,
    );
    assert!(
        observed
            .clicks
            .iter()
            .any(|(b, s)| *b == bevy::input::mouse::MouseButton::Left
                && *s == bevy::input::ButtonState::Pressed),
        "the in-place click after motion must fire: {:?}",
        observed.clicks,
    );
}

/// Teleport-form disclosure RED side: a legacy click WITH x/y that
/// jumps from an established position synthesizes the delta (behavior
/// preserved) AND reports an informational `cursor_teleport` finding.
#[test]
fn teleport_form_discloses_synthesized_delta() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":1,
             "mouse_motion":[{"frame":1,"dx":10.0,"dy":10.0}],
             "mouse_clicks":[{"frame":3,"x":200.0,"y":100.0,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = observed_mouse_app();
    let report = run_scenario(&mut app, &scenario).unwrap();
    crate::golden::check(
        "cursor_teleport__teleport_form_discloses_synthesized_delta",
        &report,
    );

    let observed = app.world().get_resource::<ObservedMouse>().unwrap();
    // Behavior preserved: the teleport's compensating delta WAS
    // synthesized (motion from (10,10) to (200,100)).
    assert!(
        observed
            .motions
            .contains(&bevy::math::Vec2::new(190.0, 90.0)),
        "legacy teleport behavior preserved — the jump must still \
         synthesize its delta: {:?}",
        observed.motions,
    );
    // RED side: the jump is DISCLOSED as an informational finding.
    let teleports: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "cursor_teleport")
        .collect();
    assert_eq!(
        teleports.len(),
        1,
        "exactly one disclosure for one teleport: {report:?}",
    );
    assert!(
        teleports[0].detail.contains("(+190.0,+90.0)"),
        "disclosure must carry the exact synthesized delta: {}",
        teleports[0].detail,
    );
    // Informational posture: the run still PASSES (the disclosure
    // explains, never gates) — a report reader sees the hazard
    // without the scenario author's CI going red.
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
}

/// First-appearance positioned click: no prior cursor position, no
/// delta, no disclosure — parity with winit's first real move
/// (CursorMoved.delta is None). The negative control for the
/// disclosure itself.
#[test]
fn first_positioned_click_has_no_delta_and_no_disclosure() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":1,
             "mouse_clicks":[{"frame":2,"x":300.0,"y":300.0,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();

    let mut app = observed_mouse_app();
    let report = run_scenario(&mut app, &scenario).unwrap();

    let observed = app.world().get_resource::<ObservedMouse>().unwrap();
    assert!(
        observed.motions.is_empty(),
        "first appearance is a teleport, not a movement — no raw \
         MouseMotion: {:?}",
        observed.motions,
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "cursor_teleport"),
        "no prior position means no synthesized delta means no \
         disclosure: {report:?}",
    );
}

/// Mixed position spec (x without y) is rejected at load — a
/// half-specified position is ambiguous, never defaulted.
#[test]
fn half_specified_position_rejects() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":1,
             "mouse_clicks":[{"frame":2,"x":10.0,"button":"left"}]},
           "duration_s":0.2,"tps":60}"#,
    )
    .unwrap();
    let err = bevy_playtest::scenario::validate_scenario(&scenario).unwrap_err();
    assert!(
        err.to_string().contains("BOTH x and y"),
        "half-specified position must reject loudly: {err}",
    );
}
