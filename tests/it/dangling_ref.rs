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
//! - T-G-9 (primary-path pin, THE discriminator): a component whose
//!   reference is visible ONLY to the map_entities/recorder path --
//!   `#[entities]` on the interesting field PLUS `#[reflect(ignore)]`
//!   clone-poisoning elsewhere, so `reflect_clone` fails and the
//!   fallback's Err-arm walk over the original ALSO misses the field
//!   (ignored fields are absent from the reflection API,
//!   bevy_reflect_derive-0.20.1 src/derive_data.rs:719-735,
//!   field_attributes.rs:46-55), while bevy_ecs_macro_logic-0.20.1
//!   src/map_entities.rs:36-44 enumerates `#[entities]` fields
//!   independent of reflect-ignore (kills: deleting the ENTIRE
//!   primary path -- the reviewer's deletion mutant -- with all
//!   fallback coverage intact, which the old 7 twins survived).
//! - T-G-10 (vacuity FIRE): a DECLARED run where some entity IS
//!   observable (a Transform spawn satisfies the generic
//!   vacuous_run/entities_observable guard, driver.rs:3666) but
//!   NOTHING is ever judged (no component with Entity fields)
//!   must fire the ORACLE's own `vacuous_invariant` naming the
//!   invariant -- never a silent pass (kills: inverting or
//!   deleting the oracle's vacuity gate; distinguishes the
//!   oracle-specific firing from the generic per-invariant guard).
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

/// The primary-path DISCRIMINATOR fixture (round-1 verdict fix):
/// the interesting reference lives in the `ghost` field, which
/// carries BOTH `#[entities]` (the ECS map_entities enumeration
/// keys on it, bevy_ecs_macro_logic-0.20.1
/// src/map_entities.rs:36-44) and `#[reflect(ignore)]` (absent
/// from the reflection API -- field_attributes.rs:46-55:
/// active_fields filters is_ignored). The reflection walk NEVER
/// sees it: the derived Struct impl iterates active fields only,
/// so neither the Ok-branch clone walk nor the not-cloneable
/// Err-arm source walk can collect it. `reflect_clone` still
/// SUCCEEDS via the field's CloneBehavior::Trait
/// (bevy_reflect_derive-0.20.1 src/derive_data.rs:750-755: the
/// clone attr bypasses the FieldNotCloneable early-return at
/// :719-735), so the oracle runs its PRIMARY path on the real
/// clone -- and the ECS-generated map_entities visits the
/// #[entities] ghost field, recording its Entity value where
/// the fallback cannot. `#[reflect(default = ...)]` supplies
/// the FromReflect fallback for the ignored field (a bare
/// `default` would need `Entity: Default`, which does not
/// exist; `phantom_ghost` below supplies the sentinel). Uniquely
/// named (the short-name collision lesson).
#[derive(Component, Reflect)]
#[reflect(Component)]
struct TwinWiredRef {
    target: Entity,
    #[entities]
    #[reflect(ignore, clone, default = "phantom_ghost")]
    ghost: Entity,
}

/// The FromReflect fallback for the ignored ghost field (see
/// TwinWiredRef): the documented uninitialized-Entity sentinel,
/// which the judge exempts anyway -- the value is only material
/// when a DynamicStruct reconstructs the component.
fn phantom_ghost() -> Entity {
    Entity::PLACEHOLDER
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
        format!(r#","invariants":[{{{invariants}}}]"#)
    };
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},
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
    app.register_type::<TwinWiredRef>();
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
    crate::golden::check(
        "dangling_ref__dangling_target_fires_with_owner_type_and_target_named",
        &report,
    );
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
    // The digest series must be byte-identical: run A FIRES (its
    // target dangles from frame 2 on — the precondition above
    // asserts it), run B cannot, and the ONLY difference between
    // the runs is the sweep itself. The sweep reads clones and
    // touches nothing, so the digests must agree frame for frame
    // even while A accumulates findings.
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
        r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},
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
        r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},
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

