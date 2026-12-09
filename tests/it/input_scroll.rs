//! Scripted scroll-wheel delivery twins (`mouse_scrolls`): pin that
//! a SCENARIO-AUTHORED scroll action reaches the game through BOTH
//! delivery forms, exactly as clicks and motion do.
//!
//! Why scroll is its own twin file: the winit-parity synthesis treats
//! every input KIND as its own delivery pair — the raw form feeds the
//! canonical Bevy accumulation APIs, the wrapped form feeds the
//! consumers that read `bevy_window::WindowEvent` (bevy_picking's
//! mouse backend). A scroll bot that wrote only ONE form (or none —
//! today's state) leaves some reader class input-starved while the
//! other class looks healthy — the exact silent-hole shape the
//! wrapped-WindowEvent click fix and the raw-MouseMotion fix each
//! closed for their kind.
//!
//! Delivery pair being pinned:
//! - RAW: `bevy_input::mouse::MouseWheel` — the message
//!   `accumulate_mouse_scroll_system` sums into
//!   `AccumulatedMouseScroll`, the canonical frame-delta scroll API
//!   (zoom-reader games poll it every frame).
//! - WRAPPED: `bevy_window::WindowEvent::MouseWheel` — the only form
//!   bevy_picking's `mouse_pick_events` reads; without it, a
//!   scrollable-UI game (bevy_ui-style list scrolling, picking-driven
//!   zoom) never sees the bot's scroll.
//!
//! RED-then-GREEN doctrine: every twin in this file FAILED on the
//! pre-implementation tree (the scenario field does not parse, the
//! writer methods do not exist) and PASSES with the implementation.
//! Assertions are exact (no inequality floors) per the house BN-m
//! lesson: `moving_frames == 3` — the authored count — not
//! `moving_frames > 0`, so a doubled or eaten emission cannot pass.

#![cfg(feature = "takeover")]

use crate::common;

use bevy::prelude::*;
use bevy::input::mouse::MouseScrollUnit;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

/// Probe observing the CANONICAL Bevy scroll API, mirroring
/// `MotionProbe` in `input_delivery.rs`. Zoom-reader games poll
/// `AccumulatedMouseScroll.delta` each frame; the RAW twin asserts
/// this population is fed exactly the authored deltas.
#[derive(Resource, Default, Debug)]
struct ScrollProbe {
    /// Frames with a nonzero accumulated delta.
    scrolling_frames: u32,
    /// Sum of every accumulated delta observed (signed, so a
    /// balanced oscillation must net to exactly zero).
    total_delta: Vec2,
}

fn scroll_probe(
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    mut probe: ResMut<ScrollProbe>,
) {
    if scroll.delta != Vec2::ZERO {
        probe.scrolling_frames += 1;
        probe.total_delta += scroll.delta;
    }
}

/// A zoom-camera rig driven by the canonical scroll API: the minimal
/// fixture a scroll-consuming game is. Camera-scale changes are the
/// observable effect; the probe components above carry the exact-delta
/// assertions.
#[derive(Component)]
struct ZoomRig;

fn zoom_camera_system(
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    mut q: Query<&mut Transform, With<ZoomRig>>,
) {
    if scroll.delta.y.abs() > 0.0 {
        for mut t in q.iter_mut() {
            t.scale /= 1.0 + scroll.delta.y * 0.01;
        }
    }
}

/// T-sc-1 (RED twin): a scenario-authored `mouse_scrolls` list drives
/// the raw `MouseWheel` form — `AccumulatedMouseScroll` must see the
/// authored deltas, 3 scrolling frames (one per authored entry),
/// netting to EXACTLY zero (a balanced +3/−3 vertical pair around a
/// horizontal-only tick). Exact assertions throughout: 3 frames, not
/// "some"; Vec2 sums compared with `assert_eq!` on f32 arithmetic the
/// integers-on-the-authoring-side keep deterministic.
#[test]
fn scripted_scrolls_reach_accumulated_mouse_scroll_raw_form() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"scroll-raw","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"mouse_scrolls":[{"frame":10,"dx":0.0,"dy":3.0},{"frame":30,"dx":2.0,"dy":0.0},{"frame":50,"dx":0.0,"dy":-3.0}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.insert_resource(ScrollProbe::default());
    app.add_systems(Update, scroll_probe);
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });

    run_scenario(&mut app, &scenario).expect("run completes");

    let probe = app.world().resource::<ScrollProbe>();
    assert_eq!(
        probe.scrolling_frames, 3,
        "scripted mouse_scrolls regression: AccumulatedMouseScroll saw only {} \
         scrolling frames (probe: {probe:?}) — expected exactly 3 (one per \
         authored entry). The raw MouseWheel form must be delivered once per \
         entry.",
        probe.scrolling_frames
    );
    assert_eq!(
        probe.total_delta, Vec2::ZERO,
        "scroll oscillation did not net zero: accumulated total {probe:?} — \
         expected (+2, +3) then (0, −3) to cancel to exactly (0, 0).",
    );
}

