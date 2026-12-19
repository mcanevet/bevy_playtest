//! Opt-in DynamicWorld snapshots for reflect-complete game worlds.
//!
//! This module is the honest foundation for replacing or accelerating
//! seed+input replay with a snapshot/restore path. It is deliberately
//! conservative:
//!
//! - A snapshot is captured only when every GAME component and GAME resource
//!   currently present in the world is registered for reflection
//!   ([`bevy_ecs::reflect::ReflectComponent`] / `ReflectResource`) and can
//!   actually be reflected. Engine types (`bevy_*` / `bevy::*`, the same
//!   filter the state digest uses) and harness types (`bevy_playtest::*`,
//!   plus [`crate::injected::HarnessInjected`] entities) are excluded.
//! - Extraction uses Bevy's pinned
//!   [`bevy_world_serialization::DynamicWorldBuilder`] with explicit
//!   allowlists built from that filter, so an unregistered or unreflected
//!   game type is never silently dropped: capture refuses with
//!   [`SnapshotError::NotReflectComplete`] first.
//! - Restore removes destination game components/resources, preserves
//!   matching entity IDs where they are still available, remaps entity
//!   references through `DynamicWorld::write_to_world_with`, then verifies
//!   the restored world against the full reflected game-state digest
//!   (component/resource values with canonicalized Entity references) AND
//!   a gameplay-relevant engine-state digest (Transform translation/rotation/
//!   scale, GlobalTransform, hierarchy `ChildOf`/`Children`, simulation
//!   clocks, and UI transforms). A mismatch is a loud
//!   [`SnapshotError::DigestMismatch`], never a silent equivalence claim.
//!
//! Limitations (documented, not hidden):
//!
//! - Engine and harness components are not stored in the snapshot. A restore
//!   into a fresh App therefore succeeds only when the destination already
//!   has equivalent engine-side state for the matching entities (including
//!   full transforms, global transforms, hierarchy, and simulation clocks);
//!   otherwise the engine digest fails verification and the caller falls
//!   back to input replay.
//! - Entity references are canonicalized to stable snapshot-entity ranks in
//!   verification: a correct `MapEntities` remap verifies, while a missing
//!   remap fails. References outside the snapshot must keep matching raw
//!   Entity ids.
//! - Restoring mutates the destination world in place. On verification
//!   failure the caller must discard that world; the replay integration
//!   does so by falling back to a fresh input-replay episode.

use std::collections::{BTreeSet, HashMap, HashSet};

use bevy_ecs::component::ComponentId;
use bevy_ecs::entity::{Entity, EntityHashMap};
use bevy_ecs::hierarchy::{ChildOf, Children};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent, ReflectResource};
use bevy_reflect::{PartialReflect, ReflectRef};
use bevy_world_serialization::{DynamicWorld, DynamicWorldBuilder, WorldFilter};

use crate::digest::{fnv_hasher, hash_canonical, hash_u64, hash_usize, resource_is_excluded};

/// Why a snapshot could not be captured or safely restored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// The world has no [`AppTypeRegistry`] resource.
    NoTypeRegistry,
    /// A live type has a masked component name (Bevy's `debug` feature is
    /// off), so game vs engine ownership cannot be established safely.
    MaskedTypeName { type_path: String },
    /// A game component or resource is not registered for reflection, or
    /// lacks its required reflect data, so extracting it would silently drop
    /// state.
    NotReflectComplete {
        kind: &'static str,
        type_path: String,
        reason: String,
    },
    /// The reflected value could not be read from the world.
    Unreflectable {
        kind: &'static str,
        type_path: String,
    },
    /// Restoring the dynamic world failed.
    RestoreFailed { type_path: String, reason: String },
    /// Restore completed but the verified digests did not match the captured
    /// state. The destination world is mutated; discard it and fall back.
    DigestMismatch {
        expected_state: u64,
        actual_state: u64,
        expected_engine: u64,
        actual_engine: u64,
        expected_content: u64,
        actual_content: u64,
    },
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoTypeRegistry => write!(f, "world has no AppTypeRegistry resource"),
            Self::MaskedTypeName { type_path } => write!(
                f,
                "type name is masked ({type_path}); cannot separate game from engine/harness state"
            ),
            Self::NotReflectComplete {
                kind,
                type_path,
                reason,
            } => write!(
                f,
                "{kind} `{type_path}` is not reflect-complete: {reason}"
            ),
            Self::Unreflectable { kind, type_path } => {
                write!(f, "{kind} `{type_path}` could not be reflected")
            }
            Self::RestoreFailed { type_path, reason } => {
                write!(f, "restore failed for `{type_path}`: {reason}")
            }
            Self::DigestMismatch {
                expected_state,
                actual_state,
                expected_engine,
                actual_engine,
                expected_content,
                actual_content,
            } => write!(
                f,
                "restored state is not equivalent (game {expected_state:#018x} != {actual_state:#018x}, engine {expected_engine:#018x} != {actual_engine:#018x}, content {expected_content:#018x} != {actual_content:#018x})"
            ),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// A captured reflect-complete game world plus the digests needed to verify