// ---------------------------------------------------------------------------
// T-G-9 (primary-path pin, THE discriminator): the TwinWiredRef
// fixture's only interesting reference is reachable by the
// map_entities/RECORDER path ALONE. The clone attribute makes
// reflect_clone SUCCEED (CloneBehavior::Trait,
// bevy_reflect_derive-0.20.1 src/derive_data.rs:750-755 bypasses
// the FieldNotCloneable early-return), so the oracle runs its
// primary path on the real clone — but the ghost field is
// invisible to the reflection API: ignored fields are EXCLUDED
// entirely (field_attributes.rs:46-55: active_fields filters
// is_ignored), so neither the Ok-branch clone walk nor the
// Err-arm walk over the original can collect it. The ECS
// enumeration in bevy_ecs_macro_logic-0.20.1
// src/map_entities.rs:36-44 keys on the `#[entities]` attribute,
// independent of reflect-ignore, so the recorded ENTITY VALUE
// arrives only through the primary path.
// (Round-1 verdict fix: the reviewer proved deleting the ENTIRE
// primary path passed the old 7 twins; this twin is exactly the
// discriminating case their deletion mutant lacked.)
// ---------------------------------------------------------------------------

#[test]
fn reflect_ignored_marked_field_fires_only_via_the_recorder_path() {
    let _slot = common::run_slot();
    let mut app = base_app();
    // A live target in the ordinary field; the despawned reference
    // rides the IGNORED #[entities] ghost field, which only the
    // map_entities/recorder path can observe.
    let bystander = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    let ghost = app
        .world_mut()
        .spawn((Transform::from_xyz(0.0, 0.0, 0.0), Wiggler))
        .id();
    app.world_mut().spawn((
        Transform::from_xyz(1.0, 0.0, 0.0),
        Wiggler,
        TwinWiredRef {
            target: bystander,
            ghost,
        },
    ));
    app.add_systems(Update, despawn_target_at(ghost));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "dangling_entity_ref")
        .expect("the primary path must catch the reflection-invisible marked field");
    assert!(
        v.detail.contains("TwinWiredRef"),
        "finding names the discriminator component type: {}",
        v.detail
    );
    assert!(
        v.detail.contains(&format!("{:?}", ghost)),
        "finding names the ghost (the reflection-invisible target): {}",
        v.detail
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
}

// ---------------------------------------------------------------------------
// T-G-10 (vacuity FIRE, oracle-specific): the invariant IS
// declared, SOME entity is observable (a Transform+Wiggler spawn
// satisfies the generic entities_observable guard at
// driver.rs:3666 — no generic vacuous_run fires), but NOTHING is
// ever judged: no registered game component with Entity fields
// exists, so judged_instances stays 0 and the ORACLE's own
// vacuous_invariant must fire naming the invariant. Without this
// twin, inverting the oracle's vacuity gate (judged_instances
// == 0 -> != 0, the scratch mutant) escapes every committed
// pin: the generic guard masks it whenever the world has a
// Transform.
// ---------------------------------------------------------------------------

#[test]
fn declared_but_never_judging_run_fires_the_oracles_own_vacuous_invariant() {
    let _slot = common::run_slot();
    // Deliberately NOT base_app: every game-owned reflected
    // component (Wiggler included) would count as a judged
    // instance and vacate the vacuity. Here the world is
    // observable (a Transform spawn satisfies the generic
    // entities_observable guard at driver.rs:3666 — no generic
    // vacuous_run) yet holds ZERO game-owned reflected
    // components: the dangling_entity_ref sweep judges nothing.
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariant(G_INV)).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target.contains("refs_stay_live"))
        .expect("the oracle must fire its own vacuous_invariant when nothing was judged");
    assert!(
        v.detail.contains("refs_stay_live"),
        "the vacuity finding names the invariant: {}",
        v.detail
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
}