/// T-sc-2 (RED twin): the SAME `mouse_scrolls` list must ALSO reach
/// the wrapped `bevy_window::WindowEvent::MouseWheel` form — the
/// form bevy_picking's mouse backend (and any winit-shaped consumer)
/// reads. Two proof layers, mirroring the picking click twin:
/// (a) a direct WindowEvent reader probe — both forms' deltas must
///     MATCH (the synthesized streams are fed from the one authored
///     delta stream), and
/// (b) end-to-end picking: the wrapped form must be translated into
///     picking's `PointerScroll`, TARGETED at the fullscreen UI node
///     (not the window entity — the bare-firing-count trap the
///     wrapped-click twin documented).
///
/// Hover plumbing the picking layer needs (why the scenario scripts a
/// cursor move first): picking's mouse pointer only gains a
/// `PointerLocation` from a `CursorMoved`, and `PointerScroll`
/// dispatches to the entities in the `HoverMap` — which the bevy_ui
/// backend builds from that location. So the scenario parks the
/// cursor at the window center with one `mouse_motion` entry BEFORE
/// the scrolls (frames 10/30/50) — the same authored sequencing a
/// real player produces (move onto the list, then scroll it).
#[test]
fn scripted_scrolls_reach_wrapped_window_event_and_picking() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"scroll-wrapped","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"mouse_motion":[{"frame":5,"dx":640.0,"dy":360.0}],"mouse_scrolls":[{"frame":10,"dx":0.0,"dy":3.0},{"frame":30,"dx":2.0,"dy":0.0},{"frame":50,"dx":0.0,"dy":-3.0}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    // Layer (a): direct wrapped-form reader.
    #[derive(Resource, Default, Debug)]
    struct WrappedScrollProbe {
        net: Vec2,
        count: u32,
        units: Vec<MouseScrollUnit>,
    }
    app.insert_resource(WrappedScrollProbe::default());
    app.add_systems(
        Update,
        |mut reader: bevy::ecs::message::MessageReader<bevy::window::WindowEvent>,
         mut probe: ResMut<WrappedScrollProbe>| {
            for event in reader.read() {
                if let bevy::window::WindowEvent::MouseWheel(wheel) = event {
                    probe.count += 1;
                    probe.net += Vec2::new(wheel.x, wheel.y);
                    probe.units.push(wheel.unit);
                }
            }
        },
    );
    // Layer (b): end-to-end picking probe (fullscreen node).
    #[derive(Resource, Default, Debug)]
    struct PickingScrollProbe {
        count: u32,
        targets: Vec<Entity>,
        net_y: f32,
    }
    app.insert_resource(PickingScrollProbe::default());
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ScrollProbeMarker,
        ));
        commands.spawn(Camera2d);
    });
    app.add_observer(
        |trigger: On<bevy::picking::events::PointerScroll>,
         mut probe: ResMut<PickingScrollProbe>| {
            probe.count += 1;
            probe.targets.push(trigger.entity);
            probe.net_y += trigger.y;
        },
    );
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });

    run_scenario(&mut app, &scenario).expect("run completes");

    // Layer (a): the wrapped form carried the authored deltas.
    let wrapped = app.world().resource::<WrappedScrollProbe>();
    assert_eq!(
        wrapped.count, 3,
        "scripted scrolls never delivered the wrapped WindowEvent::MouseWheel \
         — expected exactly 3 events (one per entry), got {} ({wrapped:?}). \
         Picking-driven scrollables (bevy_ui lists, picking-based zoom) would \
         see nothing.",
        wrapped.count
    );
    assert_eq!(
        wrapped.net, Vec2::ZERO,
        "wrapped MouseWheel deltas did not net zero: {wrapped:?}"
    );
    assert!(
        wrapped
            .units
            .iter()
            .all(|&u| u == MouseScrollUnit::Line),
        "authored Line-unit scrolls must arrive in the Line unit: {wrapped:?}"
    );
    // Layer (b): picking translated the wrapped form into PointerScroll,
    // targeted at the fullscreen node (hit-testing engaged, not the
    // window-entity empty-space path).
    let picking = app.world().resource::<PickingScrollProbe>();
    assert_eq!(
        picking.count, 3,
        "picking fired {} PointerScroll events — expected exactly 3 (one \
         per authored entry); the wrapped form is not reaching picking's \
         mouse backend.",
        picking.count
    );
    assert!(
        picking
            .targets
            .iter()
            .all(|&e| app.world().get::<ScrollProbeMarker>(e).is_some()),
        "PointerScroll fired but not at the fullscreen UI node (targets: \
         {:?}) — hit-testing never engaged; picks landed on the window \
         entity.",
        picking.targets
    );
    assert!(
        picking.net_y.abs() < f32::EPSILON * 4.0,
        "picking-visible scroll did not net zero: net_y {} from {picking:?}",
        picking.net_y
    );
}

/// Marker for the picking probe's fullscreen node.
#[derive(Component)]
struct ScrollProbeMarker;