/// an equivalent restore.
pub struct WorldSnapshot {
    dynamic: DynamicWorld,
    state_digest: u64,
    engine_digest: u64,
    content_digest: u64,
    entity_count: usize,
    resource_count: usize,
}

impl std::fmt::Debug for WorldSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldSnapshot")
            .field("entity_count", &self.entity_count)
            .field("resource_count", &self.resource_count)
            .field("state_digest", &self.state_digest)
            .field("engine_digest", &self.engine_digest)
            .field("content_digest", &self.content_digest)
            .finish()
    }
}

impl WorldSnapshot {
    /// Capture a snapshot of `world` if it is reflect-complete.
    pub fn capture(world: &mut World) -> Result<Self, SnapshotError> {
        check_reflect_complete(world)?;
        let mut entities = game_entity_ids(world);
        entities.sort_unstable();
        entities.dedup();
        let normalizer = EntityNormalizer::for_snapshot_entities(&entities);
        let state_digest = game_state_digest(world, &normalizer)?;
        let engine_digest = engine_state_digest(world, &normalizer);
        let content_digest = combined_content_digest(state_digest, engine_digest);
        let entity_count = entities.len();
        let resource_count = game_resource_ids(world).len();

        let registry_arc = world
            .get_resource::<AppTypeRegistry>()
            .expect("checked above")
            .clone();

        let dynamic = {
            let registry = registry_arc.0.read();
            let (component_filter, resource_filter) = snapshot_filters(&registry);
            DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(component_filter)
                .with_resource_filter(resource_filter)
                .extract_entities(entities.into_iter())
                .extract_resources()
                .build()
        };

        Ok(Self {
            dynamic,
            state_digest,
            engine_digest,
            content_digest,
            entity_count,
            resource_count,
        })
    }

    /// Captured full reflected game-state digest.
    pub fn state_digest(&self) -> u64 {
        self.state_digest
    }

    /// Captured gameplay-relevant engine-state digest (transforms/global
    /// transforms, hierarchy, simulation time, and UI transforms).
    pub fn engine_digest(&self) -> u64 {
        self.engine_digest
    }

    /// Captured combined content digest (game state + engine state).
    pub fn content_digest(&self) -> u64 {
        self.content_digest
    }

    /// Number of game entities captured.
    pub fn entity_count(&self) -> usize {
        self.entity_count
    }

    /// Number of game resources captured.
    pub fn resource_count(&self) -> usize {
        self.resource_count
    }

    /// Restore this snapshot into `world` and verify equivalence.
    ///
    /// On error the destination may be partially or fully mutated; callers
    /// must discard it and use the input-replay fallback.
    pub fn restore_verified(&self, world: &mut World) -> Result<(), SnapshotError> {
        let snapshot_entities: BTreeSet<Entity> = self
            .dynamic
            .entities
            .iter()
            .map(|entity| entity.entity)
            .collect();

        // Remove destination game resources; dynamic write reinserts exactly
        // the snapshot's resources below.
        let resource_ids: Vec<ComponentId> = game_resource_ids(world);
        for component_id in resource_ids {
            world.remove_resource_by_id(component_id);
        }

        // Reconcile destination game entities. An entity whose ID matches a
        // snapshot entity is reused (keeping engine components and ID);
        // every other game entity is despawned.
        let resource_entities: HashSet<Entity> = world
            .resource_entities()
            .iter()
            .map(|(_, entity)| entity)
            .collect();
        let destination_entities: Vec<(Entity, Vec<ComponentId>)> = world
            .archetypes()
            .iter()
            .flat_map(|archetype| archetype.entities())
            .map(|entity| entity.id())
            .filter(|entity| !resource_entities.contains(entity))
            .filter(|entity| !crate::injected::is_injected(*entity, world))
            .filter(|entity| entity_has_game_state(*entity, world))
            .map(|entity| {
                let ids = game_component_ids_on_entity(entity, world);
                (entity, ids)
            })
            .collect();

        let mut entity_map = EntityHashMap::default();
        for (entity, game_ids) in destination_entities {
            if snapshot_entities.contains(&entity) {
                if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
                    for component_id in game_ids {
                        entity_mut.remove_by_id(component_id);
                    }
                }
                entity_map.insert(entity, entity);
            } else if world.get_entity(entity).is_ok() {
                world.despawn(entity);
            }
        }

