//! Dangling-entity-reference twins (RED-first): the
//! `dangling_entity_ref` invariant rule — a judgement-layer GATING
//! oracle detecting game-owned component fields holding `Entity`
//! values that point at despawned entities (the vanished-projectile
//! arrow class: something still holds a reference to a target that
//! no longer exists).
//!
//! RED status (litmus-first, the multi-bot precedent 33eb9bb):
//! pre-grammar, the `dangling_entity_ref` rule name itself rejects
//! at parse — `InvariantRule`'s `deny_unknown_fields`-equivalent
//! (serde's unknown-variant rejection on the snake_case enum).
//! Every twin below asserts the FEATURE outcome it will watch once
//! the grammar exists, so the RED mode is the load-rejection
//! flavor (absence-of-grammar, right-reason RED). The verbatim RED
//! modes are recorded in `.local/red-twin-record-dangling-ref.md`.
//!
//! Twin methodology (docs/reference/judgement-litmus-fixture.md),
//! each pin named with the mutation it kills:
//! - T-G-1 (litmus): a CarryingRef component (#[derive(Component,
//!   Reflect)] + #[entities] Entity field) whose target despawns
//!   mid-run MUST fire a finding naming the component TYPE, the
//!   OWNER entity and the TARGET entity (kills: never-fires oracle;
//!   unattributed findings).
//! - T-G-2 (negative): a live ref NEVER fires (kills: always-on
//!   oracle blaming every reference).
//! - T-G-3 (negative): ChildOf edges never fire — bevy's own
//!   relationship components are engine-managed, not game-owned
//!   leaks (kills: blaming the engine's hierarchy bookkeeping).
//! - T-G-4 (negative): Entity::PLACEHOLDER never fires — the
//!   documented uninitialized-Entity sentinel is not a leak
//!   (bevy_ecs-0.20.1 src/entity/mod.rs:529 `pub const
//!   PLACEHOLDER`).
//! - T-G-5 (map_entities path): a component WITH the #[entities]
//!   attribute is detected via Component::map_entities with a
//!   RECORDER EntityMapper — bevy's own CaptureMapper precedent
//!   (bevy_ecs-0.20.1 src/lib.rs:1893-1941, `map_struct_entities`)
//!   proving #[derive(Component)] generates the override with no
//!   manual impl (kills: relying on the fallback walk alone).
//! - T-G-6 (fallback path): a component WITHOUT the attribute —
//!   its Entity field is found by the recursive reflect walk
//!   (kills: attribute-only detection blind to unannotated refs;
//!   pins Option<Entity>-as-Enum traversal, bevy_reflect-0.20.1
//!   src/impls/core/option.rs:7-13).
//! - T-G-7 (periodic sweep): the referrer stands STILL while the
//!   target despawns — the target despawning is itself the
//!   observable event (kills: entry-transition-only judgment; the
//!   referrer is not entering any archetype, the WORLD changed
//!   around it).
//! - T-G-8 (zero-taint digest): the SAME scenario with the
//!   invariant declared vs absent must record a BYTE-IDENTICAL
//!   digest series — evaluating the rule never mutates game
//!   state (the sweep walks reflect clones, never the world; the
//!   bookkeeping rides OUTSIDE the world, so no resource-entity
//!   spawns, count_spawned identical, bevy_ecs-0.20.1
//!   src/world/mod.rs:3080-3092 insert_resource_by_id spawning).
//!
//! Fixture discipline: uniquely-named types (the Anchor-collision
//! lesson; the spawn_safety battery's Projectile/Beacon doctrine),
//! run_slot-gated (run_scenario holds process-global exclusive
//! capture state), beacon-wiggle-quiet (frozen_world must stay
//! silent so the only findings are the rule's own).

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::validate_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

/// The attributed referrer (primary-path fixture: the #[entities]
/// attribute makes Component::map_entities enumerate the field —
/// bevy_ecs-0.20.1 src/lib.rs:1901-1941 derives the override from
/// the attribute alone, no manual impl). Uniquely named (the
/// short-name collision lesson).
#[derive(Component, Reflect)]
#[reflect(Component)]
struct CarryingRef {
    #[entities]
    target: Entity,
}

/// The fallback-path fixture: no #[entities] attribute, so
/// Component::map_entities is the derived no-op (bevy_ecs-0.20.1
/// src/component/mod.rs:668) and only the recursive reflect walk
/// finds the field.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct UnmarkedRef {
    maybe: Option<Entity>,
}
/// The frozen_world silencer: a small per-frame change unrelated
/// to any judged reference (the spawn_safety battery's beacon
/// wiggle, made its own component here so the fixture shapes stay
/// readable).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Wiggler;

