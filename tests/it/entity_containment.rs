//! Behavioral battery for the `entity_containment` rule: the
//! entity-anchored box oracle (judgement layer, agreement/
//! relative-frame family, rung 1 — the roundtable-0.25 ballot's
//! cheapest member). A selected entity must stay INSIDE — or,
//! inverted, OUTSIDE — an axis-aligned box ANCHORED to another
//! entity's live translation with author-declared half_extents.
//! The anchor MOVES: containment is judged per frame against the
//! anchor's current position, which is the camera-follow/rider
//! relation (inside) and the personal-space/solid-overlap relation
//! (outside — the folded solid_overlap scope) that
//! world-fixed `forbidden_region` cannot express.
//!
//! The central scenarios mirror the family's real incidents:
//!   inside  — onze's camera-follow drift (the follower sprite
//!             escapes the camera's anchored view box);
//!   outside — doom's player-walks-through-demons (enemies
//!             penetrate the player anchor's personal-space box).

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

/// The anchor marker: the entity whose live translation centers
/// the box (the camera/player target). Reflect is required for
/// the recorder's dynamic-type resolution; uniquely named across
/// suites (short-name resolution is ambiguous otherwise).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct EcAnchor;

/// The target marker: the judged entities (followers for the
/// inside form; enemies for the outside form).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct EcTarget;

fn scenario_with_invariant(inv: &str) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

/// The camera-follow shape (INSIDE): the follower must stay within
/// the anchor's box (half-extent 1.0 each axis — a generous view
/// box). Instant-fire form (no window_s): any escape episode is a
/// finding, no minimum dwell.
const FOLLOW_INSIDE_INV: &str = r#"
    "name": "follower_stays_in_view",
    "rule": "entity_containment",
    "target_selector": {"with_component": {"name": "EcTarget"}},
    "anchor_selector": {"with_component": {"name": "EcAnchor"}},
    "anchor_half_extents": [1.0, 1.0, 1.0],
    "must_stay": "inside",
    "window_s": 1.0"#;

/// The personal-space shape (OUTSIDE): no enemy within the
/// player anchor's box (half-extent 0.5). This is the folded
/// solid_overlap scope — doom's "no Enemy within 1.1 m of the
/// Player anchor".
const PERSONAL_SPACE_OUTSIDE_INV: &str = r#"
    "name": "no_enemy_touching_player",
    "rule": "entity_containment",
    "target_selector": {"with_component": {"name": "EcTarget"}},
    "anchor_selector": {"with_component": {"name": "EcAnchor"}},
    "anchor_half_extents": [0.5, 0.5, 0.5],
    "must_stay": "outside",
    "window_s": 1.0"#;

// ---------------------------------------------------------------------------
// The inside (camera-follow) polarity
// ---------------------------------------------------------------------------

/// The drifting-follower incident: the anchor crawls +x while
/// the follower stays put — the follower falls out of the
/// anchor's box (camera follow that forgot the follow). The
/// anchor's movement keeps frozen_world quiet; the follower also
/// micro-wiggles so neither stands still.
fn drifting_follow_fixture() -> App {
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(
        Update,
        |mut q: Query<(&mut Transform, Option<&EcAnchor>)>| {
            for (mut t, anchor) in q.iter_mut() {
                match anchor {
                    Some(_) => {
                        t.translation.x += 0.05;
                        t.translation.z = (t.translation.x * 1.1).sin() * 0.01;
                    }
                    None => {
                        t.translation.z = (t.translation.x * 0.9).sin() * 0.01;
                    }
                }
            }
        },
    );
    // Follower starts INSIDE the anchor's box (distance 0.5 <
    // 1.0): stays until the anchor crawls away.
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(0.5, 0.0, 0.0)));
    app
}

#[test]
fn drifting_follower_escapes_the_anchored_box() {
    let _slot = common::run_slot();
    let mut app = drifting_follow_fixture();
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    crate::golden::check(
        "entity_containment__drifting_follower_escapes_the_anchored_box",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "entity_containment")
        .expect("expected an entity_containment finding");
    assert!(
        v.detail.contains("escaped the anchored containment box"),
        "{}",
        v.detail
    );
    // Meta evidence: one escaping target, polarity echoed, one
    // anchor observed.
    let meta = v.meta.as_ref().expect("episode finding carries _meta");
    let ec = meta
        .containment_episode
        .as_ref()
        .expect("_meta carries the containment episode block");
    assert_eq!(ec.sampled_entities, 1);
    assert!(!ec.roster_truncated);
    assert_eq!(ec.roster.len(), 1);
    assert_eq!(
        ec.must_stay,
        Some(bevy_playtest::enums::ContainmentSide::Inside)
    );
    assert_eq!(ec.anchors, 1, "one anchor observed over the run");
    // Escape distance grows as the anchor crawls: worst ≥ ~1.0
    // (anchor reaches x≈2 over 40+ frames, follower at 0.5).
    assert!(
        ec.roster[0].worst_excursion > 0.5,
        "worst escape: {}",
        ec.roster[0].worst_excursion
    );
    assert!(ec.roster[0].violating_frames >= 60);
}

