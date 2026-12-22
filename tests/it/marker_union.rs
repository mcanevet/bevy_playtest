//! Behavioral battery for the `with_component_any` marker-union
//! selector: `TargetSelector::WithComponentAny { names }` scopes an
//! oracle to the UNION of the named components' entity sets.
//!
//! Doctrine pinned by the twins:
//! - union-or-nothing: an empty list, an unresolvable name, or
//!   an ambiguous short name rejects the WHOLE scenario naming the
//!   offender — never a silently narrowed set;
//! - a registered-but-never-instantiated name contributes zero
//!   entities (not vacuity when another name matched);
//! - dual-marker entities (in several named sets) are judged
//!   once — a set union, never a multiset sum;
//! - the union reaches every selector slot grammar-wide, and the
//!   silent lifecycle (nodes_in_bounds watcher init, recorder
//!   filter, vacuity audit) treats it exactly like the single
//!   name form.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::{validate_scenario, ScenarioError};
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

// ---------------------------------------------------------------------------
// Fixture types (Mu-prefixed — short-name collision discipline)
// ---------------------------------------------------------------------------

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuA(f32);

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuB(f32);

/// A registered component never instantiated in any fixture —
/// the zero-contribution name (registered-but-absent names are
/// NOT errors, and NOT vacuity when a sibling name matched).
#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuAbsent(f32);

/// A background body kept moving in static fixtures — the house
/// pattern: a world with no Transform change trips frozen_world,
/// and the GREEN twins below assert ORACLE behavior, not
/// liveness. The mover keeps the world observably alive.
#[derive(Component)]
struct MuMover;

fn wiggle_background(mut q: Query<&mut Transform, With<MuMover>>) {
    for mut t in q.iter_mut() {
        t.translation.x += 0.05;
    }
}

/// Registers the mover system and spawns its background body.
fn add_moving_background(app: &mut App) {
    app.add_systems(Update, wiggle_background);
    app.world_mut()
        .spawn((MuMover, Transform::from_xyz(50.0, 50.0, 50.0)));
}

fn scenario_with_invariant(inv: &str) -> bevy_playtest::scenario::Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const UNION_BOUNDS: &str = r#"
        "min_x": -10.0, "max_x": 10.0,
        "min_y": -10.0, "max_y": 10.0,
        "min_z": -10.0, "max_z": 10.0"#;

// ---------------------------------------------------------------------------
// Honest-failure twins: load-time rejections
// ---------------------------------------------------------------------------

/// Union-or-nothing at LOAD: an empty name list refuses the
/// whole scenario (never a silently vacuous rule).
#[test]
fn union_empty_list_rejects_at_load() {
    let inv = format!(
        r#"
        "name": "empty_union",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": []}}}},
        {UNION_BOUNDS}"#
    );
    let s = scenario_with_invariant(&inv);
    let err = validate_scenario(&s).expect_err("an empty union list must reject");
    assert!(
        matches!(err, ScenarioError::Rejected(_)),
        "empty union rejects at validation, got: {err:?}"
    );
}

/// A name that resolves to nothing refuses the whole scenario:
/// the run REJECTS with an oracle_error naming the offender —
/// never a narrowed union, never a silent skip. Load validation
/// is registry-blind, so this surfaces at run/probe time as a
/// gating config error.
#[test]
fn union_unknown_name_rejects_the_whole_rule_naming_it() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    let inv = format!(
        r#"
        "name": "typo_union",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "NoSuchThing"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    crate::golden::check(
        "marker_union__union_unknown_name_rejects_the_whole_rule_naming_it",
        &report,
    );
    assert!(report.status.is_game_failure());
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "oracle_error" || v.detail.contains("NoSuchThing"))
        .expect("an unresolvable union member must produce a gating error");
    assert!(
        finding.detail.contains("NoSuchThing"),
        "the error names the offender: {}",
        finding.detail
    );
    // Union-or-nothing: the resolvable sibling (MuA) is NOT
    // silently judged alone — the rule never ran at all.
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds" && !v.detail.contains("NoSuchThing")),
        "no narrowed-union findings: the whole rule rejected"
    );
}

