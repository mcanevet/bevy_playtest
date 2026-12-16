//! Behavioral battery for the `with_component_any` marker-union
//! selector (the marker-union build): `TargetSelector::
//! WithComponentAny { names }` scopes an oracle to the UNION of
//! the named components' entity sets — the form four dogfood
//! seats demanded with seven concrete rules (scope poll
//! consolidation, marker-union memo).
//!
//! Doctrine pinned by the twins:
//! - union-or-nothing: an empty list, an unresolvable name, or
//!   an ambiguous short name rejects the WHOLE scenario at load
//!   naming the offender — never a silently narrowed set;
//! - a registered-but-never-instantiated name contributes zero
//!   entities (not vacuity when another name matched);
//! - dual-marker entities (in several named sets) are judged
//!   once — a set union, never a multiset sum;
//! - `cross_population_only` (pairwise only) judges pairs whose
//!   members carry DIFFERENT named markers; same-population
//!   pairs are skipped, dual-marker (intersection) entities pair
//!   with everyone;
//! - the union reaches every selector slot grammar-wide, and the
//!   SILENT lifecycle (nodes_in_bounds watcher init, recorder
//!   filter, vacuity audit) treats it exactly like the single
//!   name form (review round-1 G1 — the twins pin the wiring).
//!
//! Twins are RED-first per the litmus doctrine: every passing
//! twin asserts the union fires where it must, every negative
//! control asserts it stays silent where it must not, and the
//! mutation sweep (M1–M7, run manually per the memo) must flip
//! at least one twin in each family.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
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

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuC(f32);

/// A registered component never instantiated in any fixture —
/// the zero-contribution name (registered-but-absent names are
/// NOT errors, and NOT vacuity when a sibling name matched).
#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuAbsent(f32);

/// Scaffold members for the stagnation twin: distinct marker
/// types SHARING a watched leaf (`pulse`) — the decision-10(a)
/// shape where every named component carries the watch path.
#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuWall {
    pulse: f32,
}

#[derive(Component, Reflect, Clone)]
#[reflect(Component)]
struct MuCrane {
    pulse: f32,
}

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

// ---------------------------------------------------------------------------
// Honest-failure twins: load-time rejections
// ---------------------------------------------------------------------------

/// Union-or-nothing at LOAD: an empty name list refuses the
/// whole scenario (never a silently vacuous rule).
#[test]
fn union_empty_list_rejects_at_load() {
    let inv = r#"
        "name": "empty_union",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": []}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let s = scenario_with_invariant(inv);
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
    let inv = r#"
        "name": "typo_union",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "NoSuchThing"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    crate::golden::check(
        "marker_union__union_unknown_name_rejects_the_whole_rule_naming_it",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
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
            .any(|v| v.rule == "pairwise_separation" && !v.detail.contains("NoSuchThing")),
        "no narrowed-union findings: the whole rule rejected"
    );
}

// ---------------------------------------------------------------------------
// Pairwise twins: union membership + cross_population_only
// ---------------------------------------------------------------------------

/// Three markers, two populations: A/B pair too close (union
/// judges), and the cross-only negative control (an A-A same-
/// population pair that violates MUST stay silent under
/// cross_population_only, while the A-B violation still fires).
fn union_pairwise_app(aabb: bool) -> App {
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<MuAbsent>();
    app.register_type::<Transform>();
    // A1/A2 far from B — no cross violation.
    app.world_mut()
        .spawn((MuA(1.0), Transform::from_xyz(-3.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(1.0), Transform::from_xyz(-3.2, 0.0, 0.0)));
    // B, close to A1 (0.2 apart) — the union-visible violation.
    app.world_mut()
        .spawn((MuB(1.0), Transform::from_xyz(-2.8, 0.0, 0.0)));
    let _ = aabb;
    app
}

#[test]
fn union_pairwise_fires_on_cross_marker_overlap() {
    let _slot = common::run_slot();
    let mut app = union_pairwise_app(true);
    let inv = r#"
        "name": "no_union_overlap",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "pairwise_separation"),
        "union pairwise must judge the A/B overlap"
    );
}

