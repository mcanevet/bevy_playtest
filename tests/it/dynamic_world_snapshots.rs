//! DynamicWorld snapshot/restore integration twins.
//!
//! Covers the opt-in reflect-complete snapshot foundation: roundtrip
//! equivalence, unreflected refusal, engine/harness exclusion, canonical
//! determinism, and the scenario opt-in default/no-op contract.

#![cfg(feature = "snapshot")]

use bevy_ecs::entity::MapEntities;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectMapEntities};
use bevy_playtest::snapshot::{capture, check_reflect_complete, SnapshotError};
use bevy_reflect::Reflect;

#[derive(Component, Reflect, Debug, PartialEq)]
#[reflect(Component, no_auto_register)]
struct GamePos {
    x: i32,
    y: i32,
}

#[derive(Resource, Reflect, Debug, PartialEq)]
#[reflect(Resource, no_auto_register)]
struct GameScore {
    value: u32,
}

#[derive(Resource, Reflect, Debug, PartialEq)]
#[reflect(Resource, no_auto_register)]
struct OtherGameResource {
    label: String,
}

#[derive(Component, Reflect, Debug)]
#[reflect(Component, no_auto_register)]
struct UnmappedLink {
    target: Entity,
}

#[derive(Component, Reflect, MapEntities, Debug)]
#[reflect(Component, MapEntities, no_auto_register)]
struct MappedLink {
    #[entities]
    target: Entity,
}

#[derive(Resource, Reflect, MapEntities, Debug)]
#[reflect(Resource, MapEntities, no_auto_register)]
struct MappedResourceLink {
    #[entities]
    target: Entity,
}

fn register_types(world: &mut World) {
    world.init_resource::<AppTypeRegistry>();
    let registry = world.resource::<AppTypeRegistry>().clone();
    let mut reg = registry.0.write();
    reg.register::<GamePos>();
    reg.register::<GameScore>();
    reg.register::<OtherGameResource>();
    reg.register::<UnmappedLink>();
    reg.register::<MappedLink>();
    reg.register::<MappedResourceLink>();
    reg.register::<bevy_time::Time<bevy_time::Virtual>>();
}

fn game_world() -> (World, Entity) {
    let mut world = World::new();
    register_types(&mut world);
    world.insert_resource(GameScore { value: 7 });
    world.insert_resource(OtherGameResource {
        label: "alpha".to_string(),
    });
    let entity = world.spawn(GamePos { x: 1, y: 2 }).id();
    (world, entity)
}

#[test]
fn reflect_complete_roundtrip_restores_state_and_entity_id() {
    let (mut world, entity) = game_world();
    let snapshot = capture(&mut world).expect("world is reflect-complete");
    assert_eq!(snapshot.entity_count(), 1);
    assert_eq!(snapshot.resource_count(), 2);
    let captured_state = snapshot.state_digest();
    let captured_content = snapshot.content_digest();

    // Mutate everything and add a new game entity/resource-free churn.
    world.resource_mut::<GameScore>().value = 99;
    world.resource_mut::<OtherGameResource>().label = "beta".to_string();
    world.get_mut::<GamePos>(entity).unwrap().x = 50;
    let extra = world.spawn(GamePos { x: 9, y: 9 }).id();
    assert!(world.get_entity(extra).is_ok());

    snapshot
        .restore_verified(&mut world)
        .expect("roundtrip must verify equivalent");
    assert_eq!(world.resource::<GameScore>().value, 7);
    assert_eq!(world.resource::<OtherGameResource>().label, "alpha");
    assert_eq!(world.get::<GamePos>(entity), Some(&GamePos { x: 1, y: 2 }));
    assert!(
        world.get_entity(extra).is_err(),
        "extra game entity must be removed by restore"
    );
    assert_eq!(snapshot.state_digest(), captured_state);
    assert_eq!(snapshot.content_digest(), captured_content);

    // Re-capturing the restored world yields the same canonical digests.
    let again = capture(&mut world).expect("restored world is reflect-complete");
    assert_eq!(again.state_digest(), captured_state);
    assert_eq!(again.content_digest(), captured_content);
}