        let registry_arc = world
            .get_resource::<AppTypeRegistry>()
            .ok_or(SnapshotError::NoTypeRegistry)?
            .clone();
        {
            let registry = registry_arc.0.read();
            self.dynamic
                .write_to_world_with(world, &mut entity_map, &registry)
                .map_err(|error| SnapshotError::RestoreFailed {
                    type_path: "DynamicWorld".to_string(),
                    reason: error.to_string(),
                })?;
        }

        let snapshot_entities: Vec<Entity> = {
            let mut ids: Vec<Entity> = self
                .dynamic
                .entities
                .iter()
                .map(|entity| entity.entity)
                .collect();
            ids.sort_unstable();
            ids
        };
        let normalizer = EntityNormalizer::for_restored_entities(&snapshot_entities, &entity_map);
        let actual_state = game_state_digest(world, &normalizer)?;
        let actual_engine = engine_state_digest(world, &normalizer);
        let actual_content = combined_content_digest(actual_state, actual_engine);
        if actual_state != self.state_digest
            || actual_engine != self.engine_digest
            || actual_content != self.content_digest
        {
            return Err(SnapshotError::DigestMismatch {
                expected_state: self.state_digest,
                actual_state,
                expected_engine: self.engine_digest,
                actual_engine,
                expected_content: self.content_digest,
                actual_content,
            });
        }
        Ok(())
    }
}

/// Capture a reflect-complete snapshot of `world`.
pub fn capture(world: &mut World) -> Result<WorldSnapshot, SnapshotError> {
    WorldSnapshot::capture(world)
}

/// Check that every GAME component and resource present in `world` is
/// reflect-complete and that no masked type name prevents ownership
/// classification.
pub fn check_reflect_complete(world: &World) -> Result<(), SnapshotError> {
    let registry_arc = world
        .get_resource::<AppTypeRegistry>()
        .ok_or(SnapshotError::NoTypeRegistry)?;
    let registry = registry_arc.0.read();

    // Resources.
    for (_component_id, info, _) in world.iter_resources() {
        let full = info.name().to_string();
        check_name_not_masked(&full)?;
        if resource_is_excluded(&full, short_path(&full)) {
            continue;
        }
        check_component_info_reflect(world, &registry, info, &full, "resource", true)?;
        let Some(type_id) = info.type_id() else {
            return Err(SnapshotError::NotReflectComplete {
                kind: "resource",
                type_path: full,
                reason: "component info has no Rust type id".to_string(),
            });
        };
        let Some(component_id) = world.components().get_valid_id(type_id) else {
            continue;
        };
        let Some(resource_entity) = world.resource_entities().get(component_id) else {
            continue;
        };
        let registration = registry.get(type_id).expect("checked registration above");
        let reflect_component = registration
            .data::<ReflectComponent>()
            .expect("checked reflect component above");
        let Ok(entity_ref) = world.get_entity(resource_entity) else {
            continue;
        };
        if reflect_component.reflect(entity_ref).is_none() {
            return Err(SnapshotError::Unreflectable {
                kind: "resource",
                type_path: full,
            });
        }
    }

    // Entity components.
    let resource_entities: HashSet<Entity> = world
        .resource_entities()
        .iter()
        .map(|(_, entity)| entity)
        .collect();
    for archetype in world.archetypes().iter() {
        if archetype.is_empty() {
            continue;
        }
        for entity in archetype.entities() {
            let entity_id = entity.id();
            if resource_entities.contains(&entity_id)
                || crate::injected::is_injected(entity_id, world)
            {
                continue;
            }
            let Ok(entity_ref) = world.get_entity(entity_id) else {
                continue;
            };
            for &component_id in archetype.components() {
                let Some(info) = world.components().get_info(component_id) else {
                    continue;
                };
                let full = info.name().to_string();
                check_name_not_masked(&full)?;
                if resource_is_excluded(&full, short_path(&full)) {
                    continue;
                }
                check_component_info_reflect(world, &registry, info, &full, "component", false)?;
                let Some(type_id) = info.type_id() else {
                    return Err(SnapshotError::NotReflectComplete {
                        kind: "component",
                        type_path: full,
                        reason: "component info has no Rust type id".to_string(),
                    });
                };
                let registration = registry.get(type_id).expect("checked registration above");
                let reflect_component = registration
                    .data::<ReflectComponent>()
                    .expect("checked reflect component above");
                if reflect_component.reflect(entity_ref).is_none() {
                    return Err(SnapshotError::Unreflectable {
                        kind: "component",
                        type_path: full,
                    });
                }
            }
        }
    }
    Ok(())
}