/// Control (inside): a follower that keeps UP with the moving
/// anchor passes. Both translate together — pure agreement, the
/// relation the rule exists to prove.
#[test]
fn tracking_follower_passes() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(
        Update,
        |mut q: Query<(&mut Transform, Option<&EcAnchor>)>| {
            for (mut t, anchor) in q.iter_mut() {
                if anchor.is_some() {
                    t.translation.x += 0.05;
                    t.translation.z = (t.translation.x * 1.1).sin() * 0.01;
                } else {
                    // Track: copy the anchor's trajectory via the
                    // shared frame counter implied by t.x progression
                    // — simplified: move the same amount.
                    t.translation.x += 0.05;
                    t.translation.z = (t.translation.x * 1.1).sin() * 0.01;
                }
            }
        },
    );
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(0.5, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "entity_containment"));
}

// ---------------------------------------------------------------------------
// The outside (personal-space / solid-overlap) polarity
// ---------------------------------------------------------------------------

/// The walk-through incident (OUTSIDE): the enemy crawls INTO
/// the stationary player anchor's personal-space box and stays —
/// the player-walks-through-demons shape (mirrored: enemy through
/// player). The player micro-wiggles so frozen_world stays quiet.
fn penetration_fixture() -> App {
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(
        Update,
        |mut q: Query<(&mut Transform, Option<&EcAnchor>)>| {
            for (mut t, anchor) in q.iter_mut() {
                if anchor.is_some() {
                    t.translation.z = (t.translation.x * 0.3).sin() * 0.01;
                } else {
                    t.translation.x += if t.translation.x > 0.0 { -0.1 } else { 0.0 };
                    t.translation.z = (t.translation.x * 0.9).sin() * 0.01;
                }
            }
        },
    );
    // Enemy starts OUTSIDE the player's box (x=1.0 > 0.5 half).
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(1.0, 0.0, 0.0)));
    app
}

#[test]
fn enemy_penetrating_the_player_anchor_fails() {
    let _slot = common::run_slot();
    let mut app = penetration_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(PERSONAL_SPACE_OUTSIDE_INV),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "entity_containment")
        .expect("expected an entity_containment finding");
    assert!(
        v.detail.contains("penetrated the anchored exclusion box"),
        "{}",
        v.detail
    );
    let meta = v.meta.as_ref().expect("episode finding carries _meta");
    let ec = meta
        .containment_episode
        .as_ref()
        .expect("_meta carries the containment episode block");
    assert_eq!(
        ec.must_stay,
        Some(bevy_playtest::enums::ContainmentSide::Outside)
    );
    assert_eq!(ec.roster.len(), 1);
    // Penetration depth ≤ smallest half extent (0.5); enemy crawls
    // to the anchor center, so depth approaches 0.5.
    assert!(
        ec.roster[0].worst_excursion <= 0.5 + 1e-3 && ec.roster[0].worst_excursion > 0.2,
        "worst depth: {}",
        ec.roster[0].worst_excursion
    );
}

/// Control (outside): an enemy that keeps its distance passes.
#[test]
fn distant_enemy_passes() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(
        Update,
        |mut q: Query<(&mut Transform, Option<&EcAnchor>)>| {
            for (mut t, anchor) in q.iter_mut() {
                if anchor.is_some() {
                    t.translation.z = (t.translation.x * 0.3).sin() * 0.01;
                } else {
                    t.translation.x += 0.05;
                    t.translation.z = (t.translation.x * 0.9).sin() * 0.01;
                }
            }
        },
    );
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(1.0, 0.0, 0.0)));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(PERSONAL_SPACE_OUTSIDE_INV),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "entity_containment"));
}

// ---------------------------------------------------------------------------
// Soak boundary (the FR window doctrine, both sides)
// ---------------------------------------------------------------------------