#[test]
fn unreflected_or_unregistered_game_types_refuse_capture() {
    #[derive(Component)]
    struct UnreflectedComponent;

    #[derive(Component, Reflect)]
    #[reflect(Component, no_auto_register)]
    struct UnregisteredComponent;

    #[derive(Resource)]
    struct UnreflectedResource;

    // 1) Unreflected component (no Reflect derive).
    let mut world = World::new();
    register_types(&mut world);
    world.spawn(UnreflectedComponent);
    let err = capture(&mut world).expect_err("unreflected component must refuse");
    match &err {
        SnapshotError::NotReflectComplete {
            kind, type_path, ..
        } => {
            assert_eq!(*kind, "component");
            assert!(type_path.contains("UnreflectedComponent"), "{type_path}");
        }
        other => panic!("expected NotReflectComplete, got {other:?}"),
    }

    // 2) Reflected component that was never registered.
    let mut world = World::new();
    register_types(&mut world);
    world.spawn(UnregisteredComponent);
    let err = capture(&mut world).expect_err("unregistered component must refuse");
    match &err {
        SnapshotError::NotReflectComplete { type_path, .. } => {
            assert!(type_path.contains("UnregisteredComponent"), "{type_path}");
        }
        other => panic!("expected NotReflectComplete, got {other:?}"),
    }

    // 3) Unreflected game resource.
    let mut world = World::new();
    register_types(&mut world);
    world.insert_resource(UnreflectedResource);
    let err = capture(&mut world).expect_err("unreflected resource must refuse");
    match &err {
        SnapshotError::NotReflectComplete {
            kind, type_path, ..
        } => {
            assert_eq!(*kind, "resource");
            assert!(type_path.contains("UnreflectedResource"), "{type_path}");
        }
        other => panic!("expected NotReflectComplete, got {other:?}"),
    }
}

#[test]
fn engine_and_harness_types_are_excluded() {
    let mut world = World::new();
    register_types(&mut world);
    world.insert_resource(GameScore { value: 3 });
    // Registered engine resource: excluded from capture and completeness.
    world.insert_resource(bevy_time::Time::<bevy_time::Virtual>::default());
    let game_entity = world.spawn(GamePos { x: 4, y: 5 }).id();
    // Harness-injected entity carrying a game component must not enter the
    // snapshot (probe hygiene, same doctrine as the digest).
    world.spawn((
        GamePos { x: 100, y: 100 },
        bevy_playtest::report::__internal::HarnessInjected,
    ));

    check_reflect_complete(&world).expect("engine/harness types are excluded");
    let snapshot = capture(&mut world).expect("capture succeeds");
    assert_eq!(snapshot.resource_count(), 1, "only GameScore is game state");
    assert_eq!(snapshot.entity_count(), 1, "injected probe entity excluded");

    // With engine state unchanged, game state restores while the engine
    // resource and injected probe survive untouched.
    world.get_mut::<GamePos>(game_entity).unwrap().x = 44;
    snapshot
        .restore_verified(&mut world)
        .expect("game state restores when engine/probe state is unchanged");
    assert_eq!(
        world.get::<GamePos>(game_entity),
        Some(&GamePos { x: 4, y: 5 })
    );
    assert!(
        world
            .get_resource::<bevy_time::Time<bevy_time::Virtual>>()
            .is_some(),
        "engine resource must survive restore untouched"
    );

    // Advancing simulation time is gameplay-relevant engine state: restore
    // must refuse rather than silently claim verified equivalence.
    world
        .resource_mut::<bevy_time::Time<bevy_time::Virtual>>()
        .advance_by(std::time::Duration::from_secs(1));
    match snapshot.restore_verified(&mut world) {
        Err(SnapshotError::DigestMismatch {
            expected_engine,
            actual_engine,
            ..
        }) => assert_ne!(expected_engine, actual_engine),
        other => panic!("time divergence must fail verification, got {other:?}"),
    }
}

#[test]
fn canonical_state_digest_is_spawn_order_independent() {
    let mut a = World::new();
    register_types(&mut a);
    a.insert_resource(GameScore { value: 11 });
    a.insert_resource(OtherGameResource {
        label: "same".to_string(),
    });
    a.spawn(GamePos { x: 1, y: 2 });
    a.spawn(GamePos { x: 3, y: 4 });

    let mut b = World::new();
    register_types(&mut b);
    b.insert_resource(OtherGameResource {
        label: "same".to_string(),
    });
    b.insert_resource(GameScore { value: 11 });
    b.spawn(GamePos { x: 3, y: 4 });
    b.spawn(GamePos { x: 1, y: 2 });

    let sa = capture(&mut a).expect("a reflect-complete");
    let sb = capture(&mut b).expect("b reflect-complete");
    assert_eq!(
        sa.state_digest(),
        sb.state_digest(),
        "same game state must hash equal regardless of spawn/insertion order"
    );
    assert_eq!(sa.content_digest(), sb.content_digest());
}

fn dest_with_probe_id_shift() -> World {
    let mut world = World::new();
    register_types(&mut world);
    // Occupy entity index 0 with a harness-injected probe so restored game
    // entities receive NEW ids rather than matching source ids.
    world.spawn((
        GamePos { x: 999, y: 999 },
        bevy_playtest::report::__internal::HarnessInjected,
    ));
    world
}