fn check_name_not_masked(full: &str) -> Result<(), SnapshotError> {
    if full.starts_with('<') {
        return Err(SnapshotError::MaskedTypeName {
            type_path: full.to_string(),
        });
    }
    Ok(())
}

fn check_component_info_reflect(
    _world: &World,
    registry: &bevy_reflect::TypeRegistry,
    info: &bevy_ecs::component::ComponentInfo,
    full: &str,
    kind: &'static str,
    is_resource: bool,
) -> Result<(), SnapshotError> {
    let type_id = info
        .type_id()
        .ok_or_else(|| SnapshotError::NotReflectComplete {
            kind,
            type_path: full.to_string(),
            reason: "component info has no Rust type id".to_string(),
        })?;
    let Some(registration) = registry.get(type_id) else {
        return Err(SnapshotError::NotReflectComplete {
            kind,
            type_path: full.to_string(),
            reason: "type is not registered in AppTypeRegistry".to_string(),
        });
    };
    if registration.data::<ReflectComponent>().is_none() {
        return Err(SnapshotError::NotReflectComplete {
            kind,
            type_path: full.to_string(),
            reason: "type has no ReflectComponent registration".to_string(),
        });
    }
    if is_resource && registration.data::<ReflectResource>().is_none() {
        return Err(SnapshotError::NotReflectComplete {
            kind,
            type_path: full.to_string(),
            reason: "resource has no ReflectResource registration".to_string(),
        });
    }
    Ok(())
}

fn short_path(full: &str) -> &str {
    full.rsplit("::").next().unwrap_or(full)
}

fn snapshot_filters(registry: &bevy_reflect::TypeRegistry) -> (WorldFilter, WorldFilter) {
    let mut components = WorldFilter::deny_all();
    let mut resources = WorldFilter::deny_all();
    for registration in registry.iter() {
        let full = registration.type_info().type_path_table().path();
        if resource_is_excluded(full, short_path(full)) {
            continue;
        }
        if registration.data::<ReflectComponent>().is_some() {
            components = components.allow_by_id(registration.type_id());
        }
        if registration.data::<ReflectResource>().is_some()
            && registration.data::<ReflectComponent>().is_some()
        {
            resources = resources.allow_by_id(registration.type_id());
        }
    }
    (components, resources)
}

fn component_is_game(id: ComponentId, world: &World) -> Option<bool> {
    let info = world.components().get_info(id)?;
    let full = info.name().to_string();
    if full.starts_with('<') {
        return Some(true);
    }
    Some(!resource_is_excluded(&full, short_path(&full)))
}

fn entity_has_game_state(entity: Entity, world: &World) -> bool {
    let Ok(entity_ref) = world.get_entity(entity) else {
        return false;
    };
    let components: Vec<ComponentId> = entity_ref.archetype().components().to_vec();
    if components.is_empty() {
        return true;
    }
    components
        .into_iter()
        .any(|id| component_is_game(id, world).unwrap_or(true))
}

fn game_component_ids_on_entity(entity: Entity, world: &World) -> Vec<ComponentId> {
    let Ok(entity_ref) = world.get_entity(entity) else {
        return Vec::new();
    };
    entity_ref
        .archetype()
        .components()
        .iter()
        .copied()
        .filter(|id| component_is_game(*id, world).unwrap_or(false))
        .collect()
}

fn game_resource_ids(world: &World) -> Vec<ComponentId> {
    world
        .iter_resources()
        .filter_map(|(component_id, info, _)| {
            let full = info.name().to_string();
            (!full.starts_with('<') && !resource_is_excluded(&full, short_path(&full)))
                .then_some(component_id)
        })
        .collect()
}

