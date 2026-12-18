//! Behavioral battery for the `structure_clearance` rule: the
//! variable-margin spatial oracle. Selected pairs (optionally
//! restricted to live enum variants via `variant_any`) are held to
//! `distance ≥ margin(a) + margin(b)` with each entity's margin
//! read live from a reflected `margin_component.margin_path` leaf —
//! the pair-sum predicate a flat `min_distance` cannot express
//! (overmind's hull radii: a bastion is not a storehouse).
//!
//! Violating frames fold into episodes (the observation is the
//! penetration DEPTH, margin_sum − distance, larger = worse); only
//! an episode soaking past `window_s` in driver units becomes a
//! finding. The motivating defect (overmind RED twin 2de6471): a
//! founding gate exempting one founding path (vent-anchored
//! extractors) lets structures complete interpenetrating — the
//! sequential form no single-frame oracle catches.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

/// Selector component: the structure-kind enum (mirrors overmind's
/// `Kind` — an 11-variant enum of which only some variants are
/// structures worth spacing).
#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
enum ScKind {
    Bastion,
    Storehouse,
    Drone,
}

/// One-source-of-truth margin component (mirrors the intended
/// `HullRadius(f32)` seat edit: a newtype whose numeric leaf is
/// reflect path "0").
#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct ScHullRadius(f32);

fn clearances_hold(mut q: Query<(&ScKind, &mut Transform)>) {
    // Margin-respecting movement: keep every pair further apart
    // than the pair-sum of the margins (bastion 0.4, storehouse
    // 0.2, pair-sum 0.6) while EVERY transform keeps genuinely
    // changing (values drift, not reassigned — phantom writes
    // are the frozen_world false friend).
    for (kind, mut t) in q.iter_mut() {
        let m = match kind {
            ScKind::Bastion => 0.4,
            ScKind::Storehouse => 0.2,
            ScKind::Drone => 0.05,
        };
        // Outward drift: separation only grows, always ≥ the
        // spawn distance 1.0 > pair-sum 0.6.
        let dir = t.translation.x.signum();
        t.translation.x += dir * 0.01;
        t.translation.z = m * t.translation.x.sin() * 0.1;
    }
}

/// Interpenetration: structures placed INSIDE their pair-sum (the
/// extractor-completes-atop-a-standing-bastion shape).
fn clearances_break(mut q: Query<(&ScKind, &mut Transform)>) {
    for (kind, mut t) in q.iter_mut() {
        let m = match kind {
            ScKind::Bastion => 0.4,
            ScKind::Storehouse => 0.2,
            ScKind::Drone => 0.05,
        };
        // Settle INSIDE the pair-sum fast, then keep genuinely
        // changing without ever leaving the interpenetration band:
        // each structure converges toward its margin/2 from
        // center and trembles (values change every frame —
        // frozen_world stays quiet, the episode persists).
        let target = t.translation.x.signum() * (m / 2.0);
        t.translation.x += (target - t.translation.x) * 0.5;
        t.translation.z = m * t.translation.x.sin() * 0.1;
    }
}

fn app_fixture(movement: fn(Query<(&ScKind, &mut Transform)>)) -> App {
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    app.add_systems(Update, movement);
    // Two structures 1.0 apart at spawn: at margins 0.4 + 0.2 = a
    // comfortable 0.6 pair-sum. The pair-sum predicate is what the
    // movement systems either respect (control) or violate (case).
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(0.4),
        Transform::from_xyz(0.5, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.2),
        Transform::from_xyz(-0.5, 0.0, 0.0),
    ));
    app
}

fn scenario_with_invariant(inv: &str) -> bevy_playtest::scenario::Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const CLEARANCE_INV: &str = r#"
    "name": "structures_do_not_overlap",
    "rule": "structure_clearance",
    "target_selector": {"with_component": {"name": "ScKind"}},
    "margin_component": "ScHullRadius",
    "margin_path": "0",
    "window_s": 1.0"#;

// ---------------------------------------------------------------------------
// The interpenetration shape
// ---------------------------------------------------------------------------