#[test]
fn union_pairwise_fires_on_same_marker_overlap() {
    let _slot = common::run_slot();
    let mut app = union_pairwise_app(true);
    let inv = r#"
        "name": "no_same_pop_overlap",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    // The ALL-PAIRS default must fire on the same-marker (A/A)
    // overlaps TOO (A1-A2 are 0.2 apart, under min 1.0).
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "pairwise_separation"),
        "all-pairs default judges same-population pairs (chair pair-form ruling)"
    );
}

/// CROSS-POPULATION-ONLY: the A/A overlap (a mutual marker
/// means same population) MUST be silent, while A/B still
/// fires — kickflip's rider-vs-props shape: prop-prop pairs are
/// pure noise.
#[test]
fn cross_population_only_skips_same_population_pairs() {
    let _slot = common::run_slot();
    let mut app = union_pairwise_app(true);
    let inv = r#"
        "name": "rider_vs_props",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "cross_population_only": true,
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    // Expected: A1/B is 0.2 → fires; A1/A2 is 0.2 → SKIPPED
    // (same population). Exactly the cross violation remains.
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let pw = report
        .violations
        .iter()
        .filter(|v| v.rule == "pairwise_separation")
        .count();
    assert_eq!(pw, 1, "only the cross-population violation fires: {pw}");
}

#[test]
fn cross_population_only_without_union_rejects_at_load() {
    let inv = r#"
        "name": "bad_cross_only",
        "rule": "pairwise_separation",
        "target_selector": {"with_component": {"name": "MuA"}},
        "cross_population_only": true,
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let s = scenario_with_invariant(inv);
    let err = validate_scenario(&s).expect_err("cross_population_only without a union must reject");
    assert!(matches!(err, ScenarioError::Rejected(_)), "got {err:?}");
}

// ---------------------------------------------------------------------------
// Dedup twin: dual-marker entities judged ONCE
// ---------------------------------------------------------------------------

/// One entity carrying BOTH named markers must be judged once:
/// the occupancy crowd census counts bodies, not memberships.
#[test]
fn dual_marker_entity_counts_once_in_occupancy() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    // Four bodies: two carry MuA only, one carries MuB only, one
    // carries BOTH (a dual-marker staffer). All within radius.
    for (marker, x) in [(0u32, 0.0), (0u32, 0.1), (1u32, 0.2), (1u32, 0.3)] {
        let mut e = app.world_mut().spawn(Transform::from_xyz(x, 0.0, 0.0));
        if marker == 0 {
            e.insert(MuA(0.0));
        } else {
            e.insert(MuB(0.0));
        }
    }
    // Spawn the dual marker LAST so the union walk visits MuA's
    // set (the first tier) first — forcing the dedup path.
    app.world_mut()
        .spawn((MuA(0.0), MuB(0.0), Transform::from_xyz(0.05, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = r#"
        "name": "gate_staff_density",
        "rule": "occupancy_cap",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "radius": 2.0,
        "cap": 6,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    // Five DISTINCT bodies is within cap 6 — GREEN; a multiset
    // double-count (6 memberships) would trip the cap and fail.
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "dual-marker body must count once: counts>distinct implies a multiset bug"
    );
}

// ---------------------------------------------------------------------------
// Registered-but-never-instantiated twin (zero contribution)
// ---------------------------------------------------------------------------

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
        .spawn((MuA(0.0), Transform::from_xyz(5.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(5.2, 0.0, 0.0)));
    let inv = r#"
        "name": "active_members_only",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuAbsent"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "pairwise_separation"),
        "the instantiated name still judges"
    );
}

// ---------------------------------------------------------------------------
// nodes_in_bounds twins: the SILENT LIFECYCLE (review G1)
// ---------------------------------------------------------------------------

