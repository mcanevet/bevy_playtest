//! Behavioral battery for the `tracks` rule: differential leaf
//! agreement (judgement layer, the agreement/relative-frame
//! family's rung 2 — the roundtable-0.25 O2 lane). A follower
//! entity's numeric leaf must agree with a leader entity's
//! numeric leaf within `tolerance`, closest-leader pooled,
//! judged per frame on the settled world and folded into
//! disagreement episodes soaked by `window_s`.
//!
//! The central scenarios mirror the family's real incidents:
//!   pile      — onze's sprite-pile (the self-pair form: a
//!               sprite's composed axis, GlobalTransform, must
//!               track its own local axis, Transform — a
//!               propagation-composition failure freezes the
//!               composed axis while the local advances);
//!   camera    — doom's camera-root true-negative (the camera
//!               root tracks the player within tolerance —
//!               green, held evidence).

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::{GlobalTransform, Transform, TransformPlugin};

/// The player marker (the leader side of the camera shape;
/// reflect for dynamic resolution; uniquely named across suites).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct TkPlayer;

/// The camera marker: the follower side of the camera shape.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct TkCamera;

/// The pile sprite marker: an entity judged against its own other
/// leaf (the pile discriminator's native shape).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct TkPile;

fn scenario_with_invariant(inv: &str) -> Scenario {
    // "passive": observe-only — the bot promises no inputs, so
    // the behavioral fixtures are pure game-system stories (the
    // scripted keyboard can't spawn rogue focus holders).
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},"duration_s":4.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

/// The camera-follow shape: the follower's translation tracks the
/// leader's translation, tolerance 0.25. Window form: a catch-up
/// lag inside 1 s of frame clock is legal; a sustained drift
/// fires.
const CAMERA_TRACKS_INV: &str = r#"
    "name": "camera_tracks_player",
    "rule": "tracks",
    "leader_selector": {"with_component": {"name": "TkPlayer"}},
    "follower_selector": {"with_component": {"name": "TkCamera"}},
    "leader_path": "translation.x",
    "follower_path": "translation.x",
    "tolerance": 0.25,
    "window_s": 1.0"#;

/// The pile shape (self-pair): a sprite's composed axis
/// (GlobalTransform, `0.translation.x` — the tuple-struct descent)
/// must track its own local axis (Transform `translation.x`,
/// reached through the marker's fallback doctrine), tolerance
/// 0.25, instant-fire (no window: leaving the band at all is a
/// state bug).
const PILE_SELF_PAIR_INV: &str = r#"
    "name": "composed_tracks_local",
    "rule": "tracks",
    "leader_selector": {"with_component": {"name": "TkPile"}},
    "follower_selector": {"with_component": {"name": "GlobalTransform"}},
    "leader_path": "translation.x",
    "follower_path": "0.translation.x",
    "tolerance": 0.25"#;

/// The pile shape, MARKER-SCOPED (the locked authoring doctrine):
/// BOTH selectors name the sprite marker — the follower set stays
/// sprite-scoped, no entity-wide `GlobalTransform` selector — and
/// the follower leaf addresses the composed axis through the
/// third resolution tier (selector component → `Transform` →
/// `GlobalTransform`). The entity-wide selector form above is
/// still legal, but on a real scene it sweeps every bystander
/// into the follower set (a parked camera at the origin, props,
/// backgrounds) and false-fires by construction; the marker-scoped
/// shape is the one a real tree can author.
const PILE_SELF_PAIR_MARKER_INV: &str = r#"
    "name": "marker_scoped_composed_tracks_local",
    "rule": "tracks",
    "leader_selector": {"with_component": {"name": "TkPile"}},
    "follower_selector": {"with_component": {"name": "TkPile"}},
    "leader_path": "translation.x",
    "follower_path": "0.translation.x",
    "tolerance": 0.25"#;

// ---------------------------------------------------------------------------
// Lint (schema-validation battery)
// ---------------------------------------------------------------------------

fn tracks_json(inv: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "bot": { "type": "explorer" },
        "duration_s": 10.0,
        "invariants": [inv],
    })
}

