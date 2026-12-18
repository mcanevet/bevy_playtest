//! Behavioral battery for `pairwise_separation` under
//! `spatial_frame: "global"`: the composed-space tier (v0.27
//! lane-1 first build; roundtable §33).
//!
//! THE GAP this tier closes: `pairwise_separation` reads local
//! `Transform`s, so parented bodies are judged in their parents'
//! frames — world-space coincidence (two cabins riding different
//! parents into the same world spot) is invisible, and the
//! reciprocal hole reads coincident locals as a violation when the
//! parents pose the children worlds apart. The `global` frame
//! reads `GlobalTransform.translation()` instead.
//!
//! DoD (roundtable-co-signed): mutation-RED discrimination + absent-
//! case disclosure. Test 1 is the RED twin (defect-twin blind),
//! tests 3-4 prove discrimination BOTH directions (the tier
//! steers, not decorates), tests 6-7 are the disclosure half.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::scenario::validate_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::{Transform, TransformPlugin};

/// Marker component acting as the pairwise selector (same doctrine
/// as the local-frame suite's `Enemy`; unique name so short-path
/// resolution stays unambiguous across the single test binary).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct PwCabin;

/// A decoy mover: keeps genuine Transform churn going while the
/// stacked pair is static by design. The world stays observably
/// alive (frozen_world quiet) so the ONLY finding is the pairwise
/// one — the incident shape is "alive game, stacked bodies", not
/// a soft-lock (a different bug).
#[derive(Component, Default)]
struct PwDecoy;

/// Parents converge ADDITIVELY toward DISTINCT landing spots
/// (+0.3 and -0.2 — 0.5 apart) and STOP there: the children (at
/// local +2.0 and +2.5 — same side, 0.5 apart locally, never
/// moving) land at the SAME world spot (childA at +2.3, childB at
/// +2.3), a sustained world-space stack that soaks past `window_s`.
/// (Locals stay 0.5 apart the whole run — exactly at the floor,
/// approach is not violation — so the DEFAULT local frame stays
/// green; that is the discrimination half. A multiplicative
/// decay would fly the children THROUGH each other and the soak
/// correctly discards the fly-by.)
fn converge_parents(mut q: Query<(Entity, &mut Transform), Without<PwCabin>>) {
    let step = 0.05;
    for (e, mut t) in q.iter_mut() {
        // Distinct landing spots, keyed by spawn side: the parents
        // MUST NOT merge to one point (that collapses the children
        // into the fly-by shape). Early-out once landed: writing
        // the identical value back every frame would phantom-write
        // (Changed<Transform> fires on assignment even when the
        // value is bit-identical — the frozen_world oracle's exact
        // doctrine).
        let target = if e.index().index() % 2 == 0 {
            0.3
        } else {
            -0.2
        };
        if (target - t.translation.x).abs() <= step {
            continue;
        }
        t.translation.x += (target - t.translation.x).signum() * step;
    }
}

/// Control: parents drift APART, so world distance only grows and
/// the world keeps changing (frozen_world stays quiet too).
fn diverge_parents(mut q: Query<(Entity, &mut Transform), Without<PwCabin>>) {
    let step = 0.05;
    for (e, mut t) in q.iter_mut() {
        let dir = if e.index().index() % 2 == 0 {
            1.0
        } else {
            -1.0
        };
        t.translation.x += dir * step;
    }
}

/// Decoy churn for the convergence fixture: the stacked pair is
/// static once converged, so this keeps the world observably
/// alive. Runs every frame, changing values genuinely.
fn decoy_churn(mut q: Query<&mut Transform, With<PwDecoy>>) {
    for mut t in q.iter_mut() {
        t.translation.x += 0.01;
    }
}

fn scenario_with_invariant(inv: &str) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

const GLOBAL_INV: &str = r#"
    "name": "no_world_space_stacking",
    "rule": "pairwise_separation",
    "target_selector": {"with_component": {"name": "PwCabin"}},
    "min_distance": 0.5,
    "window_s": 1.0,
    "spatial_frame": "global""#;

/// Two cabins parented to two parents. Locals: (+2.0, 0, 0) and
/// (+2.5, 0, 0) — 0.5 apart locally (exactly at the floor, never
/// moving), so the DEFAULT local frame stays green. Parent origins
/// start at (+3.0, 0, 0) and (-3.0, 0, 0): the CABINS therefore
/// start at world x = +5.0 and -0.5 (5.5 apart, clean) and the
/// converging parents land them both at world x = +2.3 — coincident,
/// sustained well past the soak.
type ParentMover = fn(Query<(Entity, &mut Transform), Without<PwCabin>>);

