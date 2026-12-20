//! World-state seeding (the `ensure` surface, design memo sec. 13).
//!
//! The mechanism in one breath: every entry's component/resource
//! name is resolved through the game's own `TypeRegistry` (the
//! same `resolve_registration` walk the invariant tier uses), its
//! authored JSON value is hydrated into an OWNED dynamic
//! reflection value, and the whole entry list applies at T1 —
//! between the driver's frame 0 (post-Startup) and tick 1.
//!
//! Settle runs (`settle_assets: true`, issue #299) apply at the SAME
//! semantic instant, shifted one window earlier: inside the
//! unrecorded settle prelude, after its first (Startup, zero-delta)
//! update and BEFORE the settle updates — so seeding is in place
//! before the settled world is constituted, and recorded frame 0 is
//! the first post-settle tick.
//!
//! Union-or-nothing (Q5): resolution happens for ALL entries
//! BEFORE anything applies; any failure rejects the whole
//! scenario, applying nothing. The residual failures are world-
//! CONTENT ones no registry gate can judge — a patch selecting zero
//! entities, or naming a component a selected entity lacks or that
//! is immutable; they fire at apply time, before tick 1 is scored
//! (sec. 13.4's temporal-atomicity reconciliation).
//!
//! No `HarnessInjected` marker ever lands on a seeded entity:
//! seeded state is GAME state in both the selector and the digest
//! senses (memo axis 3b).

use crate::scenario::{EnsureEntry, EnsureOp, EnsureSpec};
use bevy_ecs::prelude::World;
use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::{
    serde::TypedReflectDeserializer, std_traits::ReflectDefault, structs::DynamicStruct,
    tuple_struct::DynamicTupleStruct, PartialReflect, ReflectFromReflect, TypeInfo, TypeRegistry,
};

/// Mirrors ensure.machinery (hydration test): a fully resolved
/// ensure entry, ready to apply against any world whose registry
/// matches the resolution-time one.
pub(crate) enum ResolvedOp {
    /// Fresh-entity spawn: (component registration, owned dynamic
    /// value) pairs, in authored map order.
    Spawn(Vec<(ResolvedComponent, OwnedValue)>),
    /// Resource overwrite: the resource registration plus the
    /// owned dynamic value.
    Resource {
        resource: ResolvedRegistration,
        value: OwnedValue,
    },
    /// Patch-by-exact-Name: the select string plus the component
    /// pairs.
    Patch {
        select: String,
        components: Vec<(ResolvedComponent, OwnedValue)>,
    },
}

/// A component type resolution: cloned type data handles +
/// component id material kept WITHOUT holding the registry open.
pub(crate) struct ResolvedComponent {
    pub type_path: String,
    pub type_id: std::any::TypeId,
    pub reflect_component: ReflectComponent,
}

/// A resource type resolution.
pub(crate) struct ResolvedRegistration {
    pub type_path: String,
}

/// A hydrated, owned reflection value. `Box<dyn PartialReflect>`
/// with its `represented_type` set, so `ReflectComponent::insert`
/// / `apply` see the intended concrete type.
pub(crate) struct OwnedValue(Box<dyn PartialReflect>);