fn good_tracks() -> serde_json::Value {
    serde_json::json!({
        "name": "camera_tracks_player",
        "rule": "tracks",
        "leader_selector": {"with_component": {"name": "TkPlayer"}},
        "follower_selector": {"with_component": {"name": "TkCamera"}},
        "leader_path": "translation.x",
        "follower_path": "translation.x",
        "tolerance": 0.25,
    })
}

fn lint_errors(json: &serde_json::Value) -> Vec<String> {
    use bevy_playtest::scenario::lint_scenario;
    let s: Scenario = serde_json::from_value(json.clone()).unwrap();
    lint_scenario(&s)
        .into_iter()
        .map(|e| e.to_string())
        .collect()
}

#[test]
fn tracks_parses_and_validates_clean() {
    let json = tracks_json(good_tracks());
    let s: Scenario = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(s.invariants[0].rule.to_string(), "tracks");
    let errs = lint_errors(&json);
    assert!(
        errs.is_empty(),
        "well-formed tracks must lint clean: {errs:?}"
    );
}

#[test]
fn tracks_marker_scoped_composed_axis_leaf_lints_clean() {
    // The locked authoring doctrine: both selectors name the
    // sprite marker; the composed-axis leaf (`0.translation.x`)
    // resolves through the THIRD tier (selector component →
    // Transform → GlobalTransform). Today this rejects at load —
    // the probe knows only the two-tier chain — which forces the
    // entity-wide GlobalTransform selector on real scenes (the
    // bystander sweep three seats hit in the dogfood).
    let json = tracks_json(serde_json::json!({
        "name": "marker_scoped_composed_tracks_local",
        "rule": "tracks",
        "leader_selector": {"with_component": {"name": "TkPile"}},
        "follower_selector": {"with_component": {"name": "TkPile"}},
        "leader_path": "translation.x",
        "follower_path": "0.translation.x",
        "tolerance": 0.25,
    }));
    let errs = lint_errors(&json);
    assert!(
        errs.is_empty(),
        "the marker-scoped composed-axis shape must lint clean: {errs:?}"
    );
}

#[test]
fn tracks_requires_both_selectors() {
    for field in ["leader_selector", "follower_selector"] {
        let mut inv = good_tracks();
        inv[field] = serde_json::json!(null);
        let errs = lint_errors(&tracks_json(inv));
        assert!(
            errs.iter().any(|e| e.contains(field)),
            "'{field}' missing must reject: {errs:?}"
        );
    }
}

#[test]
fn tracks_requires_both_paths() {
    for field in ["leader_path", "follower_path"] {
        let mut inv = good_tracks();
        inv.as_object_mut().unwrap().remove(field);
        let errs = lint_errors(&tracks_json(inv));
        assert!(
            errs.iter().any(|e| e.contains(field)),
            "'{field}' missing must reject: {errs:?}"
        );
    }
}

#[test]
fn tracks_requires_a_finite_nonnegative_tolerance() {
    for bad in [serde_json::json!(null), serde_json::json!(-0.01)] {
        let mut inv = good_tracks();
        inv["tolerance"] = bad;
        let errs = lint_errors(&tracks_json(inv));
        assert!(
            errs.iter().any(|e| e.contains("tolerance")),
            "bad tolerance must reject: {errs:?}"
        );
    }
}

#[test]
fn tracks_rejects_the_all_leader_selector() {
    let mut inv = good_tracks();
    inv["leader_selector"] = serde_json::json!("all");
    let errs = lint_errors(&tracks_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("leader") && e.contains("'all'")),
        "an unbounded leader set is a cost hole and a vacuity trap: {errs:?}"
    );
}