/// THE defect shape: structures sit deeper than their pair-sum for
/// the whole run. One finding, naming the pair and the depth, with
/// the episode evidence in `_meta` — and the depth is POSITIVE
/// (penetration, not distance).
#[test]
fn interpenetrating_structures_fail_the_soak() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_break);
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    crate::golden::check(
        "structure_clearance__interpenetrating_structures_fail_the_soak",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "structure_clearance")
        .expect("expected a structure_clearance finding");
    assert!(
        v.detail.contains("interpenetrated"),
        "detail must name interpenetration: {}",
        v.detail
    );
    // `_meta` roster evidence: one distinct pair, worst_depth is
    // the DEEPEST penetration (LargerIsWorse), not the shallowest.
    let meta = v.meta.as_ref().expect("episode finding carries _meta");
    let sc = meta
        .structure_episode
        .as_ref()
        .expect("_meta carries the structure episode block");
    assert_eq!(sc.sampled_pairs, 1, "one distinct pair in the roster");
    assert!(!sc.roster_truncated);
    assert_eq!(sc.roster.len(), 1);
    // Geometry: the pair settles at |x_a − x_b| = (0.4/2 +
    // 0.2/2) = 0.3 distance vs a 0.6 pair-sum → depth ≈ 0.3.
    assert!(
        sc.roster[0].worst_depth > 0.2 && sc.roster[0].worst_depth < 0.45,
        "worst depth in the interpenetrating band: {}",
        sc.roster[0].worst_depth
    );
    assert!(sc.roster[0].violating_frames >= 1);
}

/// Control: structures that always respect their pair-sum pass —
/// including RIGHT at the boundary (distance == pair-sum is legal;
/// the predicate is distance < margin_sum, not ≤).
#[test]
fn margin_respecting_structures_pass() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_hold);
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "structure_clearance"));
}

/// FLAT-DISTANCE DISCRIMINATION, the flat-form half of the
/// litmus: the same two structures sit 0.45 apart — INTERSECTING
/// for structure_clearance (0.45 < pair-sum 0.6) but APART for a
/// flat min_distance of 0.3 (0.45 > 0.3). A rule that passed this
/// world with a flat threshold would prove the pair-sum predicate
/// was never really computed; the pair-sum's specificity is the
/// whole point of the rule.
#[test]
fn pair_sum_depth_beats_a_flat_distance_floors_baseline() {
    let _slot = common::run_slot();
    // Fixed interpenetration geometry: bastion at +0.225,
    // storehouse at −0.225 → 0.45 apart, 0.15 short of the 0.6
    // pair-sum, comfortably above a flat 0.3 floor.
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    // Keep the world observable (moving) without disturbing the
    // pair's x separation.
    app.add_systems(Update, |mut q: Query<&mut Transform, With<ScKind>>| {
        for mut t in q.iter_mut() {
            t.translation.z = (t.translation.z + 0.01).sin() * 0.02;
        }
    });
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(0.4),
        Transform::from_xyz(0.225, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.2),
        Transform::from_xyz(-0.225, 0.0, 0.0),
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "0.45 apart with a 0.6 pair-sum must fail; violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "structure_clearance"),
        "the pair-sum predicate (0.6) — not a flat distance — must be the judge"
    );
}

// ---------------------------------------------------------------------------
// variant_any: the set-restriction selector
// ---------------------------------------------------------------------------

/// variant_any narrows the enumeration: with the pair restricted
/// to Storehouse-only, a Bastion↔Storehouse overlap is OUT of
/// scope and the run passes — the restriction selects WHICH kinds
/// the rule spaces (overmind: 11 enum variants, 5 structures).
#[test]
fn variant_any_narrows_the_enumeration() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_break);
    let scen = scenario_with_invariant(
        r#"
    "name": "storehouses_do_not_overlap",
    "rule": "structure_clearance",
    "target_selector": {"with_component": {"name": "ScKind"}},
    "variant_any": ["Storehouse"],
    "margin_component": "ScHullRadius",
    "margin_path": "0",
    "window_s": 1.0"#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    // Only one Storehouse exists — nothing left to pair → but
    // that is a matched-but-unpairable shape... NO: with the
    // Bastion excluded there is never a pair, so this must be
    // VACUOUS, never a pass (a restricted rule with nothing to
    // pair proves nothing).
    let vacuous = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "storehouses_do_not_overlap");
    assert!(
        vacuous.is_some(),
        "a variant_any excluding all but one entity must yield vacuous_invariant, \
         never a silent pass: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
}

/// variant_any covering both kinds sees the same overlap the
/// unrestricted form does — the restriction is a NARROWING, not a
/// different predicate.
#[test]
fn variant_any_covering_both_kinds_sees_the_overlap() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_break);
    let scen = scenario_with_invariant(
        r#"
    "name": "structures_do_not_overlap",
    "rule": "structure_clearance",
    "target_selector": {"with_component": {"name": "ScKind"}},
    "variant_any": ["Bastion", "Storehouse"],
    "margin_component": "ScHullRadius",
    "margin_path": "0",
    "window_s": 1.0"#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "structure_clearance"));
}