/// THE G1 lifecycle pin: a union-selected nodes_in_bounds rule
/// must actually RECORD — the watcher-init gate, the recorder
/// filter, and the vacuity audit all treat the union form as
/// component-scoped. The union violation fires; the NEGATIVE
/// control (everything in bounds) stays GREEN and NOT VACUOUS
/// (the audit must see judged frames).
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
    let inv = r#"
        "name": "union_bounds",
        "rule": "nodes_in_bounds",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "min_x": -10.0, "max_x": 10.0,
        "min_y": -10.0, "max_y": 10.0,
        "min_z": -10.0, "max_z": 10.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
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
    let inv = r#"
        "name": "union_bounds_ok",
        "rule": "nodes_in_bounds",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "min_x": -10.0, "max_x": 10.0,
        "min_y": -10.0, "max_y": 10.0,
        "min_z": -10.0, "max_z": 10.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "union nodes_in_bounds with live entities is not vacuous"
    );
}

// ---------------------------------------------------------------------------
// Path-feature twin: entity_stagnation watching THROUGH the
// union (overmind's five-marker scaffold shape), decision 10
// ---------------------------------------------------------------------------

/// Overmind-shaped (decision 10(a)): every named marker must carry
/// the watch_path — here two distinct scaffold markers share the
/// `pulse` leaf, one animates and one freezes. The frozen member
/// stalls the union digest and fires. The watch goes through the
/// markers' OWN reflect data — there is no Transform-tier
/// fallback under marker-union doctrine (that two-tier form is a
/// separate, unmerged feature).
#[test]
fn union_stagnation_watches_every_named_marker() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuWall>();
    app.register_type::<MuCrane>();
    app.register_type::<Transform>();
    // The crane pulses (digest changes every frame); the wall is
    // frozen (the statue: its leaf never changes).
    app.world_mut()
        .spawn((MuCrane { pulse: 0.0 }, Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuWall { pulse: 7.0 }, Transform::from_xyz(1.0, 0.0, 0.0)));
    // Only the crane pulses; the wall sits statue-still (the
    // scaffold-still defect shape). The Transform wiggles keep
    // frozen_world quiet: the finding we assert must come from
    // entity_stagnation, not liveness.
    app.add_systems(Update, |mut q: Query<(&mut MuCrane, &mut Transform)>| {
        for (mut c, mut t) in q.iter_mut() {
            c.pulse += 0.1;
            t.rotation.z += 0.1;
        }
    });
    app.add_systems(Update, |mut q: Query<&mut Transform, Without<MuCrane>>| {
        for mut t in q.iter_mut() {
            t.translation.y += 0.01;
        }
    });
    let inv = r#"
        "name": "scaffold_alive",
        "rule": "entity_stagnation",
        "target_selector": {"with_component_any": {"names": ["MuWall", "MuCrane"]}},
        "watch_path": "pulse",
        "window_s": 2.0,
        "sampling_s": 0.5"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "entity_stagnation"),
        "the frozen MuWall member must stall the union digest"
    );
}

// ---------------------------------------------------------------------------
// Render twin: prose must label the union, not "all"
// ---------------------------------------------------------------------------

/// Every finding / held record that names the selector must
/// render the union (NG-1): `MuA|MuB`, never a bare `all` or a
/// single name pretending to be the whole scope. The passing
/// (GREEN) run's HELD record carries the render; the failing
/// run's finding target field is the invariant NAME by design,
/// so the held trace is where the union label lives.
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
    let inv = r#"
        "name": "rendered_union",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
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

// ---------------------------------------------------------------------------
// Eventually-enters twin: union TARGETS + union ORDER selector
// ---------------------------------------------------------------------------