fn game_entity_ids(world: &World) -> Vec<Entity> {
    let resource_entities: HashSet<Entity> = world
        .resource_entities()
        .iter()
        .map(|(_, entity)| entity)
        .collect();
    world
        .archetypes()
        .iter()
        .flat_map(|archetype| archetype.entities())
        .map(|entity| entity.id())
        .filter(|entity| !resource_entities.contains(entity))
        .filter(|entity| !crate::injected::is_injected(*entity, world))
        .filter(|entity| entity_has_game_state(*entity, world))
        .collect()
}

/// Canonical entity-reference normalizer used by verification digests.
///
/// Snapshot entities are mapped to stable ranks (sorted by their source
/// Entity id), while entities outside the snapshot keep their raw Entity bits.
/// At restore time, the old->new entity map is reversed so a correctly remapped
/// reference yields the same rank as capture, while a missing remap leaves a
/// raw/different id and fails verification.
struct EntityNormalizer {
    canonical: HashMap<Entity, u64>,
}

impl EntityNormalizer {
    fn for_snapshot_entities(sorted_entities: &[Entity]) -> Self {
        let mut canonical = HashMap::with_capacity(sorted_entities.len());
        for (rank, entity) in sorted_entities.iter().enumerate() {
            canonical.insert(*entity, rank as u64);
        }
        Self { canonical }
    }

    fn for_restored_entities(
        sorted_snapshot_entities: &[Entity],
        entity_map: &EntityHashMap<Entity>,
    ) -> Self {
        let mut canonical = HashMap::with_capacity(sorted_snapshot_entities.len());
        for (rank, old) in sorted_snapshot_entities.iter().enumerate() {
            let new = entity_map.get(old).copied().unwrap_or(*old);
            canonical.insert(new, rank as u64);
        }
        Self { canonical }
    }

    fn hash_entity(&self, entity: Entity, hasher: &mut u64) {
        if let Some(rank) = self.canonical.get(&entity) {
            *hasher = hash_u64(*hasher, TAG_NORMALIZED_ENTITY);
            *hasher = hash_u64(*hasher, *rank);
        } else {
            *hasher = hash_u64(*hasher, TAG_RAW_ENTITY);
            *hasher = hash_u64(*hasher, entity.to_bits());
        }
    }
}

const TAG_MAP: u64 = 0x4d4150;
const TAG_SET: u64 = 0x534554;
const TAG_STRUCT: u64 = 0x535452;
const TAG_TUPLE_STRUCT: u64 = 0x545350;
const TAG_TUPLE: u64 = 0x545550;
const TAG_LIST: u64 = 0x4c4953;
const TAG_ARRAY: u64 = 0x415252;
const TAG_ENUM: u64 = 0x454e55;
const TAG_ENTITY: u64 = 0x454e54;
const TAG_NORMALIZED_ENTITY: u64 = 0x454e31;
const TAG_RAW_ENTITY: u64 = 0x454e30;