fn parented_cabins_app(movement: ParentMover) -> App {
    let mut app = App::new();
    // TransformPlugin: propagation is what composes the children's
    // GlobalTransforms from the moving parents (the DTC suite's
    // base_app precedent: TaskPoolPlugin for parallel queries).
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<PwCabin>();
    app.register_type::<Transform>();
    app.add_systems(Update, (movement, decoy_churn));

    let parent_a = app
        .world_mut()
        .spawn(Transform::from_xyz(3.0, 0.0, 0.0))
        .id();
    let parent_b = app
        .world_mut()
        .spawn(Transform::from_xyz(-3.0, 0.0, 0.0))
        .id();
    // Same-side locals (+2.0 / +2.5): 0.5 apart locally (green
    // under the default local floor — approach to exactly 0.5 is
    // NOT a violation), landing coincident in world space.
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(2.0, 0.0, 0.0),
        ChildOf(parent_a),
    ));
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(2.5, 0.0, 0.0),
        ChildOf(parent_b),
    ));
    // The decoy mover: churn far from the action.
    app.world_mut()
        .spawn((PwDecoy, Transform::from_xyz(100.0, 0.0, 0.0)));
    app
}

// ---------------------------------------------------------------------------
// The composed-space shape (RED twin, defect-blind pre-fix)
// ---------------------------------------------------------------------------

/// THE incident shape, camelback's recipe: parented cabins converge
/// in WORLD space while their locals never move. Under
/// `spatial_frame: "global"` the episode soaks and one finding
/// names the pair. Pre-fix this is the gap: the field does not
/// exist, and the local-frame rule stays green over a demonstrably
/// stacking world.
#[test]
fn parented_world_overlap_fails_under_global() {
    let _slot = common::run_slot();
    let mut app = parented_cabins_app(converge_parents);
    let report = run_scenario(&mut app, &scenario_with_invariant(GLOBAL_INV)).unwrap();
    crate::golden::check(
        "pairwise_global_frame__parented_world_overlap_fails_under_global",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "pairwise_separation")
        .expect("global frame must fire on composed-space overlap");
    let meta = v.meta.as_ref().expect("episode finding carries _meta");
    let pw = meta
        .pairwise_episode
        .as_ref()
        .expect("_meta carries the pairwise episode block");
    assert_eq!(pw.sampled_pairs, 1, "one distinct pair in the roster");
    assert!(
        pw.roster[0].worst_distance <= 0.1,
        "worst distance: {}",
        pw.roster[0].worst_distance
    );
}

/// Clean twin: parents diverge, world distance only grows — no
/// collateral firing from the global tier on a healthy scene.
#[test]
fn diverging_parents_pass_under_global() {
    let _slot = common::run_slot();
    let mut app = parented_cabins_app(diverge_parents);
    let report = run_scenario(&mut app, &scenario_with_invariant(GLOBAL_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "pairwise_separation"));
}

// ---------------------------------------------------------------------------
// Discrimination, both directions (the tier steers, not decorates)
// ---------------------------------------------------------------------------

/// The reciprocal hole: locals COINCIDENT (both children at their
/// parent's origin), but the parents pose them 10.0 apart in world.
/// Under `global` this passes (worlds apart — correct); the tier
/// must not import local-frame judgment here.
#[test]
fn coincident_locals_worlds_apart_pass_under_global() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<PwCabin>();
    app.register_type::<Transform>();
    app.add_systems(Update, (diverge_parents, decoy_churn));

    let parent_a = app
        .world_mut()
        .spawn(Transform::from_xyz(5.0, 0.0, 0.0))
        .id();
    let parent_b = app
        .world_mut()
        .spawn(Transform::from_xyz(-5.0, 0.0, 0.0))
        .id();
    // Locals identical (origin): a local-frame rule would flag the
    // pair as coincident every frame; world puts them 10.0 apart.
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(0.0, 0.0, 0.0),
        ChildOf(parent_a),
    ));
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(0.0, 0.0, 0.0),
        ChildOf(parent_b),
    ));
    app.world_mut()
        .spawn((PwDecoy, Transform::from_xyz(100.0, 0.0, 0.0)));

    let report = run_scenario(&mut app, &scenario_with_invariant(GLOBAL_INV)).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "pairwise_separation"));
}

/// The same scene under DEFAULT (local) frame: the identical locals
/// ARE a sustained local violation, so the default rule fires — the
/// discrimination twin proving the two tiers judge different spaces.
/// One shape, both directions: global passes what local flags, and
/// (test 1) global flags what local passes.
#[test]
fn coincident_locals_still_fail_under_default_local() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<PwCabin>();
    app.register_type::<Transform>();
    app.add_systems(Update, (diverge_parents, decoy_churn));

    let parent_a = app
        .world_mut()
        .spawn(Transform::from_xyz(5.0, 0.0, 0.0))
        .id();
    let parent_b = app
        .world_mut()
        .spawn(Transform::from_xyz(-5.0, 0.0, 0.0))
        .id();
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(0.0, 0.0, 0.0),
        ChildOf(parent_a),
    ));
    app.world_mut().spawn((
        PwCabin,
        Transform::from_xyz(0.0, 0.0, 0.0),
        ChildOf(parent_b),
    ));
    app.world_mut()
        .spawn((PwDecoy, Transform::from_xyz(100.0, 0.0, 0.0)));

    // Same invariant MINUS the frame field: the default local read.
    let scen = scenario_with_invariant(
        r#"
    "name": "no_local_stacking",
    "rule": "pairwise_separation",
    "target_selector": {"with_component": {"name": "PwCabin"}},
    "min_distance": 0.5,
    "window_s": 1.0"#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "pairwise_separation"));
}