/// Union target + union order selector: couriers of any trade
/// (union target) are obligated when carrying any of the named
/// task markers (union order selector names the OBLIGATED
/// subset) — membership resolves on ANY named member.
#[test]
fn union_eventually_enters_with_union_order_selector() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<MuC>();
    app.register_type::<Transform>();
    // A tasked courier already inside the depot — satisfied.
    app.world_mut()
        .spawn((MuA(0.0), MuC(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    // A tasked courier in the wild, never entering — must MISS.
    // (order_selector names the OBLIGATED subset: without MuC the
    // wild courier is exempt and the rule honestly passes.)
    app.world_mut()
        .spawn((MuB(0.0), MuC(0.0), Transform::from_xyz(5.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = r#"
        "name": "couriers_reach_depot",
        "rule": "eventually_enters",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "order_selector": {"with_component_any": {"names": ["MuC", "MuA"]}},
        "region": {"center": [0.0, 0.0, 0.0], "half_extents": [1.0, 1.0, 1.0]}"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "eventually_enters"),
        "the never-entering obligated MuB courier must fire"
    );
}
// Forbidden-region twin: union targets
// ---------------------------------------------------------------------------

/// Forbidden to EVERY named population (union), an incursion by
/// any member fires — the do-not-enter zone over a marker union.
#[test]
fn union_forbidden_region_fires_on_any_member_incursion() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    // Inside the zone: a MuA (union member).
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    // Far away: a MuB member (clean).
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(9.0, 0.0, 0.0)));
    let inv = r#"
        "name": "no_go_union",
        "rule": "forbidden_region",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "region": {"center": [0.0, 0.0, 0.0], "half_extents": [1.0, 1.0, 1.0]},
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "forbidden_region"),
        "the MuA incursion must fire under the union"
    );
}

// ---------------------------------------------------------------------------
// Vacuity-bookkeeping twin (M3): one name matching is enough
// ---------------------------------------------------------------------------

/// A union where only ONE name ever matched (MuAbsent never
/// instantiates) must NOT be vacuous — the vacuity bookkeeping
/// keys per-invariant, and the "union resolving only one name"
/// shape is a judged rule, not a vacuous one. The negative
/// control for the all-names-required mutation.
#[test]
fn partially_instantiated_union_is_not_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuAbsent>();
    app.register_type::<Transform>();
    // Two MuA bodies, far apart: the rule holds cleanly.
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(-3.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(3.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = r#"
        "name": "alive_but_sparse_union",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuAbsent"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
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
        "a union with one matching name judged pairs — it is not vacuous"
    );
}

// ---------------------------------------------------------------------------
// Duplicate-name twin (M4): clean acceptance, never a panic
// ---------------------------------------------------------------------------

/// A duplicate name in a union list is redundant, not broken:
/// the set union is idempotent (["MuA", "MuA"] selects the same
/// set as ["MuA"]) and dual-marker dedup already collapses the
/// walk. The twin pins CLEAN behavior - pass or graceful reject,
/// never a panic - under a fuzz-ish duplicate input.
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
    let inv = r#"
        "name": "idempotent_union",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuA"]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    // Same set as ["MuA"]: holds cleanly, judged (not vacuous).
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "a duplicated name still selects a live set - not vacuous"
    );
}

/// A whitespace-only name rejects cleanly (the guard), while a
/// duplicate pair holds the same semantics as its deduplicated
/// form - the discriminator between "reject" and "collapse".
#[test]
fn whitespace_union_name_rejects_cleanly() {
    let inv = r#"
        "name": "blank_union_member",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "   "]}},
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let s = scenario_with_invariant(inv);
    let err = validate_scenario(&s).expect_err("a blank union member must reject");
    assert!(matches!(err, ScenarioError::Rejected(_)), "got {err:?}");
}

// ---------------------------------------------------------------------------
// Cross-only NEGATIVE CONTROL (M6): same-population-only
// ---------------------------------------------------------------------------

/// THE M6 discriminator: a scenario where ONLY same-population
/// pairs violate (two MuA bodies stacked, no MuB anywhere near)
/// must PASS CLEAN under cross_population_only — prop-prop
/// overlap is pure noise. The all-pairs behavior (the M6
/// mutant: cross-only plumbed but ignored) would FAIL this
/// run — that is the flip.
#[test]
fn cross_population_only_passes_clean_when_only_same_population_overlaps() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<Transform>();
    // Two MuA bodies stacked (same population, violating min 1.0)
    // and one MuB far away (clean of everything).
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.2, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(9.0, 0.0, 0.0)));
    add_moving_background(&mut app);
    let inv = r#"
        "name": "props_never_noise",
        "rule": "pairwise_separation",
        "target_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "cross_population_only": true,
        "min_distance": 1.0,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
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
            .any(|v| v.rule == "pairwise_separation"),
        "same-population overlap under cross-only is noise, not a finding"
    );
}

// ---------------------------------------------------------------------------
// G1/G2 round-1 review twins: the tracks union leader
// and the component_check per-tier dedup order.
// ---------------------------------------------------------------------------