/// Canonical hash of a reflected value with Entity references normalized by
/// `normalizer`. Non-Entity leaves delegate to the state-digest canonicalizer.
fn hash_game_value(value: &dyn PartialReflect, hasher: &mut u64, normalizer: &EntityNormalizer) {
    if let Some(entity) = value.try_downcast_ref::<Entity>() {
        *hasher = hash_u64(*hasher, TAG_ENTITY);
        normalizer.hash_entity(*entity, hasher);
        return;
    }
    match value.reflect_ref() {
        ReflectRef::Map(map) => {
            *hasher = hash_u64(*hasher, TAG_MAP);
            *hasher = hash_usize(*hasher, map.len());
            let mut entries = Vec::with_capacity(map.len());
            for (key, val) in map.iter() {
                let mut entry_h = fnv_hasher();
                hash_game_value(key.as_partial_reflect(), &mut entry_h, normalizer);
                hash_game_value(val.as_partial_reflect(), &mut entry_h, normalizer);
                entries.push(entry_h);
            }
            entries.sort_unstable();
            for entry_h in entries {
                *hasher = hash_u64(*hasher, entry_h);
            }
        }
        ReflectRef::Set(set) => {
            *hasher = hash_u64(*hasher, TAG_SET);
            *hasher = hash_usize(*hasher, set.len());
            let mut items = Vec::with_capacity(set.len());
            for item in set.iter() {
                let mut item_h = fnv_hasher();
                hash_game_value(item, &mut item_h, normalizer);
                items.push(item_h);
            }
            items.sort_unstable();
            for item_h in items {
                *hasher = hash_u64(*hasher, item_h);
            }
        }
        ReflectRef::Struct(s) => {
            *hasher = hash_u64(*hasher, TAG_STRUCT);
            *hasher = hash_usize(*hasher, s.field_len());
            for idx in 0..s.field_len() {
                if let Some(name) = s.name_at(idx) {
                    *hasher = hash_usize(*hasher, name.len());
                    for byte in name.bytes() {
                        *hasher = hash_u64(*hasher, byte as u64);
                    }
                }
                if let Some(field) = s.field_at(idx) {
                    hash_game_value(field, hasher, normalizer);
                }
            }
        }
        ReflectRef::TupleStruct(ts) => {
            *hasher = hash_u64(*hasher, TAG_TUPLE_STRUCT);
            *hasher = hash_usize(*hasher, ts.field_len());
            for idx in 0..ts.field_len() {
                if let Some(field) = ts.field(idx) {
                    hash_game_value(field, hasher, normalizer);
                }
            }
        }
        ReflectRef::Tuple(t) => {
            *hasher = hash_u64(*hasher, TAG_TUPLE);
            *hasher = hash_usize(*hasher, t.field_len());
            for idx in 0..t.field_len() {
                if let Some(field) = t.field(idx) {
                    hash_game_value(field, hasher, normalizer);
                }
            }
        }
        ReflectRef::List(list) => {
            *hasher = hash_u64(*hasher, TAG_LIST);
            *hasher = hash_usize(*hasher, list.len());
            for item in list.iter() {
                hash_game_value(item.as_partial_reflect(), hasher, normalizer);
            }
        }
        ReflectRef::Array(arr) => {
            *hasher = hash_u64(*hasher, TAG_ARRAY);
            *hasher = hash_usize(*hasher, arr.len());
            for item in arr.iter() {
                hash_game_value(item.as_partial_reflect(), hasher, normalizer);
            }
        }
        ReflectRef::Enum(e) => {
            *hasher = hash_u64(*hasher, TAG_ENUM);
            let name = e.variant_name();
            *hasher = hash_usize(*hasher, name.len());
            for byte in name.bytes() {
                *hasher = hash_u64(*hasher, byte as u64);
            }
            *hasher = hash_usize(*hasher, e.field_len());
            for idx in 0..e.field_len() {
                if let Some(field) = e.field_at(idx) {
                    hash_game_value(field, hasher, normalizer);
                }
            }
        }
        ReflectRef::Opaque(_) => {
            // Non-Entity opaque leaves keep the existing canonical policy
            // (primitive bit patterns, Debug fallback for other opaque types).
            hash_canonical(value, hasher);
        }
    }
}

fn combined_content_digest(state_digest: u64, engine_digest: u64) -> u64 {
    let mut hasher = fnv_hasher();
    hasher = hash_u64(hasher, state_digest);
    hasher = hash_u64(hasher, engine_digest);
    hasher
}