fn scenario_with_invariant(invariants: &str) -> Scenario {
    // Absent rule means the whole key is absent - an empty
    // Invariant object would be a parse error, not an absence.
    let inv = if invariants.is_empty() {
        String::new()
    } else {
        format!(r#","invariants":[{{{invariants}}}]]"#)
    };
    let json = format!(
        r#"{{"bot":{{"type":"chaos","seed":42,"passive":true}},
            "duration_s":2.0,"tps":60,"record_digest":true{inv}}}"#
    );
    serde_json::from_str(&json).expect("scenario parses")
}

fn base_app() -> App {
    let mut app = App::new();
    // TaskPoolPlugin + TransformPlugin (the spawn_safety battery's
    // precedent): propagation needs the pool, and Transform-carrying
    // fixtures need GlobalTransform propagation to settle.
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    app.register_type::<CarryingRef>();
    app.register_type::<UnmarkedRef>();
    app.register_type::<Wiggler>();
    app.register_type::<Transform>();
    // The frozen_world silencer: a ±0.01 y-wiggle every frame —
    // the world always churns a little, so the rule's findings are
    // the only findings.
    app.add_systems(
        Update,
        |mut q: Query<&mut Transform, With<Wiggler>>, mut t: Local<f32>| {
            *t += 0.05;
            for mut tr in q.iter_mut() {
                tr.translation.y = 0.01 * t.sin();
            }
        },
    );
    app
}

const G_INV: &str = r#""name": "refs_stay_live", "rule": "dangling_entity_ref""#;

/// Despawn the given entity from frame 2 on (past frame 0's
/// initial scene, giving the reference time to be observed live
/// first — the litmus's still-live-then-dangling arc).
fn despawn_target_at(frame2: Entity) -> impl Fn(Commands, Local<u64>) + Clone + 'static {
    move |mut commands: Commands, mut frame: Local<u64>| {
        *frame += 1;
        if *frame == 2 {
            commands.entity(frame2).despawn();
        }
    }
}

// ---------------------------------------------------------------------------
// T-G-1 + T-G-7 (litmus + periodic-sweep): the carrier holds a
// live ref, the target despawns mid-run, the carrier itself never
// moves and never enters any archetype — the DESPAWN is the
// observable event, and the sweep must fire on the frame after it.
// ---------------------------------------------------------------------------

#[test]
fn dangling_target_fires_with_owner_type_and_target_named() {
    let _slot = common::run_slot();
    let mut app = base_app();
    // Frame-0 scene: the target and a live carrier beside it.
    let target = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    let carrier = app
        .world_mut()
        .spawn((
            Transform::from_xyz(1.0, 0.0, 0.0),
            Wiggler,
            CarryingRef { target },
        ))
        .id();
    // The carrier stands still; the target vanishes mid-run.
    app.add_systems(Update, despawn_target_at(target));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "dangling_entity_ref")
        .expect("expected a dangling_entity_ref finding");
    // The finding must attribute: component TYPE, OWNER entity,
    // TARGET entity (the vanished-projectile class is useless
    // without attribution).
    assert!(
        v.detail.contains("CarryingRef"),
        "finding names the component type: {}",
        v.detail
    );
    assert!(
        v.detail.contains(&format!("{:?}", carrier)),
        "finding names the owner entity: {}",
        v.detail
    );
    assert!(
        v.detail.contains(&format!("{:?}", target)),
        "finding names the target entity: {}",
        v.detail
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
}

// ---------------------------------------------------------------------------
// T-G-2 (negative): the live twin — the ref stays live all run.
// ---------------------------------------------------------------------------

#[test]
fn live_reference_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let target = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        CarryingRef { target },
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "dangling_entity_ref"),
        "a live reference must never fire: {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-G-3 (negative): ChildOf edges are engine-managed — a live
// hierarchy's ChildOf fields hold real Entity values (bevy_ecs-
// 0.20.1 src/hierarchy.rs:107 `pub struct ChildOf(#[entities]
// pub Entity)`), but the engine OWNS that bookkeeping: never a
// dangling_entity_ref finding (the exclusions pin).
// ---------------------------------------------------------------------------

#[test]
fn childof_edges_never_fire() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let root = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler, ChildOf(root)));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "dangling_entity_ref"),
        "ChildOf is engine-managed hierarchy state, not a game leak: {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-G-4 (negative): Entity::PLACEHOLDER never fires — the
// documented uninitialized-Entity sentinel (bevy_ecs-0.20.1
// src/entity/mod.rs:529).
// ---------------------------------------------------------------------------

#[test]
fn placeholder_reference_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        CarryingRef {
            target: Entity::PLACEHOLDER,
        },
    ));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "dangling_entity_ref"),
        "PLACEHOLDER is the documented sentinel, not a leak: {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-G-6 (fallback path): an UNMARKED Option<Entity> field — the