// ---------------------------------------------------------------------------
// Fly-by and soak
// ---------------------------------------------------------------------------

/// The fly-by doctrine (inherited from pairwise): a violation
/// episode shorter than `window_s` is DISCARDED — interpenetration
/// that resolves quickly (spawning animation overlap, a settling
/// bounce) is a transient, not a finding. Bodies cross through in
/// ~2 frames against a 1.0s soak.
#[test]
fn fast_fly_by_is_discarded() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    app.add_systems(Update, |mut q: Query<(&ScKind, &mut Transform)>| {
        for (_kind, mut t) in q.iter_mut() {
            t.translation.x += if t.translation.x >= 0.0 { 0.6 } else { -0.6 };
        }
    });
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(0.4),
        Transform::from_xyz(0.05, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.2),
        Transform::from_xyz(-0.05, 0.0, 0.0),
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "sub-soak overlap must not become a finding: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.detail.clone()))
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// Vacuity and config errors
// ---------------------------------------------------------------------------

/// A selector that never pairs proves nothing: unspawned selector
/// → `vacuous_invariant`.
#[test]
fn never_spawned_selector_is_vacuous() {
    let _slot = common::run_slot();
    #[derive(Component, Reflect, Default)]
    #[reflect(Component)]
    struct ScUnspawned;

    let mut app = App::new();
    app.register_type::<ScUnspawned>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.01;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));

    let scen = scenario_with_invariant(
        r#"
    "name": "ghost_pair",
    "rule": "structure_clearance",
    "target_selector": {"with_component": {"name": "ScUnspawned"}},
    "margin_component": "ScHullRadius",
    "margin_path": "0",
    "window_s": 1.0"#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "ghost_pair")
        .expect("vacuous_invariant names the ghost-pair invariant");
    assert!(v.detail.contains("never had a pair"), "{}", v.detail);
}

/// The margin half's own hole: entities with the selector but NO
/// readable margin leaf are not checkable — a lone checkable
/// entity means the rule never paired and must report VACUOUS
/// (disclosing the authoring gap), never silently pass. Here one
/// structure lacks the ScHullRadius component entirely.
#[test]
fn missing_margin_component_makes_the_other_side_uncountable() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    // Interpenetrating geometry with only ONE side carrying a
    // margin: the pair cannot be judged (the pair-sum needs both
    // halves), so the rule has nothing checkable → vacuity, and
    // the audit discloses the authoring gap.
    app.add_systems(Update, |mut q: Query<(&ScKind, &mut Transform)>| {
        for (_kind, mut t) in q.iter_mut() {
            t.translation.x = t.translation.x.signum() * 0.05;
            t.translation.z = t.translation.x.sin() * 0.01;
        }
    });
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(0.4),
        Transform::from_xyz(0.05, 0.0, 0.0),
    ));
    app.world_mut()
        .spawn((ScKind::Storehouse, Transform::from_xyz(-0.05, 0.0, 0.0)));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "structures_do_not_overlap"),
        "an unjudgeable pair (missing margin) must disclose as vacuous: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.detail.clone()))
            .collect::<Vec<_>>()
    );
}

/// Unregistered margin_component is an authoring mistake:
/// `oracle_error` (config), never the game's fault — and the
/// config error suppresses the vacuity double-report.
#[test]
fn unregistered_margin_component_reports_config_error() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_hold);
    let scen = scenario_with_invariant(
        r#"
    "name": "structures_do_not_overlap",
    "rule": "structure_clearance",
    "target_selector": {"with_component": {"name": "ScKind"}},
    "margin_component": "NoSuchMargin",
    "margin_path": "0",
    "window_s": 1.0"#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "oracle_error" && v.target == "structures_do_not_overlap"),
        "unregistered margin_component must be an oracle_error naming the invariant"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "structures_do_not_overlap"),
        "config-errored invariant must not double-report vacuity"
    );
}

// ---------------------------------------------------------------------------
// Load-time validation
// ---------------------------------------------------------------------------