// ---------------------------------------------------------------------------
// Back-compat: the default is byte-for-byte local
// ---------------------------------------------------------------------------

/// The additive-safety witness (onze's migration-free guarantee):
/// a FLAT (unparented) scene behaves identically under explicit
/// `global` and under the default — both clean on a healthy spread,
/// and the whole existing local suite must stay green untouched.
#[test]
fn unparented_scene_identical_under_global_and_default() {
    let _slot = common::run_slot();
    fn flat_app() -> App {
        let mut app = App::new();
        // TransformPlugin: without propagation a GlobalTransform-
        // reading rule would judge identity-zeros — the global tier
        // measures the COMPOSED state, which a bare App never
        // composes (a real finding, correctly).
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), TransformPlugin));
        app.register_type::<PwCabin>();
        app.register_type::<Transform>();
        app.add_systems(Update, |mut q: Query<&mut Transform, With<PwCabin>>| {
            for mut t in q.iter_mut() {
                // Drift apart: always-clean for both frames.
                t.translation.x += 0.05;
            }
        });
        app.world_mut()
            .spawn((PwCabin, Transform::from_xyz(0.0, 0.0, 0.5)));
        app.world_mut()
            .spawn((PwCabin, Transform::from_xyz(0.0, 0.0, -0.5)));
        app
    }
    for inv in [
        GLOBAL_INV,
        r#"
    "name": "no_local_stacking",
    "rule": "pairwise_separation",
    "target_selector": {"with_component": {"name": "PwCabin"}},
    "min_distance": 0.5,
    "window_s": 1.0"#,
    ] {
        let mut app = flat_app();
        let report = run_scenario(&mut app, &scenario_with_invariant(inv)).unwrap();
        assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
        assert!(!report
            .violations
            .iter()
            .any(|v| v.rule == "pairwise_separation"));
    }
}

// ---------------------------------------------------------------------------
// Absent-case disclosure (DoD half two)
// ---------------------------------------------------------------------------

/// Vacuity twin: a global-frame selector that never matches two
/// entities reports `vacuous_invariant` — never a silent pass.
#[test]
fn never_spawned_selector_is_vacuous_under_global() {
    let _slot = common::run_slot();
    #[derive(Component, Reflect, Default)]
    #[reflect(Component)]
    struct PwUnspawnedGlobal;

    let mut app = App::new();
    app.register_type::<PwUnspawnedGlobal>();
    app.register_type::<Transform>();
    // Observable world (so vacuous_RUN does not fire): one plain
    // Transform entity moves.
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.01;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));

    let scen = scenario_with_invariant(
        r#"
    "name": "ghost_pair_global",
    "rule": "pairwise_separation",
    "target_selector": {"with_component": {"name": "PwUnspawnedGlobal"}},
    "min_distance": 0.5,
    "window_s": 1.0,
    "spatial_frame": "global""#,
    );
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "ghost_pair_global")
        .expect("vacuous_invariant names the ghost-pair invariant");
    assert!(v.detail.contains("never had a pair"), "{}", v.detail);
}

/// Parsed-but-never-read knob doctrine: `spatial_frame` on any rule
/// OTHER than pairwise_separation rejects at load — the author
/// writes a knob, no rule ever reads it.
#[test]
fn spatial_frame_rejects_on_other_rules() {
    let _slot = common::run_slot();
    let s: Scenario = scenario_with_invariant(
        r#"
    "name": "misplaced_frame",
    "rule": "growing_since",
    "target_selector": {"with_component": {"name": "PwCabin"}},
    "min_distance": 0.5,
    "window_s": 1.0,
    "spatial_frame": "global""#,
    );
    // serde accepts the field (it is Invariant grammar); the
    // guaranteed rejecting layer is validate_scenario.
    let err = validate_scenario(&s).expect_err("spatial_frame on growing_since must reject");
    let msg = format!("{err}");
    assert!(
        msg.contains("spatial_frame"),
        "rejection names the foreign field: {msg}"
    );
    assert!(
        msg.contains("growing_since") || msg.contains("not supported"),
        "rejection names the rule and doctrine: {msg}"
    );
}