/// Escape-and-return: the follower is planted OUTSIDE the
/// anchor's box (an escape, inside-form) from the first observed
/// frame, and RETURNS to compliance at `leave_at` — the same
/// boundary pair FR's battery pins. The return is what CLOSES
/// the episode mid-run; a follower that never returns drains at
/// run-end with a full-run span, which is a different test
/// story. Planner-frame counting; observed frames are
/// planner-minus-one (post-update snapshots).
#[allow(clippy::type_complexity)] // the closure shape mirrors FR's fixture
fn escaping_until_frame(
    leave_at: u32,
) -> impl FnMut(Query<(&mut Transform, Option<&EcAnchor>)>, Local<f32>, Local<u32>) {
    move |mut q, mut phase, mut frame| {
        *phase += 0.37;
        *frame += 1;
        for (mut t, anchor) in q.iter_mut() {
            if anchor.is_some() {
                // The anchor holds the origin, micro-wiggling so
                // it never reads as frozen.
                t.translation.z = phase.sin() * 0.01;
            } else if *frame > leave_at {
                // RETURN TO COMPLIANCE: back inside the box
                // (x=0, well within the half-1.0 extents).
                t.translation.x = 0.0;
                t.translation.z = phase.sin() * 0.01;
            } else {
                // Escaping: x=2 is one unit beyond the +x face.
                t.translation.x = 2.0;
                t.translation.z = phase.sin() * 0.01;
            }
        }
    }
}

#[test]
fn escape_episode_exactly_at_the_window_fires() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(Update, escaping_until_frame(61));
    // Planted OUTSIDE-relative... no: planted at x=2.0, far
    // outside the anchor's half-1.0 box — escaping from the
    // first observed frame.
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(2.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    // Observed violating frames 0..=60 → span exactly 1.0 =
    // window_s → must fire (strict discard <).
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "entity_containment")
        .expect("span of exactly window_s must fire");
    let ec = v
        .meta
        .as_ref()
        .unwrap()
        .containment_episode
        .as_ref()
        .unwrap();
    assert_eq!(ec.roster[0].first_frame, 0);
}