/// The load gate: each required piece of the grammar rejects its
/// omission with a diagnostic naming the field (selector, margin
/// halves, window_s; empty variant_any; foreign threshold fields).
#[test]
fn load_validation_rejects_malformed_invariants() {
    let cases: &[(&str, String)] = &[
        (
            "no_selector",
            json_for(
                "no_selector",
                r#""margin_component": "ScHullRadius", "margin_path": "0", "window_s": 1.0"#,
            ),
        ),
        (
            "no_margin_component",
            json_for(
                "no_margin_component",
                r#""target_selector": {"with_component": {"name": "ScKind"}}, "margin_path": "0", "window_s": 1.0"#,
            ),
        ),
        (
            "no_margin_path",
            json_for(
                "no_margin_path",
                r#""target_selector": {"with_component": {"name": "ScKind"}}, "margin_component": "ScHullRadius", "window_s": 1.0"#,
            ),
        ),
        (
            "no_window",
            json_for(
                "no_window",
                r#""target_selector": {"with_component": {"name": "ScKind"}}, "margin_component": "ScHullRadius", "margin_path": "0""#,
            ),
        ),
        (
            "empty_variant_any",
            json_for(
                "empty_variant_any",
                r#""target_selector": {"with_component": {"name": "ScKind"}}, "variant_any": [], "margin_component": "ScHullRadius", "margin_path": "0", "window_s": 1.0"#,
            ),
        ),
        (
            "foreign_min_distance",
            json_for(
                "foreign_min_distance",
                r#""target_selector": {"with_component": {"name": "ScKind"}}, "min_distance": 0.5, "margin_component": "ScHullRadius", "margin_path": "0", "window_s": 1.0"#,
            ),
        ),
    ];
    for (name, json) in cases {
        // Parse succeeds (unknown-field rejection aside, the fields
        // are all known grammar); the VALIDATION layer rejects the
        // malformed combination.
        let scenario: bevy_playtest::scenario::Scenario =
            serde_json::from_str(json).expect("well-formed envelope parses");
        let msg = match bevy_playtest::scenario::validate_scenario(&scenario) {
            Err(bevy_playtest::scenario::ScenarioError::Rejected(msg)) => msg,
            other => panic!("case {name} must be rejected at validation: {other:?}"),
        };
        assert!(
            msg.contains("structure_clearance") || msg.contains(name),
            "case {name}: diagnostic must name the rule or invariant: {msg}"
        );
    }
}

/// Assemble one malformed-invariant scenario document for the
/// load-validation battery (raw strings keep the JSON readable).
fn json_for(name: &str, tail: &str) -> String {
    format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
        "invariants":[{{"name": "{name}", "rule": "structure_clearance", {tail}}}]}}"#
    )
}

// ---------------------------------------------------------------------------
// Metadata serialization smoke
// ---------------------------------------------------------------------------

/// The `_meta` block serializes with the documented key
/// (`structure_episode`, roster field `worst_depth` — NOT
/// pairwise's `worst_distance`: the observation is a depth, and
/// reusing the distance name would silently invert the reader's
/// arithmetic).
#[test]
fn episode_meta_serializes_stably_with_worst_depth() {
    let _slot = common::run_slot();
    let mut app = app_fixture(clearances_break);
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "structure_clearance")
        .expect("finding present");
    let meta = v.meta.as_ref().expect("_meta present");
    let json = serde_json::to_value(meta).unwrap();
    let sc = json
        .get("structure_episode")
        .expect("structure_episode key present");
    assert!(sc.get("sampled_pairs").is_some());
    assert!(sc.get("roster").is_some());
    assert!(sc.get("roster_truncated").is_some());
    let entry = sc
        .get("roster")
        .and_then(|r| r.get(0))
        .expect("roster non-empty");
    for key in [
        "low",
        "high",
        "first_frame",
        "worst_depth",
        "worst_frame",
        "violating_frames",
    ] {
        assert!(entry.get(key).is_some(), "roster entry key {key}");
    }
    assert!(
        entry.get("worst_distance").is_none(),
        "the wire field must be worst_depth, not pairwise's worst_distance"
    );
}

// ---------------------------------------------------------------------------
// G2 (review round 1): the margin sanity guard is load-bearing and
// must be PINNED, not trusted. A non-finite (NaN) or non-positive
// margin makes an entity unjudgeable — the guard skips it, the
// pair collapses, and the run must disclose VACUITY, never
// silently pass (the mutation twin that caught this: removing the
// guard makes the same world match and report nothing).
// ---------------------------------------------------------------------------