// primary path sees only the derived no-op map_entities
// (component/mod.rs:668), so only the recursive reflect walk can
// find the reference (Option is an Enum with None/Some variants,
// bevy_reflect-0.20.1 src/impls/core/option.rs:7-13).
// ---------------------------------------------------------------------------

#[test]
fn unmarked_option_entity_field_fires_via_the_reflect_walk() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let target = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        UnmarkedRef {
            maybe: Some(target),
        },
    ));
    app.add_systems(Update, despawn_target_at(target));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "dangling_entity_ref")
        .expect("the fallback walk must find the unmarked ref");
    assert!(
        v.detail.contains("UnmarkedRef"),
        "finding names the unmarked component type: {}",
        v.detail
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
}

// ---------------------------------------------------------------------------
// T-G-8 (zero-taint digest): the same scenario, the invariant
// declared vs absent — BYTE-IDENTICAL digest series. The sweep
// must never mutate game state: the bookkeeping rides outside the
// world (a Resource would spawn an entity in bevy 0.20 —
// insert_resource_by_id at world/mod.rs:3080-3092 — and shift
// count_spawned; the digest's hasher feeds on it at
// src/digest.rs:109-115).
// ---------------------------------------------------------------------------

#[test]
fn declared_vs_absent_invariant_keeps_digest_byte_identical() {
    let _slot = common::run_slot();
    // Run A: invariant declared.
    let mut app = base_app();
    let target = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        CarryingRef { target },
    ));
    app.add_systems(Update, despawn_target_at(target));
    let declared = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    assert!(
        declared
            .violations
            .iter()
            .any(|v| v.rule == "dangling_entity_ref"),
        "precondition: the declared run actually fires"
    );
    // Run B: same fixture, invariant absent.
    let mut app = base_app();
    let target = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        CarryingRef { target },
    ));
    app.add_systems(Update, despawn_target_at(target));
    let absent = run_scenario(&mut app, &scenario_with_invariant("")).unwrap();
    // The digest series must be byte-identical: evaluating the
    // rule (which fires in run A — the carrier's target is still
    // live here, so it does NOT fire, isolating pure evaluation
    // taint) touches nothing in the world.
    let a: Vec<(u64, u64)> = declared
        .state_digest
        .iter()
        .map(|d| (d.frame, d.hash))
        .collect();
    let b: Vec<(u64, u64)> = absent
        .state_digest
        .iter()
        .map(|d| (d.frame, d.hash))
        .collect();
    assert_eq!(
        a, b,
        "evaluation must be zero-taint: digest series diverged"
    );
}

// ---------------------------------------------------------------------------
// T-G-9 (grammar guards): the rule's minimal authoring surface.
// `dangling_entity_ref` takes NO knobs — name-and-rule only. Any
// foreign field must reject at load (the reserved-field doctrine).
// ---------------------------------------------------------------------------

#[test]
fn grammar_guards_reject_foreign_fields() {
    // (a) parse-time: the rule name itself must exist (RED today:
    // unknown-variant rejection; the GREEN grammar parses it).
    validate_scenario(&scenario_with_invariant(G_INV))
        .expect("name-only dangling_entity_ref validates");
    // (b) load-time: foreign fields reject — window_s is the
    // soak-family knob this rule has no use for (entries are not
    // episodes; a dangling ref is a state bug the moment it
    // exists).
    let json = format!(
        r#"{{"bot":{{"type":"chaos","seed":42,"passive":true}},
            "duration_s":2.0,"tps":60,
            "invariants":[{{{G_INV}, "window_s": 1.0}}]}}"#
    );
    let s: Scenario = serde_json::from_str(&json).expect("parses");
    match validate_scenario(&s) {
        Err(bevy_playtest::scenario::ScenarioError::Rejected(msg)) => assert!(
            msg.contains("window_s"),
            "foreign-field rejection names the field: {msg}"
        ),
        other => panic!("expected Rejected for window_s on dangling_entity_ref, got {other:?}"),
    }
    // (c) a second foreign field: the value/path/check predicate
    // triple belongs to component_check/resource_check.
    let json = format!(
        r#"{{"bot":{{"type":"chaos","seed":42,"passive":true}},
            "duration_s":2.0,"tps":60,
            "invariants":[{{{G_INV}, "check": "lt"}}]}}"#
    );
    let s: Scenario = serde_json::from_str(&json).expect("parses");
    match validate_scenario(&s) {
        Err(bevy_playtest::scenario::ScenarioError::Rejected(msg)) => assert!(
            msg.contains("check"),
            "foreign-field rejection names the field: {msg}"
        ),
        other => panic!("expected Rejected for check on dangling_entity_ref, got {other:?}"),
    }
}