#[test]
fn tracks_rejects_lone_driver_halves_and_requires_window_s() {
    let mut inv = good_tracks();
    inv.as_object_mut().unwrap().remove("window_s");
    inv["driver_resource"] = serde_json::json!("TkClock");
    inv["driver_path"] = serde_json::json!("ticks");
    let errs = lint_errors(&tracks_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("driver fields need 'window_s'")),
        "a driver without a window measures nothing: {errs:?}"
    );
    let mut inv = good_tracks();
    inv.as_object_mut().unwrap().remove("window_s");
    inv["driver_path"] = serde_json::json!("ticks");
    inv["driver_resource"] = serde_json::Value::Null;
    let errs = lint_errors(&tracks_json(inv));
    // With no window_s the driver-fields-need-window rejection
    // fires FIRST (the both-halves check lives in the windowed
    // arm — the instant form rejects any driver field anyway).
    assert!(
        errs.iter()
            .any(|e| e.contains("driver fields need 'window_s'")),
        "an instant-fire tracks with driver fields must reject: {errs:?}"
    );
    // The lone-half shape, windowed: driver_resource absent,
    // driver_path present — both halves of one declaration.
    let mut inv = good_tracks();
    inv["window_s"] = serde_json::json!(1.0);
    inv.as_object_mut().unwrap().remove("driver_resource");
    inv["driver_path"] = serde_json::json!("ticks");
    let errs = lint_errors(&tracks_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("both halves")),
        "a windowed driver declaring only driver_path must reject: {errs:?}"
    );
}

#[test]
fn tracks_soak_must_fit_the_run() {
    let mut inv = good_tracks();
    inv["window_s"] = serde_json::json!(600.0);
    inv["driver_resource"] = serde_json::json!("TkClock");
    inv["driver_path"] = serde_json::json!("ticks");
    inv["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(&tracks_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("exceeds the run")),
        "600 units at 10/s = 60s > 10s run: {errs:?}"
    );
}

#[test]
fn tracks_rejects_foreign_fields() {
    for (field, value) in [
        ("check", serde_json::json!("le")),
        ("resource", serde_json::json!("TkClock")),
        ("min_distance", serde_json::json!(0.5)),
        ("must_stay", serde_json::json!("inside")),
    ] {
        let mut inv = good_tracks();
        inv[field] = value;
        let errs = lint_errors(&tracks_json(inv));
        assert!(
            errs.iter().any(|e| e.contains(field)),
            "'{field}' must be rejected on tracks: {errs:?}"
        );
    }
}

#[test]
fn tracks_fields_are_foreign_on_other_rules() {
    // The reverse direction: the tracks vocabulary on, say,
    // component_check rejects — a silent pass would mean the
    // fields ride along unvalidated on rules that ignore them.
    let inv = serde_json::json!({
        "name": "hp_floor",
        "rule": "component_check",
        "target_selector": {"with_component": {"name": "TkHp"}},
        "path": "current",
        "check": "le",
        "value": 100,
        "leader_selector": {"with_component": {"name": "TkPlayer"}},
        "leader_path": "translation.x",
        "tolerance": 0.25,
    });
    let errs = lint_errors(&tracks_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("belong to tracks only")),
        "{errs:?}"
    );
}

// ---------------------------------------------------------------------------
// Behavior: the camera shape (two-entity agreement)
// ---------------------------------------------------------------------------