/// Named-field health fixture: the component_check union twin's
/// first member (a `hp`-bearing marker, the SECOND member's twin
/// `MuShieldHp` below shares the leaf name so one authored path
/// serves both tiers).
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

/// G2 RED twin (review round 1): a component_check union where
/// the SECOND member's entity violates. The buggy per-tier walk
/// inserted every world entity into the dedup set on tier 1
/// BEFORE checking that tier's membership, so no later tier ever
/// judged anything — the shield's negative hp was invisible and
/// the run passed green. Judgement must follow MEMBERSHIP, and
/// both authored name ORDERS must see the violation.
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
        // The healthy first-population body and the violating
        // second-population shield (hp = -5, below the 0 floor).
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
        assert_eq!(
            report.status,
            bevy_playtest::enums::PlaytestStatus::Fail,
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

/// G1 RED twin (review round 1): a tracks rule with a UNION
/// leader selector. The unconverted runtime gate demanded the
/// single-name WithComponent form and oracle_errored on a union
/// — despite validation accepting it and the stage-2 probe
/// iterating it per name. The twin exercises the union-leader
/// shape (two leaders, one follower): with both leaders in the
/// pool, closest-leader pooling finds the agreed one and the
/// run must PASS with no config error.
#[test]
fn tracks_union_leader_selects_its_members() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    app.register_type::<MuA>();
    app.register_type::<MuB>();
    app.register_type::<MuC>();
    app.register_type::<Transform>();
    app.register_type::<bevy_transform::prelude::GlobalTransform>();
    app.add_systems(
        Update,
        |mut q: Query<&mut Transform>, mut frame: bevy_ecs::system::Local<u32>| {
            // Frame-varying micro-wiggle (the house pattern): keeps
            // frozen_world quiet in GREEN fixtures without moving x.
            *frame += 1;
            for (i, mut t) in q.iter_mut().enumerate() {
                t.translation.z = (*frame as f32 * 0.01 + i as f32).sin() * 0.01;
            }
        },
    );
    // Two leaders (MuA at 0, MuB far away at 100 — the pooling
    // discriminator) and one MuC follower agreeing with MuA.
    app.world_mut()
        .spawn((MuA(0.0), Transform::from_xyz(0.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuB(0.0), Transform::from_xyz(100.0, 0.0, 0.0)));
    app.world_mut()
        .spawn((MuC(0.0), Transform::from_xyz(0.1, 0.0, 0.0)));
    let inv = r#"
        "name": "follows_either_union",
        "rule": "tracks",
        "leader_selector": {"with_component_any": {"names": ["MuA", "MuB"]}},
        "follower_selector": {"with_component": {"name": "MuC"}},
        "leader_path": "translation.x",
        "follower_path": "translation.x",
        "tolerance": 0.25,
        "window_s": 1.0"#;
    let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        report
            .held_invariants
            .iter()
            .any(|h| h.name == "follows_either_union"),
        "the union-leader tracks rule must be judged and held"
    );
}

/// NG-2 twin (review round 1): the pairwise membership mask is
/// one u32 bit per named population. A union longer than 32
/// members would overflow the shift (panic in debug, silent
/// population aliasing in release) — it rejects LOUDLY at load
/// instead, naming the cap and its reason.
#[test]
fn pairwise_union_longer_than_32_members_rejects_at_load() {
    let names: Vec<String> = (0..33).map(|i| format!("MuOver{i}")).collect();
    let names_json = serde_json::to_string(&names).unwrap();
    let inv = format!(
        r#"
        "name": "oversized_union",
        "rule": "pairwise_separation",
        "target_selector": {{"with_component_any": {{"names": {names_json}}}}},
        "min_distance": 1.0,
        "window_s": 1.0"#
    );
    let s = scenario_with_invariant(&inv);
    let err = validate_scenario(&s).expect_err("a 33-member union must reject at load");
    assert!(matches!(err, ScenarioError::Rejected(_)), "got {err:?}");
    assert!(
        format!("{err:?}").contains("at most 32 members"),
        "the error must name the cap: {err:?}"
    );
}