/// A union member registered in the game but never spawned
/// contributes zero entities — not an error, and the remaining
/// name still runs the rule normally.
#[test]
fn never_instantiated_union_member_contributes_nothing() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuAbsent>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(50.0, 0.0, 0.0)));
    let inv = format!(
        r#"
        "name": "active_members_only",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuAbsent"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "the instantiated name still judges"
    );
}

// ---------------------------------------------------------------------------
// nodes_in_bounds twins: the silent lifecycle
// ---------------------------------------------------------------------------

/// A union-selected nodes_in_bounds rule must actually RECORD — the
/// watcher-init gate, recorder filter, and vacuity audit all treat
/// the union form as component-scoped. The union violation fires;
/// the negative control (everything in bounds) stays green and not
/// vacuous.
#[test]
fn union_nodes_in_bounds_fires_and_audit_stays_quiet() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(50.0, 0.0, 0.0)));
    let inv = format!(
        r#"
        "name": "union_bounds",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuB"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "union nodes_in_bounds must judge the out-of-bounds MuB entity"
    );
}

#[test]
fn union_nodes_in_bounds_green_is_not_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(1.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = format!(
        r#"
        "name": "union_bounds_ok",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuB"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "union nodes_in_bounds with live entities is not vacuous"
    );
}

#[test]
fn findings_render_the_union_not_all() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(3.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = format!(
        r#"
        "name": "rendered_union",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuB"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "rendered_union")
        .expect("a passing union rule holds a held record");
    assert_eq!(
        held.target, "MuA|MuB",
        "the held record's target labels the union"
    );
}

#[test]
fn partially_instantiated_union_is_not_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuAbsent>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(-3.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(3.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = format!(
        r#"
        "name": "alive_but_sparse_union",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuAbsent"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "a union with one matching name judged entities — it is not vacuous"
    );
}

#[test]
fn duplicate_union_names_stay_clean() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<Transform>();
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(-3.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(3.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = format!(
        r#"
        "name": "idempotent_union",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "MuA"]}}}},
        {UNION_BOUNDS}"#
    );
    let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "a duplicated name still selects a live set - not vacuous"
    );
}

#[test]
fn whitespace_union_name_rejects_cleanly() {
    let inv = format!(
        r#"
        "name": "blank_union_member",
        "rule": "nodes_in_bounds",
        "target_selector": {{"with_component_any": {{"names": ["MuA", "   "]}}}},
        {UNION_BOUNDS}"#
    );
    let s = scenario_with_invariant(&inv);
    let err = validate_scenario(&s).expect_err("a blank union member must reject");
    assert!(matches!(err, ScenarioError::Rejected(_)), "got {err:?}");
}

// ---------------------------------------------------------------------------
// component_check per-tier dedup order
// ---------------------------------------------------------------------------

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuHpBody {
    hp: f32,
}

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuShieldHp {
    hp: f32,
}

/// A component_check union where the second member's entity violates:
/// judgement must follow membership, and both authored name orders
/// must see the violation.
#[test]
fn component_check_union_second_member_violates_both_orders() {
    for names in [
        r#"{"with_component_any": {"names": ["MuHpBody", "MuShieldHp"]}}"#,
        r#"{"with_component_any": {"names": ["MuShieldHp", "MuHpBody"]}}"#,
    ] {
        let _slot = common::run_slot();
        let mut app = App::new();
        app.register_type::<MuHpBody>();
        app.register_type::<MuShieldHp>();
        app.register_type::<Transform>();
        app.world_mut()
            .spawn((MuHpBody { hp: 10.0 }, Transform::from_xyz(0.0, 0.0, 0.0)));
        app.world_mut()
            .spawn((MuShieldHp { hp: -5.0 }, Transform::from_xyz(0.0, 0.0, 0.0)));
        add_moving_background(&mut app);
        let inv = format!(
            r#"
        "name": "hp_floor_union",
        "rule": "component_check",
        "target_selector": {names},
        "path": "hp",
        "check": "gt",
        "value": 0.0"#
        );
        let report = run_scenario(&mut app, &scenario_with_invariant(&inv)).unwrap();
        assert!(
            report.status.is_game_failure(),
            "orders {names}: the second member's violating entity must be judged"
        );
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == "component_check"),
            "orders {names}: a component_check finding must exist"
        );
    }
}