fn camera_app<S>(
    movement: impl bevy_ecs::system::IntoSystem<(), (), S> + Send + Sync + 'static,
) -> App {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPlayer>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    app.add_systems(Update, movement);
    app.world_mut()
        .spawn((TkPlayer, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((TkCamera, Transform::from_xyz(0.1, 0.0, 0.0)));
    app
}

/// The player advances and the camera copies it exactly — a
/// perfect tracker (both sides march +0.05, the 0.1 spawn
/// offset stays inside the band forever).
fn tracking_pair(mut q: Query<(&mut Transform, Option<&TkPlayer>)>) {
    for (mut t, _) in q.iter_mut() {
        t.translation.x += 0.05;
    }
}

/// The player advances and the camera stays parked — the drift
/// grows unbounded (0.05/frame, beyond tolerance from frame 5 on).
fn parked_camera(mut q: Query<(&mut Transform, Option<&TkPlayer>)>) {
    for (mut t, player) in q.iter_mut() {
        if player.is_some() {
            t.translation.x += 0.05;
        } else {
            t.translation.z = t.translation.z.sin() * 0.01 + 0.001;
        }
    }
}

#[test]
fn tracking_camera_passes_with_held_evidence() {
    let _slot = common::run_slot();
    let mut app = camera_app(tracking_pair);
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    crate::golden::check("tracks__tracking_camera_passes_with_held_evidence", &report);
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(report.violations.is_empty());
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "camera_tracks_player")
        .expect("held entry for a passing tracks run");
    assert_eq!(held.rule, "tracks");
    assert_eq!(held.target, "TkCamera");
    assert_eq!(held.frames_matched, report.frame_count);
}

#[test]
fn parked_camera_sustained_drift_fires() {
    let _slot = common::run_slot();
    let mut app = camera_app(parked_camera);
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "tracks")
        .expect("expected a tracks finding");
    // The episode never closes (the camera never catches up), so
    // the drain judges the full-run span: worst disagreement grows
    // to ~0.05*239 - 0.25 - 0.1 ≈ 11.65.
    let meta = v.meta.as_ref().unwrap().tracks_episode.as_ref().unwrap();
    assert_eq!(meta.leaders, 1);
    assert_eq!(meta.roster.len(), 1);
    // Structural: the follower's identity is whatever the harness
    // allocated (its archetype index, not a spawn order promise).
    assert!(meta.roster[0].worst_disagreement > 10.0);
    assert!(v.detail.contains("camera_tracks_player") || v.detail.contains("disagreed"));
    // The pooling echo: one leader in the pool.
    assert!(v.detail.contains("1 leader in the pool"));
}

// ---------------------------------------------------------------------------
// Behavior: soak boundary (the FR window doctrine, both sides)
// ---------------------------------------------------------------------------

/// Drift-then-return: the camera parks for `drift_frames`
/// planner frames (the disagreement grows past tolerance at
/// frame 5), then snaps back to the player's position — the
/// return closes the episode mid-run; the boundary pair pins the
/// exact-at-window fire and the one-frame-under discard.
#[allow(clippy::type_complexity)]
fn drifting_until_frame(
    return_at: u32,
) -> impl FnMut(Query<(&mut Transform, Option<&TkPlayer>)>, Local<u32>) {
    move |mut q, mut frame| {
        *frame += 1;
        let mut player_x = 0.0;
        for (t, player) in q.iter() {
            if player.is_some() {
                player_x = t.translation.x;
            }
        }
        for (mut t, player) in q.iter_mut() {
            if player.is_some() {
                t.translation.x += 0.05;
            } else if *frame >= return_at {
                t.translation.x = player_x;
            } else {
                // Parked: holds its spawn x=0.1 while the player
                // marches away. Micro-wiggle so it never reads as
                // frozen (not this rule's job, but tidy).
                t.translation.z = (*frame as f32 * 0.01).sin() * 0.01;
            }
        }
    }
}

#[test]
fn drift_episode_exactly_at_the_window_fires() {
    let _slot = common::run_slot();
    // Observed violating frames 5..=64 → span 60/60 = 1.0 =
    // window_s → must fire (strict discard <). Camera returns at
    // planner frame 66 so the episode CLOSES mid-run.
    let mut app = camera_app(drifting_until_frame(68));
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "tracks")
        .expect("span of exactly window_s must fire");
    let meta = v.meta.as_ref().unwrap().tracks_episode.as_ref().unwrap();
    assert_eq!(meta.roster[0].first_frame, 6);
}