/// Full reflected GAME-state digest with Entity references normalized through
/// `normalizer`: every reflected game resource value plus, per game entity,
/// the sorted canonical values of its reflected game components. Entity
/// composition is canonicalized without leaking spawn-order/hash-map
/// iteration order.
fn game_state_digest(world: &World, normalizer: &EntityNormalizer) -> Result<u64, SnapshotError> {
    let registry_arc = world
        .get_resource::<AppTypeRegistry>()
        .ok_or(SnapshotError::NoTypeRegistry)?;
    let registry = registry_arc.0.read();

    let mut hasher = fnv_hasher();

    // Resources: keyed by full path, values hashed with normalized Entity refs.
    let mut resource_hashes: Vec<(u64, u64)> = Vec::new();
    for registration in registry.iter() {
        let full_path = registration.type_info().type_path_table().path();
        if resource_is_excluded(full_path, short_path(full_path)) {
            continue;
        }
        if registration.data::<ReflectComponent>().is_none()
            || registration.data::<ReflectResource>().is_none()
        {
            continue;
        }
        let Some(component_id) = world.components().get_valid_id(registration.type_id()) else {
            continue;
        };
        let Some(resource_entity) = world.resource_entities().get(component_id) else {
            continue;
        };
        let Ok(entity_ref) = world.get_entity(resource_entity) else {
            continue;
        };
        let Some(reflect) = registration
            .data::<ReflectComponent>()
            .and_then(|rc| rc.reflect(entity_ref))
        else {
            continue;
        };
        let mut key_h = fnv_hasher();
        key_h = hash_usize(key_h, full_path.len());
        for byte in full_path.bytes() {
            key_h = hash_u64(key_h, byte as u64);
        }
        let mut value_h = fnv_hasher();
        hash_game_value(reflect.as_partial_reflect(), &mut value_h, normalizer);
        resource_hashes.push((key_h, value_h));
    }
    resource_hashes.sort_unstable();
    hasher = hash_usize(hasher, resource_hashes.len());
    for (key_h, value_h) in resource_hashes {
        hasher = hash_u64(hasher, key_h);
        hasher = hash_u64(hasher, value_h);
    }

    // Entities: canonicalize each entity to a sorted (type path, value hash)
    // signature, then sort the entity signatures so entity-ID allocation
    // order does not affect equivalence.
    let mut entity_signatures: Vec<u64> = Vec::new();
    let entities = game_entity_ids(world);
    for entity in &entities {
        let Ok(entity_ref) = world.get_entity(*entity) else {
            continue;
        };
        let mut component_hashes: Vec<(u64, u64)> = Vec::new();
        for &component_id in entity_ref.archetype().components() {
            let Some(info) = world.components().get_info(component_id) else {
                continue;
            };
            let full = info.name().to_string();
            if full.starts_with('<') || resource_is_excluded(&full, short_path(&full)) {
                continue;
            }
            let Some(type_id) = info.type_id() else {
                continue;
            };
            let Some(registration) = registry.get(type_id) else {
                continue;
            };
            let Some(reflect_component) = registration.data::<ReflectComponent>() else {
                continue;
            };
            let Some(value) = reflect_component.reflect(entity_ref) else {
                continue;
            };
            let mut key_h = fnv_hasher();
            key_h = hash_usize(key_h, full.len());
            for byte in full.bytes() {
                key_h = hash_u64(key_h, byte as u64);
            }
            let mut value_h = fnv_hasher();
            hash_game_value(value.as_partial_reflect(), &mut value_h, normalizer);
            component_hashes.push((key_h, value_h));
        }
        component_hashes.sort_unstable();
        let mut entity_h = fnv_hasher();
        entity_h = hash_usize(entity_h, component_hashes.len());
        for (key_h, value_h) in component_hashes {
            entity_h = hash_u64(entity_h, key_h);
            entity_h = hash_u64(entity_h, value_h);
        }
        entity_signatures.push(entity_h);
    }
    entity_signatures.sort_unstable();
    hasher = hash_usize(hasher, entity_signatures.len());
    for signature in entity_signatures {
        hasher = hash_u64(hasher, signature);
    }

    Ok(hasher)
}

fn hash_f32(hasher: &mut u64, v: f32) {
    *hasher = hash_u64(*hasher, v.to_bits() as u64);
}

fn hash_duration(hasher: &mut u64, duration: std::time::Duration) {
    let nanos = duration.as_nanos();
    *hasher = hash_u64(*hasher, nanos as u64);
    *hasher = hash_u64(*hasher, (nanos >> 64) as u64);
}

fn hash_time_generic(hasher: &mut u64, time: &bevy_time::Time) {
    hash_duration(hasher, time.delta());
    hash_duration(hasher, time.elapsed());
    hash_duration(hasher, time.elapsed_wrapped());
    hash_duration(hasher, time.wrap_period());
}

fn hash_labelled_str(hasher: &mut u64, label: &str) {
    *hasher = hash_usize(*hasher, label.len());
    for byte in label.bytes() {
        *hasher = hash_u64(*hasher, byte as u64);
    }
}