/// NaN margin on one side of an interpenetrating pair: the guard
/// must skip the entity, the rule never pairs, and the honest
/// outcome is vacuous_invariant — a silent pass here means the
/// guard was mutated away (the reviewer's survival mutation).
#[test]
fn nan_margin_discloses_vacuity_never_a_silent_pass() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    // Genuinely-changing transforms (tremble) — frozen_world must
    // stay quiet so the ONLY possible findings are this rule's.
    app.add_systems(Update, |mut q: Query<(&ScKind, &mut Transform)>| {
        for (_kind, mut t) in q.iter_mut() {
            t.translation.x = t.translation.x.signum() * 0.05;
            t.translation.z = t.translation.x.sin() * 0.01;
        }
    });
    // Interpenetrating geometry (0.1 apart, pair-sum 0.6) with one
    // side's margin poisoned NaN: distance 0.1 < 0.6 would be the
    // deepest violation if judged — but NaN margins are never
    // judgeable, so the pair must NOT fire; the guard's skip is
    // the load-bearing behavior.
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(f32::NAN),
        Transform::from_xyz(0.05, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.2),
        Transform::from_xyz(-0.05, 0.0, 0.0),
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    let fired = report
        .violations
        .iter()
        .any(|v| v.rule == "structure_clearance");
    assert!(
        !fired,
        "a NaN-margin pair must never fire (unjudgeable, the guard skips it): {:?}",
        report.violations
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "structures_do_not_overlap"),
        "a NaN margin must collapse the pair and disclose vacuity: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
    );
}

/// Negative margin: same doctrine, the guard's other arm
/// (`margin <= 0.0`). A negative margin is not a bigger hull on
/// the other side of zero — it is garbage, and garbage must skip
/// to vacuity, never feed the pair-sum arithmetic.
#[test]
fn negative_margin_discloses_vacuity_never_a_silent_pass() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    app.add_systems(Update, |mut q: Query<(&ScKind, &mut Transform)>| {
        for (_kind, mut t) in q.iter_mut() {
            t.translation.x = t.translation.x.signum() * 0.05;
            t.translation.z = t.translation.x.sin() * 0.01;
        }
    });
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(-0.4),
        Transform::from_xyz(0.05, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.2),
        Transform::from_xyz(-0.05, 0.0, 0.0),
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    let fired = report
        .violations
        .iter()
        .any(|v| v.rule == "structure_clearance");
    assert!(
        !fired,
        "a negative-margin pair must never feed the pair-sum: {:?}",
        report.violations
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "structures_do_not_overlap"),
        "a negative margin must collapse the pair and disclose vacuity: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
    );
}

// ---------------------------------------------------------------------------
// G3 (review round 1): the boundary claim is load-bearing
// contract — `distance == pair_sum` is LEGAL (the predicate is
// distance < margin_sum, not ≤), and the battery must pin the
// exact boundary, not just open water. Exact-binary numbers only
// (0.25 + 0.25 == 0.5 with zero rounding), with tremble on the
// orthogonal axes so frozen_world stays quiet while x HOLDS the
// boundary: flipping the predicate to ≤ must flip this test.
// ---------------------------------------------------------------------------

#[test]
fn exact_boundary_distance_equal_to_pair_sum_is_legal() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<ScKind>();
    app.register_type::<ScHullRadius>();
    app.register_type::<Transform>();
    // Margins 0.25/0.25 (sum exactly 0.5 in binary), x pinned at
    // ±0.25 (distance exactly 0.5, depth exactly 0.0 — ON the
    // boundary, never inside), z trembling (genuine change every
    // frame without ever moving the pair sum).
    app.add_systems(
        Update,
        |mut q: Query<(&ScKind, &mut Transform)>, mut i: Local<u32>| {
            *i += 1;
            for (_kind, mut t) in q.iter_mut() {
                t.translation.x = 0.25 * t.translation.x.signum();
                t.translation.z = (*i as f32 * 0.01).sin() * 0.01;
            }
        },
    );
    app.world_mut().spawn((
        ScKind::Bastion,
        ScHullRadius(0.25),
        Transform::from_xyz(0.25, 0.0, 0.0),
    ));
    app.world_mut().spawn((
        ScKind::Storehouse,
        ScHullRadius(0.25),
        Transform::from_xyz(-0.25, 0.0, 0.0),
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(CLEARANCE_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    let fired = report
        .violations
        .iter()
        .any(|v| v.rule == "structure_clearance");
    assert!(
        !fired,
        "distance == pair_sum is LEGAL: the predicate is distance < margin_sum, \
         never <=. A firing here means the boundary flipped: {:?}",
        report.violations
    );
    // And the boundary run is not vacuous: the pair WAS judged
    // (two checkable entities co-existed), so no vacuity finding
    // may appear either — the run is a genuine judged PASS.
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "a judged boundary pass must not disclose vacuity: {:?}",
        report.violations
    );
}