#[test]
fn drift_episode_one_frame_under_the_window_discards() {
    let _slot = common::run_slot();
    // Observed violating frames 5..=63 → span 59/60 < 1.0 →
    // sub-soak fly-by, discarded — the run passes. Camera
    // returns at planner frame 65.
    let mut app = camera_app(drifting_until_frame(65));
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// Behavior: closest-leader pooling (multi-leader agreement)
// ---------------------------------------------------------------------------

/// The multi-leader marker: entities on the agreement-reference
/// side of the pooling fixtures.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct TkLead;

#[test]
fn multi_leader_agreement_pools_the_closest() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkLead>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    app.add_systems(
        Update,
        |mut q: Query<&mut Transform>, mut frame: Local<u32>| {
            // Micro-wiggle so the world never reads as frozen (the
            // liveness oracle's Changed<Transform> heartbeat) — z only
            // and genuinely varying per frame, so the phantom-write
            // oracle (bit-identical rewrites) doesn't fire either.
            *frame += 1;
            for (i, mut t) in q.iter_mut().enumerate() {
                t.translation.z = (*frame as f32 * 0.01 + i as f32).sin();
            }
        },
    );
    // The discriminating pooling shape: one leader AT the follower
    // (agreement), one leader at x = 100 (far outside any band).
    // Closest-leader pooling passes; an oracle that averaged,
    // summed or demanded EVERY leader would fail. Agreement with
    // ANY leader is agreement.
    app.world_mut()
        .spawn((TkLead, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((TkLead, Transform::from_xyz(100.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((TkCamera, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(
            r#"
        "name": "midpoint_cam",
        "rule": "tracks",
        "leader_selector": {"with_component": {"name": "TkLead"}},
        "follower_selector": {"with_component": {"name": "TkCamera"}},
        "leader_path": "translation.x",
        "follower_path": "translation.x",
        "tolerance": 0.25,
        "window_s": 1.0"#,
        ),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "midpoint_cam")
        .expect("held row");
    assert_eq!(held.frames_matched, report.frame_count);
}

// ---------------------------------------------------------------------------
// Behavior: the pile shape (self-pair — the sprite-pile
// discriminator's native form)
// ---------------------------------------------------------------------------

/// The pile shape, authored per the locked doctrine: the sprite
/// carries the marker (the LEADER side, reading its local axis
/// through the marker→Transform fallback) and carries
/// GlobalTransform (the FOLLOWER side, reading the composed axis
/// `0.translation.x` through the tuple-struct descent). The same
/// entity sits in BOTH sets — the self-pair. A parentless sprite
/// propagates its own Transform, so healthy composition keeps
/// composed == local exactly.
fn pile_app(defect: bool) -> App {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPile>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    // The sim advances the sprite's local position every frame.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<TkPile>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    if defect {
        // THE planted defect (the sprite-pile shape, via the
        // camera-root mechanism): a late-frame writer pins the
        // composed axis at identity AFTER propagation, every
        // frame — the composed axis freezes while the local
        // advances, the visual pile.
        app.add_systems(
            PostUpdate,
            (|mut q: Query<&mut GlobalTransform>| {
                for mut g in q.iter_mut() {
                    *g = GlobalTransform::from_xyz(0.0, 0.0, 0.0);
                }
            },)
                .after(bevy_transform::TransformSystems::Propagate),
        );
    }
    app.world_mut()
        .spawn((TkPile, Transform::from_xyz(0.0, 0.0, 0.0)));
    app
}

#[test]
fn healthy_pile_self_pair_passes_with_held_evidence() {
    let _slot = common::run_slot();
    let mut app = pile_app(false);
    let report = run_scenario(&mut app, &scenario_with_invariant(PILE_SELF_PAIR_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(report.violations.is_empty());
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "composed_tracks_local")
        .expect("held entry for the passing self-pair");
    assert_eq!(held.rule, "tracks");
    // The follower side selects GlobalTransform — the marker name
    // the held row's leaf target reports.
    assert_eq!(held.target, "GlobalTransform");
    assert_eq!(held.frames_matched, report.frame_count);
}

#[test]
fn frozen_composed_axis_piles_up_and_fires() {
    let _slot = common::run_slot();
    let mut app = pile_app(true);
    let report = run_scenario(&mut app, &scenario_with_invariant(PILE_SELF_PAIR_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "tracks")
        .expect("the frozen composed axis must fire the self-pair");
    let meta = v.meta.as_ref().unwrap().tracks_episode.as_ref().unwrap();
    // Exactly the one sprite disagrees (the self-pair): composed
    // frozen at 0 vs local advancing 0.05/frame — ~11.75 at frame 239.
    assert_eq!(meta.roster.len(), 1);
    assert!(meta.roster[0].worst_disagreement > 10.0);
    // The finding names both leaves and the leader-pool size.
    assert!(
        v.detail.contains("GlobalTransform/0.translation.x")
            && v.detail.contains("TkPile/translation.x")
            && v.detail.contains("1 leader in the pool"),
        "{}",
        v.detail
    );
}

// ---------------------------------------------------------------------------
// Behavior: gaps close episodes and re-seed (the FR gap doctrine)
// ---------------------------------------------------------------------------

/// The follower AGREES until the gap (both sides march +0.05, a
/// constant 0.1 spawn offset inside the band), loses its marker
/// (the selector resolves nothing for 30 frames), is re-inserted,
/// and PARKS from the return onward: the disagreement begins only
/// after the re-insertion and must soak the full window to fire.
/// The gap must have closed any prior fold — the discriminator is
/// the POST-return episode's `first_frame` post-dating the
/// re-insertion (a continuous fold would open at the first
/// out-of-band frame anyway, but a NOT-re-seeded fold could claim
/// pre-gap disagreement frames that never existed: pre-gap the
/// camera was inside the band by construction).
#[allow(clippy::type_complexity)]
fn vanishing_follower(
    cam: bevy_ecs::entity::Entity,
    vanish_at: u32,
    return_at: u32,
) -> impl FnMut(Commands, Query<(bevy_ecs::entity::Entity, &mut Transform)>, Local<u32>) {
    move |mut cmds, mut q, mut frame| {
        *frame += 1;
        if *frame == vanish_at {
            cmds.entity(cam).remove::<TkCamera>();
        } else if *frame == return_at {
            cmds.entity(cam).insert(TkCamera);
        }
        for (e, mut t) in q.iter_mut() {
            if e == cam {
                // The camera marches alongside the player (holding
                // the 0.1 spawn offset inside the band) until the
                // return, then parks — the disagreement begins.
                if *frame < return_at {
                    t.translation.x += 0.05;
                }
            } else {
                // The player marches every frame.
                t.translation.x += 0.05;
            }
        }
    }
}

#[test]
fn gap_closes_the_episode_and_reseeds() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPlayer>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    let cam = app
        .world_mut()
        .spawn((TkCamera, Transform::from_xyz(0.1, 0.0, 0.0)))
        .id();
    app.add_systems(Update, vanishing_follower(cam, 100, 130));
    app.world_mut()
        .spawn((TkPlayer, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "tracks")
        .expect("the post-gap disagreement must fire on its own span");
    // The re-seeded episode opens AFTER the return (planner frame
    // 130; observed first_frame 135): the gap closed the pre-return
    // history and the fold re-seeded — the episode claims no frame
    // from before the re-insertion.
    let meta = v.meta.as_ref().unwrap().tracks_episode.as_ref().unwrap();
    assert!(
        meta.roster[0].first_frame >= 131,
        "the re-seeded episode must not claim pre-return frames: {meta:?}"
    );
}

// ---------------------------------------------------------------------------
// Behavior: vacuity trio (the containment doctrine, transposed)
// ---------------------------------------------------------------------------

#[test]
fn never_resolved_follower_set_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPlayer>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    // The leader exists and moves (so the run itself is not
    // vacuous); the follower marker NEVER appears.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<TkPlayer>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app.world_mut()
        .spawn((TkPlayer, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let vacuous = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "camera_tracks_player")
        .expect("the never-resolved follower set must be vacuous");
    assert!(
        vacuous
            .detail
            .contains("never resolved a checkable follower"),
        "{}",
        vacuous.detail
    );
}

#[test]
fn never_resolved_leader_set_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPlayer>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    app.add_systems(Update, |mut q: Query<&mut Transform, With<TkCamera>>| {
        for mut t in q.iter_mut() {
            t.translation.z += 0.01;
        }
    });
    // Only the follower side exists: the leader marker never
    // appears.
    app.world_mut()
        .spawn((TkCamera, Transform::from_xyz(0.1, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(CAMERA_TRACKS_INV)).unwrap();
    let vacuous = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "camera_tracks_player")
        .expect("the never-appeared leader must be vacuous");
    assert!(vacuous.detail.contains("never observed a leader"));
}

#[test]
fn wrong_variant_leaf_starves_every_pair_into_vacuity() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPlayer>();
    app.register_type::<TkCamera>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    app.add_systems(Update, |mut q: Query<&mut Transform, With<TkCamera>>| {
        for mut t in q.iter_mut() {
            t.translation.z += 0.01;
        }
    });
    app.world_mut()
        .spawn((TkPlayer, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((TkCamera, Transform::from_xyz(0.1, 0.0, 0.0)));
    // Both sides alive but the leader leaf names a field Transform
    // does not carry (a marker's wrong-variant path): no frame
    // ever judges a pair — the third vacuity clause.
    let inv = r#"
        "name": "camera_tracks_player",
        "rule": "tracks",
        "leader_selector": {"with_component": {"name": "TkPlayer"}},
        "follower_selector": {"with_component": {"name": "TkCamera"}},
        "leader_path": "rotation_axes.w",
        "follower_path": "translation.x",
        "tolerance": 0.25,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    let vacuous = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "camera_tracks_player")
        .expect("an unresolvable leader leaf must starve every pair");
    assert!(vacuous.detail.contains("never judged"));
}

// ---------------------------------------------------------------------------
// Behavior: the marker-scoped pile self-pair (the locked authoring
// doctrine, third resolution tier)
//
// The locked grammar authors the pile discriminator with BOTH
// selectors naming the sprite marker — the follower set stays
// sprite-scoped. The composed-axis leaf (`0.translation.x`)
// resolves through the third tier (selector component →
// `Transform` → `GlobalTransform`); on a real scene the
// entity-wide `GlobalTransform` selector alternative sweeps every
// bystander (parked cameras at origin, props, backgrounds) into
// the follower set and false-fires by construction — the wall
// three seats hit in the O2 dogfood.
// ---------------------------------------------------------------------------

fn marker_scoped_pile_app(defect: bool, bystander_at_origin: bool) -> App {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<TkPile>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    // The sim advances the sprite's local position every frame.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<TkPile>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    if defect {
        app.add_systems(
            PostUpdate,
            (|mut q: Query<&mut GlobalTransform>| {
                for mut g in q.iter_mut() {
                    *g = GlobalTransform::from_xyz(0.0, 0.0, 0.0);
                }
            },)
                .after(bevy_transform::TransformSystems::Propagate),
        );
    }
    app.world_mut()
        .spawn((TkPile, Transform::from_xyz(0.0, 0.0, 0.0)));
    if bystander_at_origin {
        // A sibling sprite WITHOUT the marker: composed axis sits
        // at the origin while its local axis is fine — the parked
        // camera / prop / background in miniature. The
        // marker-scoped follower set must exclude it.
        app.world_mut().spawn(Transform::from_xyz(40.0, 0.0, 0.0));
    }
    app
}

#[test]
fn marker_scoped_pile_self_pair_passes_with_held_evidence() {
    let _slot = common::run_slot();
    let mut app = marker_scoped_pile_app(false, true);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(PILE_SELF_PAIR_MARKER_INV),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(report.violations.is_empty());
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "marker_scoped_composed_tracks_local")
        .expect("held entry for the marker-scoped passing self-pair");
    assert_eq!(held.rule, "tracks");
    assert_eq!(held.target, "TkPile");
    assert_eq!(held.frames_matched, report.frame_count);
}

#[test]
fn marker_scoped_frozen_composed_axis_piles_up_and_fires() {
    let _slot = common::run_slot();
    let mut app = marker_scoped_pile_app(true, true);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(PILE_SELF_PAIR_MARKER_INV),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "tracks")
        .expect("the marker-scoped frozen composed axis must fire the self-pair");
    let meta = v.meta.as_ref().unwrap().tracks_episode.as_ref().unwrap();
    // Exactly the ONE marked sprite disagrees — the bystander at
    // the origin (composed axis at 0, its disagreement would be
    // 40.0) must NOT be swept into the follower set.
    assert_eq!(meta.roster.len(), 1);
    assert!(meta.roster[0].worst_disagreement > 10.0);
    // The finding names both leaves through the marker-scoped
    // selectors and the leader-pool size.
    assert!(
        v.detail.contains("TkPile/0.translation.x")
            && v.detail.contains("TkPile/translation.x")
            && v.detail.contains("1 leader in the pool"),
        "{}",
        v.detail
    );
}