/// Gameplay-relevant ENGINE-state digest. This closes the silent-divergence
/// gap for excluded engine state: full Transform rotation/scale/translation,
/// GlobalTransform, hierarchy links, simulation clocks, and UI transforms all
/// participate in verification. Entity references are normalized through the
/// same canonical ranks as game state.
fn engine_state_digest(world: &World, normalizer: &EntityNormalizer) -> u64 {
    let mut hasher = fnv_hasher();

    // Simulation clocks (engine-excluded resources whose elapsed/delta state
    // is gameplay-relevant). Presence and values both participate.
    if let Some(time) = world.get_resource::<bevy_time::Time>() {
        hash_labelled_str(&mut hasher, "Time<()>");
        hash_time_generic(&mut hasher, time);
    }
    if let Some(time) = world.get_resource::<bevy_time::Time<bevy_time::Virtual>>() {
        hash_labelled_str(&mut hasher, "Time<Virtual>");
        hash_time_generic(&mut hasher, &time.as_generic());
        hash_f32(&mut hasher, time.relative_speed());
        hasher = hash_u64(hasher, time.relative_speed_f64().to_bits());
        hash_f32(&mut hasher, time.effective_speed());
        hasher = hash_u64(hasher, time.effective_speed_f64().to_bits());
        hasher = hash_u64(hasher, time.is_paused() as u64);
        hasher = hash_u64(hasher, time.was_paused() as u64);
        hash_duration(&mut hasher, time.max_delta());
    }
    if let Some(time) = world.get_resource::<bevy_time::Time<bevy_time::Real>>() {
        hash_labelled_str(&mut hasher, "Time<Real>");
        hash_time_generic(&mut hasher, &time.as_generic());
    }
    if let Some(time) = world.get_resource::<bevy_time::Time<bevy_time::Fixed>>() {
        hash_labelled_str(&mut hasher, "Time<Fixed>");
        hash_time_generic(&mut hasher, &time.as_generic());
        hash_duration(&mut hasher, time.timestep());
    }

    let resource_entities: HashSet<Entity> = world
        .resource_entities()
        .iter()
        .map(|(_, entity)| entity)
        .collect();
    let mut entity_signatures: Vec<u64> = Vec::new();
    for archetype in world.archetypes().iter() {
        if archetype.is_empty() {
            continue;
        }
        for archetype_entity in archetype.entities() {
            let entity = archetype_entity.id();
            if resource_entities.contains(&entity) || crate::injected::is_injected(entity, world) {
                continue;
            }
            let mut entity_h = fnv_hasher();
            normalizer.hash_entity(entity, &mut entity_h);

            // Full Transform (rotation and scale included, not just translation).
            if let Some(transform) = world.get::<bevy_transform::prelude::Transform>(entity) {
                entity_h = hash_u64(entity_h, 1);
                hash_f32(&mut entity_h, transform.translation.x);
                hash_f32(&mut entity_h, transform.translation.y);
                hash_f32(&mut entity_h, transform.translation.z);
                hash_f32(&mut entity_h, transform.rotation.x);
                hash_f32(&mut entity_h, transform.rotation.y);
                hash_f32(&mut entity_h, transform.rotation.z);
                hash_f32(&mut entity_h, transform.rotation.w);
                hash_f32(&mut entity_h, transform.scale.x);
                hash_f32(&mut entity_h, transform.scale.y);
                hash_f32(&mut entity_h, transform.scale.z);
            } else {
                entity_h = hash_u64(entity_h, 0);
            }

            // GlobalTransform (derived world-space affine matrix).
            if let Some(global) = world.get::<bevy_transform::prelude::GlobalTransform>(entity) {
                entity_h = hash_u64(entity_h, 2);
                for value in global.affine().to_cols_array() {
                    hash_f32(&mut entity_h, value);
                }
            } else {
                entity_h = hash_u64(entity_h, 0);
            }

            // Hierarchy: parent pointer and ordered child list, normalized.
            if let Some(parent) = world.get::<ChildOf>(entity) {
                entity_h = hash_u64(entity_h, 3);
                normalizer.hash_entity(parent.parent(), &mut entity_h);
            } else {
                entity_h = hash_u64(entity_h, 0);
            }
            if let Some(children) = world.get::<Children>(entity) {
                entity_h = hash_u64(entity_h, 4);
                entity_h = hash_usize(entity_h, children.len());
                for child in children.iter() {
                    normalizer.hash_entity(child, &mut entity_h);
                }
            } else {
                entity_h = hash_u64(entity_h, 0);
            }

            // UI transforms (takeover feature): full translated/scaled/rotated
            // layout state participates when present.
            #[cfg(feature = "takeover")]
            if let Some(ui) = world.get::<bevy_ui::UiTransform>(entity) {
                hash_labelled_str(&mut entity_h, "UiTransform");
                hash_labelled_str(&mut entity_h, &format!("{ui:?}"));
            }

            entity_signatures.push(entity_h);
        }
    }
    entity_signatures.sort_unstable();
    hasher = hash_usize(hasher, entity_signatures.len());
    for signature in entity_signatures {
        hasher = hash_u64(hasher, signature);
    }
    hasher
}