#[test]
fn escape_episode_one_frame_under_the_window_discards() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(Update, escaping_until_frame(60));
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(2.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    // Observed violating frames 0..=59 → span 59/60 < 1.0 →
    // sub-soak, discarded — the run passes.
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// Vacuity (both clauses)
// ---------------------------------------------------------------------------

/// A never-spawning target component: the invariant is vacuous —
/// `vacuous_invariant` gates the run (the FR doctrine).
#[test]
fn never_spawning_target_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    // The anchor exists and moves; NO target entity ever spawns.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<EcAnchor>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app.world_mut()
        .spawn((EcAnchor, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant")
        .expect("a never-matching target selector is vacuous");
    assert!(
        v.detail
            .contains("never resolved a checkable target entity"),
        "{}",
        v.detail
    );
}

/// The never-anchored clause: targets abound, but the anchor
/// component never spawns — a box centered on nothing verifies
/// nothing, and the run must NOT read green.
#[test]
fn never_spawning_anchor_is_its_own_vacuity() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    // The targets exist and move; NO anchor entity ever spawns.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<EcTarget>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app.world_mut()
        .spawn((EcTarget, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant")
        .expect("a never-appearing anchor is its own vacuity");
    assert!(
        v.detail.contains("never observed an anchor entity"),
        "{}",
        v.detail
    );
}

/// Self-anchoring is skipped: an entity carrying BOTH markers is
/// never judged against its own box — with only that entity in
/// the world, the invariant is vacuous on the never-resolved
/// story (no OTHER target to judge), not a silent green.
#[test]
fn self_anchor_is_skipped() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EcAnchor>();
    app.register_type::<EcTarget>();
    app.register_type::<Transform>();
    app.add_systems(Update, |mut q: Query<&mut Transform, With<EcAnchor>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    // One entity carrying BOTH markers: its own box contains it
    // by construction — must not satisfy the vacuity bar on its
    // own (self-anchor skipped means no target ever resolved).
    app.world_mut()
        .spawn((EcAnchor, EcTarget, Transform::from_xyz(0.0, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(FOLLOW_INSIDE_INV)).unwrap();
    let vacuous = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant");
    assert!(
        vacuous.is_some(),
        "self-only world must be vacuous (no checkable target), got {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// Validation grammar (load-time rejection battery)
// ---------------------------------------------------------------------------

fn containment_json(inv: serde_json::Value) -> serde_json::Value {
    // The invariant carries its own "rule" — the
    // foreign-direction test hands in a component_check body.
    serde_json::json!({
        "bot": { "type": "explorer" },
        "duration_s": 10.0,
        "invariants": [inv],
    })
}

fn good_containment() -> serde_json::Value {
    serde_json::json!({
        "name": "follower_stays_in_view",
        "rule": "entity_containment",
        "target_selector": {"with_component": {"name": "EcTarget"}},
        "anchor_selector": {"with_component": {"name": "EcAnchor"}},
        "anchor_half_extents": [1.0, 1.0, 1.0],
        "must_stay": "inside",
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
fn containment_parses_and_validates_clean() {
    let json = containment_json(good_containment());
    let s: Scenario = serde_json::from_value(json.clone()).unwrap();
    assert!(s.invariants[0].must_stay.is_some());
    let errs = lint_errors(&json);
    assert!(
        errs.is_empty(),
        "well-formed entity_containment must lint clean: {errs:?}"
    );
}

#[test]
fn containment_requires_a_target_selector() {
    let mut inv = good_containment();
    inv["target_selector"] = serde_json::json!(null);
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("entity_containment requires") && e.contains("target_selector")),
        "{errs:?}"
    );
}

#[test]
fn containment_requires_an_anchor_selector() {
    let mut inv = good_containment();
    inv["anchor_selector"] = serde_json::json!(null);
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("entity_containment requires") && e.contains("anchor_selector")),
        "{errs:?}"
    );
}

#[test]
fn containment_requires_positive_half_extents() {
    for bad in [
        serde_json::json!([0.0, 1.0, 1.0]),
        serde_json::json!([1.0, -0.5, 1.0]),
    ] {
        let mut inv = good_containment();
        inv["anchor_half_extents"] = bad;
        let errs = lint_errors(&containment_json(inv));
        assert!(
            errs.iter()
                .any(|e| e.contains("anchor_half_extents must be finite")),
            "{errs:?}"
        );
    }
}

#[test]
fn containment_requires_must_stay() {
    let mut inv = good_containment();
    inv.as_object_mut().unwrap().remove("must_stay");
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("must_stay")),
        "polarity is required, no default: {errs:?}"
    );
}

#[test]
fn containment_rejects_foreign_fields() {
    for (field, value) in [
        ("min_distance", serde_json::json!(0.5)),
        ("tolerance", serde_json::json!(0.01)),
        ("check", serde_json::json!("le")),
    ] {
        let mut inv = good_containment();
        inv[field] = value;
        let errs = lint_errors(&containment_json(inv));
        assert!(
            errs.iter().any(|e| e.contains(field)),
            "'{field}' must be rejected on entity_containment: {errs:?}"
        );
    }
}

#[test]
fn containment_anchor_fields_are_foreign_on_other_rules() {
    // The reverse direction: the anchor grammar on, say,
    // component_check rejects — a silent pass would mean the
    // anchor fields ride along unvalidated on rules that ignore
    // them.
    let inv = serde_json::json!({
        "name": "hp_floor",
        "rule": "component_check",
        "target_selector": {"with_component": {"name": "Hp"}},
        "path": "current",
        "check": "le",
        "value": 100,
        "anchor_selector": {"with_component": {"name": "EcAnchor"}},
    });
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("'anchor_selector' is not supported by component_check — this field belongs to entity_containment only")),
        "{errs:?}"
    );
}

#[test]
fn containment_window_s_is_optional_instant_form() {
    let mut inv = good_containment();
    inv["window_s"] = serde_json::json!(null);
    inv.as_object_mut().unwrap().remove("window_s");
    let json = containment_json(inv);
    let errs = lint_errors(&json);
    assert!(
        errs.is_empty(),
        "windowless entity_containment is the instant form: {errs:?}"
    );
}

#[test]
fn containment_rejects_driver_fields_without_window_s() {
    let mut inv = good_containment();
    inv.as_object_mut().unwrap().remove("window_s");
    inv["driver_resource"] = serde_json::json!("EcClock");
    inv["driver_path"] = serde_json::json!("minutes");
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("driver fields") && e.contains("window_s")),
        "{errs:?}"
    );
}

#[test]
fn containment_soak_must_fit_the_run() {
    let mut inv = good_containment();
    inv["window_s"] = serde_json::json!(600.0);
    inv["driver_resource"] = serde_json::json!("EcClock");
    inv["driver_path"] = serde_json::json!("minutes");
    inv["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(&containment_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("exceeds the run duration")),
        "600 units at 10/s = 60s > 10s run: {errs:?}"
    );
}