impl std::fmt::Debug for ResolvedOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolvedOp::Spawn(components) => write!(
                f,
                "Spawn([{}])",
                components
                    .iter()
                    .map(|(r, _)| r.type_path.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ResolvedOp::Resource { resource, .. } => {
                write!(f, "Resource({})", resource.type_path)
            }
            ResolvedOp::Patch { select, components } => write!(
                f,
                "Patch(select = '{select}', [{}])",
                components
                    .iter()
                    .map(|(r, _)| r.type_path.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// A resolved ensure entry: the authored name plus the resolved op.
pub(crate) struct ResolvedEntry {
    pub name: String,
    pub op: ResolvedOp,
}

/// Resolve every entry against `registry` WITHOUT touching any
/// world — the run-start gate (Q5 chain, gates 2): any failure
/// rejects the whole scenario naming the offending entry and
/// cause. The owned values decouple apply time from the registry
/// borrow, so the driver can apply against `app.world_mut()`
/// freely.
pub(crate) fn resolve_entries(
    ensure: &EnsureSpec,
    registry: &TypeRegistry,
) -> Result<Vec<ResolvedEntry>, String> {
    let mut resolved = Vec::with_capacity(ensure.entries.len());
    for entry in &ensure.entries {
        resolved.push(resolve_entry(entry, registry)?);
    }
    Ok(resolved)
}

/// The Lint AGGREGATE form of [`resolve_entries`]: every entry is
/// probed INDIVIDUALLY so sibling findings list together (the
/// aggregate-all doctrine — a typo'd entry name must not bury a
/// second bad entry). Run-start keeps the all-or-nothing form and
/// stays authoritative (R1-3/R1-8). Only the takeover's lint mode
/// calls it.
#[cfg(feature = "takeover")]
pub(crate) fn lint_resolve_findings(ensure: &EnsureSpec, registry: &TypeRegistry) -> Vec<String> {
    let mut findings = Vec::new();
    for entry in &ensure.entries {
        if let Err(why) = resolve_entry(entry, registry) {
            findings.push(why);
        }
    }
    findings
}

fn resolve_entry(entry: &EnsureEntry, registry: &TypeRegistry) -> Result<ResolvedEntry, String> {
    let op = match &entry.op {
        EnsureOp::Spawn { components } => ResolvedOp::Spawn(resolve_components(
            components,
            registry,
            &format!("ensure entry '{}'", entry.name),
            ComponentUse::Spawn,
        )?),
        EnsureOp::Resource { resource, value } => {
            let registration =
                crate::invariant_eval::resolve_registration(registry, resource, "resource")
                    .map_err(|e| format!("ensure entry '{}': {e}", entry.name))?;
            // The noun mismatch guard: a COMPONENT name in the
            // resource slot would silently no-op (components and
            // resources live in the same registry in 0.20 — the
            // ReflectResource data distinguishes them).
            if registration
                .data::<bevy_ecs::reflect::ReflectResource>()
                .is_none()
            {
                return Err(format!(
                    "ensure entry '{}': '{}' resolves to a component, not a \
                     reflected resource — the resource op needs a \
                     #[reflect(Resource)] type",
                    entry.name, resource
                ));
            }
            let type_path = registration
                .type_info()
                .type_path_table()
                .path()
                .to_string();
            let value = hydrate(registry, registration, value)
                .map_err(|e| format!("ensure entry '{}': {e}", entry.name))?;
            ResolvedOp::Resource {
                resource: ResolvedRegistration { type_path },
                value: OwnedValue(value),
            }
        }
        EnsureOp::Patch { select, components } => ResolvedOp::Patch {
            select: select.clone(),
            components: resolve_components(
                components,
                registry,
                &format!("ensure entry '{}'", entry.name),
                ComponentUse::Patch,
            )?,
        },
    };
    Ok(ResolvedEntry {
        name: entry.name.clone(),
        op,
    })
}

/// How a resolved component map is going to be applied: a spawn
/// builds fresh values, a patch overlays existing ones.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ComponentUse {
    Spawn,
    Patch,
}

/// Resolve + hydrate a spawn/patch component map. Each named
/// component must (a) resolve, (b) carry `ReflectComponent` data,
/// (c) hydrate its authored JSON into an owned dynamic value, and
/// (d) for a spawn, be constructible from that value (see
/// [`check_constructible`]). Authored map order is preserved
/// (BTreeMap iteration order = key order, deterministic).
fn resolve_components(
    components: &std::collections::BTreeMap<String, serde_json::Value>,
    registry: &TypeRegistry,
    context: &str,
    usage: ComponentUse,
) -> Result<Vec<(ResolvedComponent, OwnedValue)>, String> {
    let mut out = Vec::with_capacity(components.len());
    for (name, json) in components {
        let registration = crate::invariant_eval::resolve_registration(registry, name, "component")
            .map_err(|e| format!("{context}: {e}"))?;
        let reflect_component = registration
            .data::<ReflectComponent>()
            .ok_or_else(|| {
                format!(
                    "{context}: component '{name}' is not a reflected component — \
                     spawn/patch components need #[reflect(Component)]"
                )
            })?
            .clone();
        let value = hydrate(registry, registration, json)
            .map_err(|e| format!("{context}: component '{name}': {e}"))?;
        if usage == ComponentUse::Spawn {
            check_constructible(registration, value.as_ref(), json)
                .map_err(|e| format!("{context}: component '{name}': {e}"))?;
        }
        out.push((
            ResolvedComponent {
                type_path: registration
                    .type_info()
                    .type_path_table()
                    .path()
                    .to_string(),
                type_id: registration.type_id(),
                reflect_component,
            },
            OwnedValue(value),
        ));
    }
    Ok(out)
}

/// A spawn inserts through `ReflectComponent::insert`, whose
/// `from_reflect_with_fallback` tries `FromReflect` on the value,
/// then `Default` + apply, then `FromWorld` + apply, and PANICS when
/// all three are unavailable. A partial value only gets past
/// `FromReflect` if every field is present (or the type's own
/// `#[reflect(default)]` fills the gaps), so check here — at
/// resolution, shared by lint and run start — that one of the three
/// will succeed, instead of crashing the run at apply time.
fn check_constructible(
    registration: &bevy_reflect::TypeRegistration,
    value: &dyn PartialReflect,
    json: &serde_json::Value,
) -> Result<(), String> {
    let from_reflect_ok = registration
        .data::<ReflectFromReflect>()
        .and_then(|r| r.from_reflect(value))
        .is_some();
    if from_reflect_ok
        || registration.data::<ReflectDefault>().is_some()
        || registration
            .data::<bevy_ecs::reflect::ReflectFromWorld>()
            .is_some()
    {
        return Ok(());
    }
    let missing = missing_fields(registration.type_info(), json);
    let what = if missing.is_empty() {
        "a nested value is incomplete".to_string()
    } else {
        format!("missing field(s) {}", missing.join(", "))
    };
    Err(format!(
        "cannot build a new '{}' from the authored value ({what}) and the \
         type registers neither Default nor FromWorld — author every field, \
         or add #[reflect(Default)] to the type",
        registration.type_info().type_path_table().path()
    ))
}

/// The top-level fields of `info` the authored JSON leaves out, in
/// declaration order (struct field names, tuple-struct indices).
fn missing_fields(info: &TypeInfo, json: &serde_json::Value) -> Vec<String> {
    let serde_json::Value::Object(map) = json else {
        return Vec::new();
    };
    match info {
        TypeInfo::Struct(si) => si
            .field_names()
            .iter()
            .filter(|f| !map.contains_key(**f))
            .map(|f| format!("`{f}`"))
            .collect(),
        TypeInfo::TupleStruct(ti) => (0..ti.field_len())
            .map(|i| i.to_string())
            .filter(|k| !map.contains_key(k))
            .map(|k| format!("`{k}`"))
            .collect(),
        _ => Vec::new(),
    }
}

/// Hydrate an authored JSON value into an owned dynamic reflection
/// value for `registration`.
///
/// The walk is `TypeInfo`-driven, not serializer-driven: authored
/// keys are the ONLY keys applied (partial authoring is the
/// point — `{"translation": {...}}` patches one leaf), gaps are
/// merged away downstream by the `from_reflect_with_fallback`
/// chain (FromReflect, then ReflectDefault + apply) on insert, or
/// by `PartialReflect::apply`'s field-wise semantics on patch.
/// Leaf/opaque nodes (primitives, `String`, glam's serde types,
/// anything with `ReflectDeserialize`) delegate to
/// `TypedReflectDeserializer` against that node's own
/// registration, so the full serde vocabulary works at the
/// leaves while STRUCT interiors stay partial-friendly.
///
/// This design sidesteps the glam tension outright: glam types
/// (Vec3/Quat/...) serialize as sequences, but their
/// `impl_reflect!` `TypeInfo` is a STRUCT with named x/y/z(/w)
/// fields — the struct-walk accepts `{"x": 1.0, "y": 2.0}`
/// WITHOUT any sequence translation, and `ReflectComponent::
/// insert`'s FromReflect/Default fallback merges the missing
/// fields. A serializer-first design would have demanded the
/// sequence form (glam's `Deserialize`) or a custom processor;
/// the type-info-first design needs neither. (Flagged in the
/// GREEN report as the spec's implied-but-unstated authoring
/// form ruling: map-form struct fields ARE the authoring
/// grammar; sequence forms stay valid at leaves via the
/// delegate.)
fn hydrate(
    registry: &TypeRegistry,
    registration: &bevy_reflect::TypeRegistration,
    json: &serde_json::Value,
) -> Result<Box<dyn PartialReflect>, String> {
    build_dynamic(registry, registration, registration.type_info(), json)
}

/// The `TypeInfo`-walk (see [`hydrate`]).
fn build_dynamic(
    registry: &TypeRegistry,
    registration: &bevy_reflect::TypeRegistration,
    info: &'static TypeInfo,
    json: &serde_json::Value,
) -> Result<Box<dyn PartialReflect>, String> {
    use serde_json::Value as J;
    let fq = info.type_path_table().path();
    match (info, json) {
        (TypeInfo::Struct(si), J::Object(map)) => {
            let mut dyns = DynamicStruct::default();
            dyns.set_represented_type(Some(info));
            for (key, sub) in map {
                let field = si
                    .field(key)
                    .ok_or_else(|| format!("'{fq}': unknown field `{key}`"))?;
                let sub_info = field
                    .type_info()
                    .ok_or_else(|| format!("'{fq}': field `{key}` has no type info"))?;
                // Nested types must be REGISTERED to recurse (their
                // TypeInfo lookup goes through the registry).
                let sub_reg = registry
                    .get_with_type_path(sub_info.type_path_table().path())
                    .ok_or_else(|| {
                        format!(
                            "'{fq}': nested field type '{}' is not registered",
                            sub_info.type_path_table().path()
                        )
                    })?;
                dyns.insert_boxed(
                    key,
                    build_dynamic(registry, sub_reg, sub_info, sub)
                        .map_err(|e| format!("'{fq}': {e}"))?,
                );
            }
            Ok(Box::new(dyns))
        }
        (TypeInfo::TupleStruct(ti), J::Object(map)) => {
            // Every key must be a canonical field index ("0", "1",
            // ...) below the field count, mirroring the struct
            // branch's unknown-field rejection: a misspelled or
            // out-of-range key would otherwise be silently dropped
            // and the seed would quietly not happen.
            for key in map.keys() {
                let valid = key
                    .parse::<usize>()
                    .is_ok_and(|i| i < ti.field_len() && i.to_string() == *key);
                if !valid {
                    return Err(match ti.field_len() {
                        0 => format!(
                            "'{fq}': unknown field `{key}` (the tuple struct has no fields)"
                        ),
                        n => format!(
                            "'{fq}': unknown field `{key}` (tuple-struct fields are keyed \
                             by index, \"0\" to \"{}\")",
                            n - 1
                        ),
                    });
                }
            }
            // Keys must also be contiguous from "0". A dynamic tuple
            // struct has no notion of a skipped index: `insert_boxed`
            // appends, so `{"1": v}` would land at index 0 and patch
            // (or build) the WRONG field, or fail a type check deep
            // in apply. Filling the gaps would need the live entity
            // (patch) or a Default (spawn); requiring the leading
            // fields keeps the authored value self-describing.
            let skipped: Vec<String> = (0..map.len())
                .map(|i| i.to_string())
                .filter(|k| !map.contains_key(k))
                .map(|k| format!("`{k}`"))
                .collect();
            if !skipped.is_empty() {
                return Err(format!(
                    "'{fq}': tuple-struct fields must be given in order from \"0\" \
                     with no gaps — missing {}",
                    skipped.join(", ")
                ));
            }
            let mut dynts = DynamicTupleStruct::default();
            dynts.set_represented_type(Some(info));
            for i in 0..ti.field_len() {
                let key = i.to_string();
                if let Some(sub) = map.get(key.as_str()) {
                    let sub_info = ti
                        .field_at(i)
                        .and_then(|f| f.type_info())
                        .ok_or_else(|| format!("'{fq}': field `{key}` has no type info"))?;
                    let sub_reg = registry
                        .get_with_type_path(sub_info.type_path_table().path())
                        .ok_or_else(|| {
                            format!(
                                "'{fq}': nested field type '{}' is not registered",
                                sub_info.type_path_table().path()
                            )
                        })?;
                    dynts.insert_boxed(
                        build_dynamic(registry, sub_reg, sub_info, sub)
                            .map_err(|e| format!("'{fq}': {e}"))?,
                    );
                }
            }
            Ok(Box::new(dynts))
        }
        (_info, json) => {
            // Leaves and non-object shapes: the serde delegate.
            // `ReflectDeserialize` machinery (primitives, String,
            // glam sequences) handles everything serializer-native;
            // derive(Reflect) types without serde fall back to the
            // typed-deserializer's own struct walk.
            let deserializer = TypedReflectDeserializer::new(registration, registry);
            let payload = json.to_string();
            let mut json_de = serde_json::Deserializer::from_str(&payload);
            use serde::de::DeserializeSeed as _;
            deserializer
                .deserialize(&mut json_de)
                .map_err(|e| format!("'{fq}': {e}"))
        }
    }
}

/// Apply the resolved entries against the post-Startup world
/// (call site: the driver, between frame 0 and tick 1).
///
/// Assumes `resolve_entries` already accepted the list (run-start
/// gate); the rejection arms here are world-content ones (gate 3)
/// that no registry check can judge: a patch selecting zero
/// entities, a patch naming a component some matched entity lacks,
/// or a patch on an immutable component. On any failure the FIRST
/// failing op aborts — temporal atomicity (sec. 13.4): earlier
/// entries stay written, but no SCORED frame ever observes a
/// partially-seeded world (tick 0 is never scored; the abort
/// lands before tick 1).
///
/// Produces the report's `ensured` block (state.rs types):
/// entries in authored order, resolved FULL type paths, the
/// spawned entity INDEX / patched count disclosure.
pub(crate) fn apply_entries(
    world: &mut World,
    resolved: &[ResolvedEntry],
    registry: &TypeRegistry,
) -> Result<crate::state::EnsuredBlock, String> {
    let mut echoes = Vec::with_capacity(resolved.len());
    for entry in resolved {
        match &entry.op {
            ResolvedOp::Spawn(components) => {
                let mut spawned = world.spawn_empty();
                for (comp, value) in components {
                    comp.reflect_component
                        .insert(&mut spawned, value.0.as_ref(), registry);
                }
                let idx = spawned.id().index().index() as u64;
                echoes.push(crate::state::EnsuredEntryEcho {
                    name: entry.name.clone(),
                    resolved: components
                        .iter()
                        .map(|(c, _)| c.type_path.clone())
                        .collect(),
                    entity: Some(crate::state::EnsuredEntityRef::Spawned(idx)),
                });
            }
            ResolvedOp::Resource { resource, value } => {
                write_resource(world, registry, &resource.type_path, value.0.as_ref())?;
                echoes.push(crate::state::EnsuredEntryEcho {
                    name: entry.name.clone(),
                    resolved: vec![resource.type_path.clone()],
                    entity: None,
                });
            }
            ResolvedOp::Patch { select, components } => {
                let mut matched: Vec<bevy_ecs::prelude::Entity> = world
                    .query::<(bevy_ecs::prelude::Entity, &bevy_ecs::prelude::Name)>()
                    .iter(world)
                    .filter_map(|(e, n)| (n.as_str() == select).then_some(e))
                    .collect();
                matched.sort_by_key(|e| e.index());
                if matched.is_empty() {
                    return Err(format!(
                        "ensure entry '{}': patch select '{}' matched zero \
                         entities — union-or-nothing (could not ensure)",
                        entry.name, select
                    ));
                }
                // Check every (entity, component) pair BEFORE writing
                // any: `ReflectComponent::apply` panics on a missing
                // or immutable component, which would surface as a
                // game crash instead of a scenario rejection, and a
                // half-applied entry is harder to reason about.
                for (comp, _) in components {
                    check_patchable(world, entry, select, comp, &matched)?;
                }
                for entity in &matched {
                    for (comp, value) in components {
                        comp.reflect_component
                            .apply(world.entity_mut(*entity), value.0.as_ref());
                    }
                }
                echoes.push(crate::state::EnsuredEntryEcho {
                    name: entry.name.clone(),
                    resolved: components
                        .iter()
                        .map(|(c, _)| c.type_path.clone())
                        .collect(),
                    entity: Some(crate::state::EnsuredEntityRef::PatchedCount(
                        matched.len() as u64
                    )),
                });
            }
        }
    }
    Ok(crate::state::EnsuredBlock {
        seed_frame: 1,
        entries: echoes,
    })
}

/// Reject a patch component that `ReflectComponent::apply` would
/// panic on: one some matched entity lacks (apply unwraps the
/// component borrow), or an immutable one (apply refuses to mutate
/// it). A patch only ever edits existing components; adding one is
/// a spawn's job.
fn check_patchable(
    world: &World,
    entry: &ResolvedEntry,
    select: &str,
    comp: &ResolvedComponent,
    matched: &[bevy_ecs::prelude::Entity],
) -> Result<(), String> {
    let lacking = matched
        .iter()
        .filter(|e| !world.entity(**e).contains_type_id(comp.type_id))
        .count();
    if lacking > 0 {
        return Err(format!(
            "ensure entry '{}': patch select '{}' matched {} entit{} of which \
             {lacking} lack{} component '{}' — a patch edits existing \
             components only (spawn adds new ones)",
            entry.name,
            select,
            matched.len(),
            if matched.len() == 1 { "y" } else { "ies" },
            if lacking == 1 { "s" } else { "" },
            comp.type_path
        ));
    }
    // Every matched entity holds the component, so its id is
    // registered in this world.
    let mutable = world
        .components()
        .get_valid_id(comp.type_id)
        .and_then(|cid| world.components().get_info(cid))
        .is_none_or(|info| info.mutable());
    if !mutable {
        return Err(format!(
            "ensure entry '{}': component '{}' is immutable and cannot be \
             patched",
            entry.name, comp.type_path
        ));
    }
    Ok(())
}

/// Write a reflected resource: locate the resource's component-id
/// shadow entity and apply the dynamic value to it (bevy 0.20
/// resource reflection rides ReflectComponent on the resource
/// entity — `World::resource_entities().get(cid)` is the shadow
/// holder). The un-initialized case (a game that never
/// `init_resource`'d the type) rejects loudly: a placeholder
/// write the game never opted into would race the game's own
/// initialization anyway.
fn write_resource(
    world: &mut World,
    registry: &TypeRegistry,
    type_path: &str,
    value: &dyn PartialReflect,
) -> Result<(), String> {
    let registration = registry.get_with_type_path(type_path).ok_or_else(|| {
        format!("internal: resource '{type_path}' lost its registration between resolve and apply")
    })?;
    let reflect_component = registration.data::<ReflectComponent>().ok_or_else(|| {
        format!("internal: resource '{type_path}' lost its ReflectComponent data")
    })?;
    let Some(cid) = world.components().get_valid_id(registration.type_id()) else {
        return Err(format!(
            "resource '{type_path}' was never initialized in this world — the game \
             must init_resource it (or derive Resource with #[reflect(Resource)]) \
             before ensure can write it"
        ));
    };
    let res_entity = world
        .resource_entities()
        .get(cid)
        .ok_or_else(|| format!("resource '{type_path}' has no backing entity"))?;
    reflect_component.apply(world.entity_mut(res_entity), value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::Component;
    use bevy_reflect::Reflect;

    /// No `Default`, no `FromWorld`: only a complete value can build it.
    #[derive(Component, Reflect)]
    #[reflect(Component, no_auto_register)]
    struct UtNoDefault {
        ut_a: u32,
        ut_b: f32,
    }

    /// Same shape with `#[reflect(Default)]`: partial spawns fill from it.
    #[derive(Component, Reflect, Default)]
    #[reflect(Component, Default, no_auto_register)]
    struct UtWithDefault {
        ut_a: u32,
        ut_b: f32,
    }

    /// A newtype component: its only field is keyed "0".
    #[derive(Component, Reflect)]
    #[reflect(Component, no_auto_register)]
    struct UtHealth(u32);

    /// A two-field tuple struct of different types: a key landing on
    /// the wrong index is observable (and type-mismatched).
    #[derive(Component, Reflect, Default)]
    #[reflect(Component, Default, no_auto_register)]
    struct UtStats(u32, f32);

    fn registry() -> TypeRegistry {
        let mut registry = TypeRegistry::new();
        registry.register::<UtStats>();
        registry.register::<UtNoDefault>();
        registry.register::<UtWithDefault>();
        registry.register::<UtHealth>();
        registry
    }

    fn spec(entries: serde_json::Value) -> EnsureSpec {
        serde_json::from_value(serde_json::json!({ "entries": entries }))
            .expect("ensure spec parses")
    }

    /// The run-start form: `None` when every entry resolves.
    fn run_start_error(spec: &EnsureSpec) -> Option<String> {
        resolve_entries(spec, &registry()).err()
    }

    #[test]
    fn ensure_partial_spawn_without_default_is_rejected_at_lint_and_run_start() {
        let spec = spec(serde_json::json!([
            {"name": "half", "op": {"spawn": {"components": {"UtNoDefault": {"ut_a": 1}}}}}
        ]));
        let err = run_start_error(&spec).expect("partial spawn must be rejected at run start");
        assert!(
            err.contains("'half'") && err.contains("`ut_b`") && !err.contains("`ut_a`"),
            "rejection must name the entry and only the missing field: {err}"
        );
        #[cfg(feature = "takeover")]
        {
            let findings = lint_resolve_findings(&spec, &registry());
            assert_eq!(findings, vec![err], "lint must report the same rejection");
        }
    }

    #[test]
    fn ensure_complete_or_defaultable_spawns_and_partial_patches_resolve() {
        let spec = spec(serde_json::json!([
            {"name": "full", "op": {"spawn": {"components":
                {"UtNoDefault": {"ut_a": 1, "ut_b": 2.0}}}}},
            {"name": "defaulted", "op": {"spawn": {"components":
                {"UtWithDefault": {"ut_a": 1}}}}},
            {"name": "patched", "op": {"patch": {"select": "Anything", "components":
                {"UtNoDefault": {"ut_b": 2.0}}}}}
        ]));
        assert_eq!(run_start_error(&spec), None);
    }

    #[test]
    fn ensure_tuple_struct_rejects_non_index_and_out_of_range_keys() {
        for (name, value, needle) in [
            ("named", serde_json::json!({"value": 5}), "`value`"),
            ("out_of_range", serde_json::json!({"1": 5}), "`1`"),
            ("padded", serde_json::json!({"00": 5}), "`00`"),
        ] {
            let spec = spec(serde_json::json!([
                {"name": name, "op": {"patch": {"select": "Anything",
                    "components": {"UtHealth": value}}}}
            ]));
            let err = run_start_error(&spec)
                .unwrap_or_else(|| panic!("key {needle} on a newtype must be rejected"));
            assert!(
                err.contains(&format!("'{name}'")) && err.contains(needle),
                "rejection must name the entry and the bad key: {err}"
            );
        }
        let ok = spec(serde_json::json!([
            {"name": "indexed", "op": {"spawn": {"components": {"UtHealth": {"0": 5}}}}}
        ]));
        assert_eq!(run_start_error(&ok), None);
    }

    #[test]
    fn ensure_tuple_struct_rejects_sparse_keys_for_patch_and_spawn() {
        for op in ["patch", "spawn"] {
            let body = if op == "patch" {
                serde_json::json!({"patch": {"select": "Anything",
                    "components": {"UtStats": {"1": 2.5}}}})
            } else {
                serde_json::json!({"spawn": {"components": {"UtStats": {"1": 2.5}}}})
            };
            let spec = spec(serde_json::json!([{"name": "sparse", "op": body}]));
            let err = run_start_error(&spec)
                .unwrap_or_else(|| panic!("sparse tuple key must be rejected for {op}"));
            assert!(
                err.contains("'sparse'") && err.contains("missing `0`"),
                "{op}: rejection must name the entry and the skipped index: {err}"
            );
        }
    }

    #[test]
    fn ensure_tuple_struct_prefix_patch_writes_the_authored_fields() {
        let registry = registry();
        let spec = spec(serde_json::json!([
            {"name": "both", "op": {"patch": {"select": "Body",
                "components": {"UtStats": {"0": 7, "1": 2.5}}}}},
            {"name": "lead", "op": {"patch": {"select": "Body",
                "components": {"UtStats": {"0": 9}}}}}
        ]));
        let resolved = resolve_entries(&spec, &registry).expect("contiguous keys resolve");
        let mut world = World::new();
        let body = world
            .spawn((bevy_ecs::prelude::Name::new("Body"), UtStats(1, 0.5)))
            .id();
        apply_entries(&mut world, &resolved, &registry).expect("patches apply");
        let stats = world.get::<UtStats>(body).expect("component kept");
        assert_eq!((stats.0, stats.1), (9, 2.5));
    }
}