#[test]
fn entity_reference_missing_remap_fails_verification() {
    let mut source = World::new();
    register_types(&mut source);
    let target = source.spawn(GamePos { x: 2, y: 3 }).id();
    let holder = source.spawn(UnmappedLink { target }).id();
    let snapshot = capture(&mut source).expect("source is reflect-complete");

    let mut dest = dest_with_probe_id_shift();
    let err = snapshot
        .restore_verified(&mut dest)
        .expect_err("unmapped Entity field must not false-pass");
    match err {
        SnapshotError::DigestMismatch {
            expected_state,
            actual_state,
            ..
        } => assert_ne!(expected_state, actual_state),
        other => panic!("expected state DigestMismatch, got {other:?}"),
    }
    let _ = holder;
}

#[test]
fn entity_reference_correct_remap_verifies_for_component_and_resource() {
    let mut source = World::new();
    register_types(&mut source);
    let target = source.spawn(GamePos { x: 7, y: 8 }).id();
    let holder = source.spawn(MappedLink { target }).id();
    source.insert_resource(MappedResourceLink { target });
    let snapshot = capture(&mut source).expect("source is reflect-complete");

    let mut dest = dest_with_probe_id_shift();
    snapshot
        .restore_verified(&mut dest)
        .expect("correct MapEntities remap must verify equivalent");

    let mapped_component_target = {
        let mut q = dest.query::<&MappedLink>();
        q.iter(&dest).next().expect("holder restored").target
    };
    let mapped_resource_target = dest.resource::<MappedResourceLink>().target;
    assert_eq!(mapped_component_target, mapped_resource_target);
    assert_eq!(
        dest.get::<GamePos>(mapped_component_target),
        Some(&GamePos { x: 7, y: 8 })
    );
    let _ = holder;
}

#[test]
fn transform_rotation_and_global_transform_divergence_fail_verification() {
    use bevy_transform::prelude::{GlobalTransform, Transform};

    let mut world = World::new();
    register_types(&mut world);
    let entity = world
        .spawn((
            GamePos { x: 1, y: 2 },
            Transform::from_xyz(1.0, 2.0, 3.0),
            GlobalTransform::from_xyz(1.0, 2.0, 3.0),
        ))
        .id();
    let snapshot = capture(&mut world).expect("world captures");

    // Rotation-only divergence (translation unchanged): old content digest
    // saw translations only; engine verification must catch this.
    world
        .get_mut::<Transform>(entity)
        .unwrap()
        .rotate_z(std::f32::consts::FRAC_PI_2);
    match snapshot.restore_verified(&mut world) {
        Err(SnapshotError::DigestMismatch {
            expected_engine,
            actual_engine,
            ..
        }) => assert_ne!(expected_engine, actual_engine),
        other => panic!("rotation divergence must fail, got {other:?}"),
    }

    // GlobalTransform divergence alone also fails.
    *world.get_mut::<Transform>(entity).unwrap() = Transform::from_xyz(1.0, 2.0, 3.0);
    *world.get_mut::<GlobalTransform>(entity).unwrap() = GlobalTransform::from_xyz(9.0, 9.0, 9.0);
    match snapshot.restore_verified(&mut world) {
        Err(SnapshotError::DigestMismatch {
            expected_engine,
            actual_engine,
            ..
        }) => assert_ne!(expected_engine, actual_engine),
        other => panic!("global transform divergence must fail, got {other:?}"),
    }
}

#[test]
fn hierarchy_divergence_fails_verification() {
    let mut world = World::new();
    register_types(&mut world);
    let parent = world.spawn(GamePos { x: 1, y: 1 }).id();
    let child = world.spawn(GamePos { x: 2, y: 2 }).id();
    world.entity_mut(parent).add_child(child);
    let snapshot = capture(&mut world).expect("world captures");

    // Break the hierarchy while keeping every game component identical.
    world.entity_mut(child).remove::<ChildOf>();
    match snapshot.restore_verified(&mut world) {
        Err(SnapshotError::DigestMismatch {
            expected_engine,
            actual_engine,
            ..
        }) => assert_ne!(expected_engine, actual_engine),
        other => panic!("hierarchy divergence must fail, got {other:?}"),
    }
}

#[test]
fn scenario_opt_in_defaults_off_and_is_additive() {
    let default: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,"passive":true},"duration_s":0.1,"tps":60}"#,
    )
    .unwrap();
    assert!(!default.snapshot_replay);
    let serialized = serde_json::to_value(&default).unwrap();
    assert!(
        serialized.get("snapshot_replay").is_none(),
        "default false must serialize identically to pre-field reports/scenarios"
    );

    let opted: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,"passive":true},"duration_s":0.1,"tps":60,"snapshot_replay":true}"#,
    )
    .unwrap();
    assert!(opted.snapshot_replay);
}
