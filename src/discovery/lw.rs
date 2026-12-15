//! Declared-tier reader for Leafwing Input Manager 0.22 (Bevy ^0.20)
//! — the D1-d "declared tier".
//!
//! Three cooperating capabilities, one module:
//!
//! 1. **Reader** ([`read_declared`]): enumerate EVERY `InputMap` in a
//!    running game — RON-loaded and code-built alike — through pure
//!    reflection (registry walk + `ReflectComponent`), WITHOUT a
//!    Leafwing dependency in this crate. The concrete binding type
//!    behind `Box<dyn Buttonlike>` is opaque to reflection, so key
//!    names are recovered from the box's `ReflectSerialize` data:
//!    Leafwing serializes dyn user inputs as typetagged JSON
//!    (`{"KeyCode":"KeyJ"}`, `{"ButtonlikeChord":[...]}`), and the
//!    typetag + payload normalize into the same canonical key-name
//!    space the probe sweep uses ([`normalize_key_name`]).
//! 2. **Intent-tap** ([`tap_manager_pipeline`]): correlate, per
//!    frame, the keys the driver actually pressed with the actions
//!    that fired in every `ActionState`. A binding whose press
//!    correlated with a firing earns `manager_pipeline_ok` — WIRING
//!    liveness ONLY, never game liveness (the game may ignore a
//!    fired action; that distinction is the product's honesty spine
//!    and is never blurred here).
//! 3. **Reconciliation** ([`reconcile`]): cross-grade the declared
//!    set against the measured draft surface. Exactly one
//!    alarm-grade outcome exists — `DeclaredButDead` — and it fires
//!    only for bindings with NO mitigating evidence (see
//!    [`reconcile`] for the full discipline).
//!
//! The library never links Leafwing: the module matches registrations
//! by type-path prefix
//! (`leafwing_input_manager::input_map::InputMap<`,
//! `...action_state::ActionState<`) and walks reflected values. All
//! LW knowledge is empirical, pinned by the reflection-contract
//! test in the known_answer fixture
//! (`tests/lw_reflection_contracts.rs`).

use bevy_ecs::reflect::ReflectComponent;
use bevy_ecs::world::World;
use bevy_reflect::{PartialReflect, ReflectRef, ReflectSerialize};

use crate::scenario::{normalize_chord_members, normalize_key_name};

/// Type-path prefix of Leafwing's `InputMap<A>` registrations.
const INPUT_MAP_PREFIX: &str = "leafwing_input_manager::input_map::InputMap";
/// Type-path prefix of Leafwing's `ActionState<A>` registrations.
const ACTION_STATE_PREFIX: &str = "leafwing_input_manager::action_state::ActionState";

/// Normalize an `ActionState<A>` component type path to the
/// `InputMap<A>` spelling. Declaration rows are keyed by the map
/// they came from (`input_map::InputMap<A>`), but the tap walks
/// `ActionState<A>` components — the SAME `A` in a
/// [`Buttonlike`](https://docs.rs/leafwing-input-manager) setup,
/// enforced by LW's `#[require(...)]` — so translating the path
/// gives both sides one join key. Without this the join never
/// matches and every `pressed_frames` stays 0 (pure-reflection
/// symmetry: no Leafwing types are linked into this crate).
fn action_state_path_as_map(path: &str) -> String {
    path.replacen("action_state::ActionState", "input_map::InputMap", 1)
}

/// One declared (action, input) binding read from the game's
/// `InputMap`s.
///
/// Serializable so it can ride a `PlaytestReport` field out of
/// probe-child processes (the parent reconciles later, without the
/// child's world).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct LwDeclaration {
    /// Label of the `Actionlike` variant (the enum variant name,
    /// e.g. `"Jump"`).
    pub action: String,
    /// NORMALIZED key name — same string space as the sweep's
    /// surface entries, so reconciliation joins on equality.
    pub input: String,
    /// Concrete input kind's short type name (typetag), e.g.
    /// `"KeyCode"`, `"MouseButton"`, `"ButtonlikeChord"`.
    pub input_kind: String,
    /// This binding participates in an LW chord
    /// (`ButtonlikeChord`): firing requires ALL members held.
    /// Chord members are expected single-key probe misses — the
    /// reconcile never alarms on them.
    pub chord: bool,
    /// The members of the chord this row belongs to, canonical key
    /// names in binding order — `None` for a solo binding. Shared
    /// by every member row of one chord, so the group stays
    /// together however the rows are sorted or aggregated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chord_group: Option<Vec<String>>,
    /// The chord's RAW member count as the game declared it — the
    /// binding's member-array length BEFORE normalization dedupes
    /// it. Leafwing keeps a `ButtonlikeChord([KeyS, KeyS])` at len 2
    /// (`clashes_with` culls `Simple(KeyS)` under PrioritizeLongest),
    /// while the normalized group collapses to `[KeyS]` — the clash
    /// model needs the raw count to see the chord the way Leafwing
    /// does. `0` for solo rows and incomplete chords (no group to
    /// protect).
    #[serde(default)]
    pub chord_raw_len: usize,
    /// The `Actionlike` type's full type path (which map this row
    /// came from — multiple Actionlike types may coexist).
    pub action_map: String,
}

/// Observed runtime stats for one (action-map, action) PAIR — not
/// per binding — accumulated across a whole run by the tap pass.
/// Multiple declared bindings of the same action share one row;
/// which specific bindings saw driver presses is retained in
/// [`LwTapStats::pressed_inputs`] so the reconcile can attribute
/// alarm evidence to the binding that was actually pressed.
///
/// `pressed_frames` counts frames the driver pressed ANY declared
/// binding of the action (any `ButtonInput` transition to pressed
/// at that frame, post-update); `fired` counts frames the action
/// fired (`ButtonState::JustPressed` in ANY `ActionState` of that
/// action-map) — mirroring Leafwing's public `just_pressed()`
/// semantics, which report NOTHING for disabled actions even
/// though the raw state datum still ticks.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LwTapStats {
    pub action: String,
    pub action_map: String,
    /// Frames the driver pressed this input. Inflated per
    /// `ActionState` instance (per-player map clones each yield
    /// one increment) — diagnostic only; alarm gates never read
    /// this counter (they read `pressed_inputs` and `disabled`).
    pub pressed_frames: u64,
    /// The specific declared bindings (canonical input names) the
    /// driver was OBSERVED pressing on at least one frame. Splits
    /// the action-scoped `pressed_frames` evidence down to per-
    /// binding proof: a binding never pressed earns no alarm arm,
    /// even when a sibling binding was (multi-binding false-positive
    /// guard, HIGH-1). Empty iff `pressed_frames == 0`.
    #[serde(default)]
    pub pressed_inputs: std::collections::BTreeSet<String>,
    /// Frames the action fired under tap observation.
    pub fired_frames: u64,
    /// `true` when ANY observed `ActionState` of this action-map
    /// carried this action's `disabled` flag at ANY tapped frame —
    /// sticky for the whole run (a later re-enable never clears it).
    /// The reconcile treats the flag as evidence, never verdict: an
    /// action that FIRED despite the sticky flag overrides it (see
    /// [`reconcile`]'s alarm discipline).
    pub disabled: bool,
}

/// Count the `InputMap` components currently in the world, per
/// registered map type. CHEAP (a registry walk plus a per-entity
/// component probe, no serialization) — the driver's unlatched poll
/// uses it to spot a map spawning or despawning BETWEEN frames, so a
/// keyboard `InputMap` appearing after a kept pad-only read is
/// re-read the frame it appears, not 32 frames later. The count is
/// per TYPE PATH (distinct action-map generics are distinct maps);
/// a per-player clone counts once per entity, which is fine for
/// spawn/despawn detection (the count CHANGES when the clone set
/// changes too).
pub fn input_map_count(world: &World) -> usize {
    let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
        return 0;
    };
    let registry = registry_arc.0.read();
    let mut total = 0;
    for type_reg in registry.iter() {
        if !type_reg
            .type_info()
            .type_path()
            .starts_with(INPUT_MAP_PREFIX)
        {
            continue;
        }
        let Some(reflect_component) = type_reg.data::<ReflectComponent>() else {
            continue;
        };
        for entity_ref in world.iter_entities() {
            if reflect_component.reflect(entity_ref).is_some() {
                total += 1;
            }
        }
    }
    total
}

/// Read every declared binding from every `InputMap` in the world.
/// RON-loaded and code-built maps are indistinguishable by design:
/// both are the same reflected component. Returns rows sorted by
/// every field (the derived `Ord`) for deterministic serialization
/// and duplicate-free clones — see `sort_dedup_rows`.
/// Empty when the game does not use (or has not yet spawned) Leafwing
/// state.
pub fn read_declared(world: &World) -> Vec<LwDeclaration> {
    let mut rows: Vec<LwDeclaration> = Vec::new();
    let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
        return rows;
    };
    let registry = registry_arc.0.read();

    for type_reg in registry.iter() {
        if !type_reg
            .type_info()
            .type_path()
            .starts_with(INPUT_MAP_PREFIX)
        {
            continue;
        }
        let Some(reflect_component) = type_reg.data::<ReflectComponent>() else {
            continue;
        };

        for entity_ref in world.iter_entities() {
            let Some(map) = reflect_component.reflect(entity_ref) else {
                continue;
            };
            let action_map = type_reg.type_info().type_path().to_string();
            collect_map(
                world,
                &registry,
                map as &dyn PartialReflect,
                &action_map,
                &mut rows,
            );
        }
    }

    sort_dedup_rows(&mut rows);
    rows
}

/// Sort declaration rows into their canonical order and drop
/// duplicates. Two entities often share one `InputMap` (per-player
/// clones): their rows are IDENTICAL, and a sort that ignores any
/// field (`chord` separates a solo row from an incomplete-chord row
/// of the same action/input, `chord_group` says which members a row
/// belongs to) can leave the copies NON-adjacent — `dedup` then
/// only removes adjacent ones and both survive, doubling the
/// reconciliation's entries, residues and alarms. The sort key is
/// therefore every field of the row: the derived `Ord` (field
/// declaration order).
fn sort_dedup_rows(rows: &mut Vec<LwDeclaration>) {
    rows.sort();
    rows.dedup();
}

/// Walk one reflected `InputMap`'s `buttonlike_map` into declaration
/// rows.
fn collect_map(
    world: &World,
    registry: &bevy_reflect::TypeRegistry,
    map: &dyn PartialReflect,
    action_map: &str,
    rows: &mut Vec<LwDeclaration>,
) {
    let ReflectRef::Struct(s) = map.reflect_ref() else {
        return;
    };
    let Some(binding_map) = s.field("buttonlike_map") else {
        return;
    };
    let ReflectRef::Map(binding_map) = binding_map.reflect_ref() else {
        return;
    };
    for kv in binding_map.iter() {
        let (key, value) = kv;
        let ReflectRef::Enum(action_enum) = key.reflect_ref() else {
            continue;
        };
        let action = action_enum.variant_name().to_string();
        let ReflectRef::List(bindings) = value.reflect_ref() else {
            continue;
        };
        for i in 0..bindings.len() {
            let Some(item) = bindings.get(i) else {
                continue;
            };
            extract_binding(world, registry, item, &action, action_map, rows);
        }
    }
}

/// Recover (input, chord) from one opaque `Box<dyn Buttonlike>` via
/// its serialized typetag.
fn extract_binding(
    world: &World,
    registry: &bevy_reflect::TypeRegistry,
    item: &dyn PartialReflect,
    action: &str,
    action_map: &str,
    rows: &mut Vec<LwDeclaration>,
) {
    // Re-serialize the single opaque box: ReflectSerialize data is
    // installed on the `Box<dyn Buttonlike>` REGISTRATION by LW's
    // trait_serde glue; the value serializes as
    // {"ConcreteType": payload}.
    let Some(as_reflect) = item.try_as_reflect() else {
        return;
    };
    let Some(registration) = registry.get_with_type_path(item.reflect_type_path()) else {
        return;
    };
    let Some(serial) = registration.data::<ReflectSerialize>() else {
        return;
    };
    let serializable = serial.get_serializable(as_reflect);
    let Ok(json) = serde_json::to_string(&*serializable) else {
        return;
    };
    // (The dependency is dev-only in spirit; serde_json is a real
    // dependency of the harness — it serializes reports — so reuse.)

    parse_typetag(&json, action, action_map, rows);

    let _ = world; // reserved: gamepad-associated bindings (D2+)
}

/// Parse typetagged JSON `{"<Kind>": payload}` into declaration
/// rows. Chords fan out to one row per member, flagged `chord` and
/// carrying the whole member list in `chord_group`; gamepad
/// bindings become rows whose `input_kind` says so.
fn parse_typetag(json: &str, action: &str, action_map: &str, rows: &mut Vec<LwDeclaration>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return;
    };
    let Some(obj) = value.as_object() else { return };
    // Typetag is a single-key map: {"ConcreteShortPath": payload}.
    let Some((kind, payload)) = obj.iter().next() else {
        return;
    };
    let input_kind = kind.clone();

    match input_kind.as_str() {
        "ButtonlikeChord" => {
            // Payload: array of member typetags.
            let Some(members) = payload.as_array() else {
                return;
            };
            // The group, decoded once: canonical names, normalized
            // to the ONE chord form (modifiers first) so the same
            // chord from a differently-ordered binding — or from the
            // source scan — dedupes to one candidate downstream.
            // ALL members must name themselves as Key or Mouse — one
            // that cannot (a pad button, a virtual axis, an
            // unemittable key, Super) leaves the chord incomplete,
            // and an incomplete chord never publishes a group
            // (chord_group None): a partial list would be a key
            // chord that can never fire.
            let mut group: Vec<String> = Vec::new();
            let mut complete = true;
            for member in members {
                let Some(obj) = member.as_object() else {
                    complete = false;
                    break;
                };
                let Some((member_kind, member_payload)) = obj.iter().next() else {
                    complete = false;
                    break;
                };
                match decode_payload(member_kind, member_payload) {
                    Some(DecodedInput::Key(name)) | Some(DecodedInput::Mouse(name)) => {
                        group.push(name);
                    }
                    // Pad members and unknown kinds keep their own
                    // rows below, never a partial key group.
                    _ => {
                        complete = false;
                        break;
                    }
                }
            }
            let group = complete.then(|| normalize_chord_members(&group));
            // The RAW member count as the game declared it (BEFORE
            // normalization dedupes): Leafwing keeps a duplicate
            // member chord at its binding length, and the clash
            // model must see that len. Only complete chords publish
            // it — an incomplete chord has no group to protect.
            let chord_raw_len = if complete { members.len() } else { 0 };
            for member in members {
                let Some(obj) = member.as_object() else {
                    continue;
                };
                let Some((member_kind, member_payload)) = obj.iter().next() else {
                    continue;
                };
                match decode_payload(member_kind, member_payload) {
                    Some(DecodedInput::Key(input)) | Some(DecodedInput::Mouse(input)) => {
                        rows.push(LwDeclaration {
                            action: action.to_string(),
                            input,
                            input_kind: member_kind.clone(),
                            chord: true,
                            chord_group: group.clone(),
                            chord_raw_len,
                            action_map: action_map.to_string(),
                        });
                    }
                    // A chord holding a gamepad button: a row of its
                    // own, `chord` true (a single-button press
                    // cannot satisfy it) but never a key group.
                    Some(DecodedInput::PadButton(input)) => {
                        rows.push(LwDeclaration {
                            action: action.to_string(),
                            input,
                            input_kind: member_kind.clone(),
                            chord: true,
                            chord_group: None,
                            chord_raw_len: 0,
                            action_map: action_map.to_string(),
                        });
                    }
                    None => {}
                }
            }
        }
        kind => match decode_payload(kind, payload) {
            Some(DecodedInput::Key(input)) | Some(DecodedInput::Mouse(input)) => {
                rows.push(LwDeclaration {
                    action: action.to_string(),
                    input,
                    input_kind: kind.to_string(),
                    chord: false,
                    chord_group: None,
                    chord_raw_len: 0,
                    action_map: action_map.to_string(),
                });
            }
            // Solo gamepad bindings: kept as pad evidence rows.
            Some(DecodedInput::PadButton(input)) => {
                rows.push(LwDeclaration {
                    action: action.to_string(),
                    input,
                    input_kind: kind.to_string(),
                    chord: false,
                    chord_group: None,
                    chord_raw_len: 0,
                    action_map: action_map.to_string(),
                });
            }
            None => {}
        },
    }
}

/// A decoded binding payload: the name, and which input space it
/// belongs to. Mouse names must never join the key space (the key
/// normalizer's "left" spelling means ArrowLeft), and pad names
/// join neither — they collect into the pad evidence instead.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DecodedInput {
    Key(String),
    Mouse(String),
    PadButton(String),
}

/// Normalize a serialised input payload into the sweep's canonical
/// name spaces. Returns `None` for kinds outside the reader's scope
/// (virtual axes, unrecognized kinds).
fn decode_payload(kind: &str, payload: &serde_json::Value) -> Option<DecodedInput> {
    let raw = match payload {
        serde_json::Value::String(s) => s.as_str(),
        _ => return None,
    };
    // KeyCode serializes as the bare variant name ("KeyJ") and
    // joins the canonical KEY space via normalize_key_name.
    // MouseButton also serializes as the bare variant name
    // ("Left"/"Right"/"Middle"/"Back"/"Forward") but must join the
    // sweep's MOUSE-button name space instead — never
    // normalize_key_name, whose "left" spelling collides with
    // ArrowLeft. Mouse payloads branch by kind here precisely so
    // they never enter the key-normalization path.
    // Gamepad bindings serialize the same way ("South",
    // "LeftStickX"): kept as pad evidence with the kind saying so.
    // ModifierKey serializes as the bare variant name too —
    // `ButtonlikeChord::modified(ModifierKey::Control, KeyCode::KeyS)`
    // is LW's usual chord form — and names the Left key of its
    // pair, the same convention an authored chord uses.
    match kind {
        "KeyCode" => normalize_key_name(raw).map(|k| DecodedInput::Key(k.to_string())),
        "MouseButton" => crate::scenario::normalize_mouse_button_name(raw)
            .map(|m| DecodedInput::Mouse(m.to_string())),
        "GamepadButton" => decode_pad_name(raw, crate::scenario::KNOWN_GAMEPAD_BUTTONS)
            .map(|n| DecodedInput::PadButton(n.to_string())),
        "ModifierKey" => modifier_key_name(raw).map(|k| DecodedInput::Key(k.to_string())),
        _ => None,
    }
}

/// The canonical key name a serialized `ModifierKey` variant stands
/// for: the Left key of the pair (`ButtonlikeChord::modified` puts
/// one in a chord as a whole-pair modifier). `Super` is NOT among
/// them: neither the canonical key space (`normalize_key_name`) nor
/// the writers know `SuperLeft`, so a Super binding is unemittable
/// — its chords stay incomplete and it never becomes a solo row,
/// exactly like any other name the harness cannot press.
fn modifier_key_name(variant: &str) -> Option<&'static str> {
    match variant {
        "Control" => Some("ControlLeft"),
        "Shift" => Some("ShiftLeft"),
        "Alt" => Some("AltLeft"),
        _ => None,
    }
}

/// Canonical pad name for a serialized Rust enum variant spelling
/// (`"LeftStickX"`, `"DPadUp"`): the scenario's canonical names are
/// snake_case, the serialized spelling is CamelCase, so the match
/// ignores case and underscores both. `None` outside the scriptable
/// universe (`Other(3)`, vendor variants).
fn decode_pad_name<'a>(variant: &str, known: &[&'a str]) -> Option<&'a str> {
    let squeeze = |s: &str| -> String {
        s.bytes()
            .filter(|b| *b != b'_')
            .map(|b| b.to_ascii_lowercase() as char)
            .collect()
    };
    let squeezed = squeeze(variant);
    known.iter().copied().find(|name| squeeze(name) == squeezed)
}

/// A Leafwing declaration row is PAD EVIDENCE ONLY when its kind
/// says so (a gamepad binding the reader keeps for the pad tier):
/// such a row never enters the tap's press join, the reconcile's
/// entries or its alarms — the pad was never driven, so graded
/// surface entries, retracted-residue claims or `DeclaredButDead`
/// verdicts on it would be fabricated. The tap and reconcile were
/// key/mouse-only before pad rows existed; this keeps them so.
pub fn is_pad_row(decl: &LwDeclaration) -> bool {
    decl.input_kind == "GamepadButton"
}

/// One clashing chord group: the reader's NORMALIZED member list,
/// plus the input count LEAFWING assigns it. The two differ for
/// `ModifierKey` members: LW's `ButtonlikeChord::decompose` expands
/// each one into BOTH physical sides (`ModifierKey::Control` = [
/// ControlLeft, ControlRight]), so a modifier member counts as TWO
/// inputs — `ButtonlikeChord::from_single(ModifierKey::Shift)` is a
/// 2-input chord to `clashes_with`, and it DOES suppress
/// Sprint = ShiftLeft despite the normalized list holding one name.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ClashGroup {
    /// The normalized member names (modifiers first) the reader
    /// publishes — what `chord_group` on the rows spells.
    members: Vec<String>,
    /// Leafwing's decomposed input count: every member contributes
    /// 1, a `ModifierKey` member contributes 2.
    len: usize,
}

/// The CLASH-SUPPRESSION groups for one (action map, ACTION) pair:
/// the member lists of OTHER actions' chords in that map — whatever
/// the members' kinds (a solo KeyCode can be a chord's modifier
/// neighbour, a solo ModifierKey a chord's modifier). Leafwing's
/// `PrioritizeLongest` suppresses the shorter action on frames
/// where the longer chord is FULLY HELD, so a press of the shorter
/// action's solo key on such a frame must not be credited (nor its
/// silence treated as dead wiring) — while the same key tapped
/// ALONE still credits normally and can still prove death.
///
/// Mirrors Leafwing's own clash rules exactly:
/// - an action never clashes with ITSELF (`resolve_clash` skips
///   same-action pairs, `Simple vs Simple` — so the action's OWN
///   chord groups never exempt its solo bindings: Save bound to
///   KeyS and Ctrl+S keeps its press-never-fired alarm);
/// - a "chord" of fewer than TWO decomposed inputs is not a chord
///   (`clashes_with` requires `group.len() > 1` on the DECOMPOSED
///   list — `ButtonlikeChord::from_single(KeyS)` and a
///   duplicate-member group normalized down to one key suppress
///   nothing, while `from_single(ModifierKey::Shift)` decomposes to
///   [ShiftLeft, ShiftRight] and suppresses).
///
/// Two actions declaring the SAME normalized group with different
/// member kinds keep the largest decomposed count: the clash exists
/// if ANY declaration of that group decomposes past one input.
///
/// KNOWN LIMIT (chords with unmodeled members): a chord holding a
/// member the reader does not model (gamepad buttons, sticks, axes,
/// scroll and mouse-motion directions) publishes no group
/// (`chord_group: None` — the held set has no state for such
/// members, so a partial group could never be tested for held-ness
/// anyway), yet Leafwing still suppresses a solo keyboard row
/// through it (Combo = [ControlLeft, GamepadButton::South]
/// suppresses Shoot = ControlLeft while the pad combo is held;
/// Zoom = [ControlLeft, MouseScrollDirection::Up] suppresses it
/// during the ctrl+wheel). The clash model above cannot see such
/// chords, so the tap applies a BOUNDED rule instead —
/// [`unmodeled_chord_member_inputs`]: presses of solo rows whose
/// input is a keyboard/mouse member of ANY incomplete chord in the
/// map are never credited (no press credit, no dead alarm; the
/// binding just goes unproven). Pad-vs-pad and axis clashes stay
/// out of scope, as before.
fn chord_clash_groups(
    declared: &[LwDeclaration],
    action_map: &str,
    action: &str,
) -> Vec<ClashGroup> {
    // Per (action, group): each member's Leafwing input count. Rows
    // of the SAME action and group are the member rows of one chord
    // binding, so their counts SUM to the binding's decomposed len.
    // The binding's RAW member count rides along separately: a
    // duplicate-member chord (`ButtonlikeChord([KeyS, KeyS])` keeps
    // only ONE member row after dedup) must still count as the
    // two-input chord Leafwing sees, so the len is the MAX of the
    // decomposed sum and the raw count.
    let mut per_binding: std::collections::BTreeMap<
        (String, Vec<String>),
        std::collections::BTreeMap<String, usize>,
    > = Default::default();
    let mut per_binding_raw: std::collections::BTreeMap<(String, Vec<String>), usize> =
        Default::default();
    for decl in declared {
        if decl.action_map != action_map || decl.action == action {
            continue;
        }
        if let Some(group) = &decl.chord_group {
            let count = if decl.input_kind == "ModifierKey" {
                2
            } else {
                1
            };
            per_binding
                .entry((decl.action.clone(), group.clone()))
                .or_default()
                .insert(decl.input.clone(), count);
            let raw_slot = per_binding_raw
                .entry((decl.action.clone(), group.clone()))
                .or_insert(0);
            *raw_slot = (*raw_slot).max(decl.chord_raw_len);
        }
    }
    // Merge bindings sharing a normalized group; the clash is the
    // MAXIMUM len any declaration of that group reaches — the
    // decomposed sum or the raw count, whichever is larger.
    let mut merged: std::collections::BTreeMap<Vec<String>, usize> = Default::default();
    for (key, members) in per_binding {
        let decomposed: usize = members.into_values().sum();
        let raw = per_binding_raw.get(&key).copied().unwrap_or(0);
        let len = decomposed.max(raw);
        let slot = merged.entry(key.1).or_insert(0);
        *slot = (*slot).max(len);
    }
    merged
        .into_iter()
        .filter(|(_, len)| *len > 1)
        .map(|(members, len)| ClashGroup { members, len })
        .collect()
}

/// The KEYBOARD/MOUSE members of every chord left INCOMPLETE in an
/// action map — a member the reader does not model (gamepad buttons,
/// sticks, axes, scroll and mouse-motion directions) breaks the
/// chord without leaving a row, and the group is never published.
/// Leafwing still suppresses a solo keyboard row through such a
/// chord while it is held (Zoom = [ControlLeft, MouseScrollDirection:
/// Up] suppresses Shoot = ControlLeft during the ctrl+wheel), so
/// crediting that press would arm a false pressed-never-fired alarm.
/// The tap therefore NEVER credits presses of solo rows whose input
/// sits in this set — no credit, no alarm, the binding goes
/// unproven. Members of the chord's OWN action count too: the group
/// is unpublished, so the own-action carve-out the clash model has
/// cannot apply here. Pad-vs-pad and axis clashes remain out of
/// scope.
fn unmodeled_chord_member_inputs(
    declared: &[LwDeclaration],
    action_map: &str,
) -> std::collections::BTreeSet<String> {
    // Every non-pad row of an INCOMPLETE chord — `chord` set, no
    // group — is one of that chord's keyboard/mouse members, the
    // only shape `chord && chord_group.is_none()` produces on a
    // non-pad row. Whatever broke the chord (a pad button, a stick,
    // an axis, a scroll or motion direction — dropped by
    // `decode_payload` without a row; an unemittable key), the key
    // members all look the same here and all claim the no-credit
    // set.
    let mut members: std::collections::BTreeSet<String> = Default::default();
    for decl in declared {
        if decl.action_map == action_map
            && decl.chord
            && decl.chord_group.is_none()
            && !is_pad_row(decl)
        {
            members.insert(decl.input.clone());
        }
    }
    members
}

/// Whether Leafwing's clash strategy is `PrioritizeLongest` in this
/// world: read the reflected `ClashStrategy` resource, if the game
/// registered and inserted one (Leafwing itself ships the type
/// without `Reflect`, so a registration only exists when a game
/// registered a reflected stand-in — the lookup is by TYPE PATH, so
/// any such registration is honored). Absent (most games), the
/// strategy is Leafwing's default — `PrioritizeLongest` — so
/// suppression applies; `PressAll` never suppresses the shorter
/// action, so under it no press credit is withheld and no silence
/// excused. Any unrecognizable reading (registered but not a
/// resource, unknown variant) falls back to the default,
/// conservative about alarms: suppress, like the default strategy
/// does.
fn clash_strategy_prioritize_longest(world: &World, registry: &bevy_reflect::TypeRegistry) -> bool {
    clash_strategy_enables_suppression(
        world,
        registry,
        "leafwing_input_manager::clashing_inputs::ClashStrategy",
    )
}

/// The strategy lookup, parameterized by type path so the test can
/// drive it with a reflected stand-in under its own path. Same
/// fallback ladder as the public wrapper above.
fn clash_strategy_enables_suppression(
    world: &World,
    registry: &bevy_reflect::TypeRegistry,
    type_path: &str,
) -> bool {
    let Some(type_reg) = registry.get_with_type_path(type_path) else {
        return true; // not registered: the default strategy applies
    };
    // Reading goes through the resource's component registration
    // (Bevy's reflected-resource route: the resource entity).
    let Some(reflect_component) = type_reg.data::<bevy_ecs::reflect::ReflectComponent>() else {
        return true;
    };
    let Some(component_id) = world.components().get_valid_id(type_reg.type_id()) else {
        return true; // registered but never inserted: default applies
    };
    let Some(resource_entity) = world.resource_entities().get(component_id) else {
        return true;
    };
    let Some(value) = world
        .get_entity(resource_entity)
        .ok()
        .and_then(|e| reflect_component.reflect(e))
    else {
        return true; // inserted then removed: default applies
    };
    match value.reflect_ref() {
        bevy_reflect::ReflectRef::Enum(e) => match e.variant_name() {
            // The strategies of LW 0.22's ClashStrategy: PressAll
            // presses every matching action, PrioritizeLongest (the
            // default) keeps only the longest chord. Anything else —
            // a newer variant, a vendor fork — falls back to the
            // default's suppression.
            "PressAll" => false,
            _ => true,
        },
        _ => true,
    }
}

/// Whether the HELD set satisfies a clash: EVERY member of the
/// clashing chord group is currently down (`ButtonInput::
/// get_pressed()`) — the chord is fully held, the only frame shape
/// in which `PrioritizeLongest` suppresses the shorter action. Held,
/// not just-pressed: "hold Ctrl, THEN tap S" holds the chord on the
/// S frame even though only S was just pressed, and Leafwing
/// suppresses Shoot exactly then — so the credit for S must be
/// withheld. Just-pressed remains the rule for CREDITING a binding;
/// held is only the clash test.
fn chord_held(group: &[String], held: &std::collections::BTreeSet<String>) -> bool {
    group.iter().all(|m| held.contains(m))
}

/// One frame's intent-tap observation pass: run AFTER `app.update()`
/// in the driver loop (outside all schedules, like the digest
/// recorder, so it never appears in the game's schedule or the
/// capability census).
///
/// For every `ActionState` component in the world, this records:
/// - whether the action FIRED this frame (`ButtonState::JustPressed`);
/// - whether any of the action's DECLARED keyboard bindings was in
///   the driver's pressed-this-frame set (press correlation);
/// - the effective disabled flag — Leafwing's struct-level
///   `disabled` OR the per-action datum's — observed every frame
///   and sticky for the run (a firing overrides it downstream).
///
/// Stats accumulate per (action-map, action) in `stats`. `declared`
/// seeds the binding join: only bindings the reader declared
/// participate (D1 scope: keyboard keys, non-chord).
///
/// WIRING liveness ONLY: a fired action with no world effect is a
/// `manager_pipeline_ok` binding the game ignores — a note, never
/// an alarm (see [`reconcile`]).
pub fn tap_manager_pipeline(
    world: &World,
    pressed_this_frame: &std::collections::BTreeSet<String>,
    held_this_frame: &std::collections::BTreeSet<String>,
    declared: &[LwDeclaration],
    stats: &mut Vec<LwTapStats>,
) {
    let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
        return;
    };
    let registry = registry_arc.0.read();

    // Keyboard bindings per (action_map, action), non-chord only —
    // a lone member press cannot fire a chord, so counting it as a
    // "driver press" would fabricate alarm fuel. Pad rows never
    // join: they are data, never pressed by a key-driving bot.
    let mut bindings: std::collections::BTreeMap<
        (String, String),
        std::collections::BTreeSet<String>,
    > = Default::default();
    // Clashing chord groups per (action map, action), built lazily
    // and NEVER filtered per binding: the list is per (map, action)
    // — `observe_action_datum` tests each binding against EVERY
    // group (`g.contains(input)`), so filtering in place would let
    // an action's SECOND solo binding erase the group claiming its
    // FIRST one (Shoot = KeyS + KeyX next to Save = Ctrl+S: the
    // KeyX pass must not eat the [ControlLeft, KeyS] group before
    // the KeyS frame reads it). Leafwing's `PrioritizeLongest`
    // suppresses the shorter action on frames where the chord is
    // fully held (`chord_held`, the HELD set), so the press credit
    // for such frames is withheld PER FRAME — the binding stays in
    // the join, and a solo tap of the key still credits (and can
    // still prove death). Under `PressAll` there is no suppression
    // at all (`clash_strategy_prioritize_longest`), so no group is
    // kept.
    let prioritize_longest = clash_strategy_prioritize_longest(world, &registry);
    let mut clash_groups: std::collections::BTreeMap<(String, String), Vec<ClashGroup>> =
        Default::default();
    // Unmodeled-chord no-credit sets per action map (the BOUNDED
    // rule for chords with unmodeled members — see
    // `unmodeled_chord_member_inputs`): a solo row whose input is a
    // keyboard/mouse member of ANY incomplete chord in the map never
    // credits, regardless of strategy (the clash model cannot see
    // the chord, so even PressAll cannot rescue the credit — the
    // unmodeled member's state is unobservable).
    let mut unmodeled_chord_members: std::collections::BTreeMap<
        String,
        std::collections::BTreeSet<String>,
    > = Default::default();
    for decl in declared {
        if decl.chord || is_pad_row(decl) {
            continue;
        }
        bindings
            .entry((decl.action_map.clone(), decl.action.clone()))
            .or_default()
            .insert(decl.input.clone());
        if prioritize_longest {
            clash_groups
                .entry((decl.action_map.clone(), decl.action.clone()))
                .or_insert_with(|| chord_clash_groups(declared, &decl.action_map, &decl.action));
        }
        unmodeled_chord_members
            .entry(decl.action_map.clone())
            .or_insert_with(|| unmodeled_chord_member_inputs(declared, &decl.action_map));
    }

    for type_reg in registry.iter() {
        if !type_reg
            .type_info()
            .type_path()
            .starts_with(ACTION_STATE_PREFIX)
        {
            continue;
        }
        let Some(reflect_component) = type_reg.data::<ReflectComponent>() else {
            continue;
        };
        // Join key: declarations are keyed by their InputMap path,
        // the tap walks ActionState components — translate so
        // `bindings` (built from declarations) matches. The raw path
        // is kept ONLY for the translated join; rows store the
        // InputMap spelling to stay joinable with declarations.
        let action_map = action_state_path_as_map(type_reg.type_info().type_path());

        for entity_ref in world.iter_entities() {
            let Some(state) = reflect_component.reflect(entity_ref) else {
                continue;
            };
            let ReflectRef::Struct(s) = state.reflect_ref() else {
                continue;
            };
            // Component-wide disable (`ActionState::disable()`) is a
            // STRUCT-level `disabled: bool` field — reflected, public
            // — distinct from the per-action `ActionData.disabled`.
            // Leafwing's `action_disabled()` gates EVERY accessor on
            // `struct.disabled || datum.disabled`, so the tap must
            // mirror the same union or a component-wide disable
            // would masquerade as live wiring.
            let struct_disabled = s
                .field("disabled")
                .and_then(|f| f.try_downcast_ref::<bool>())
                .copied()
                .unwrap_or(false);
            let Some(action_data) = s.field("action_data") else {
                continue;
            };
            let ReflectRef::Map(action_data) = action_data.reflect_ref() else {
                continue;
            };
            for kv in action_data.iter() {
                let (key, value) = kv;
                let ReflectRef::Enum(action_enum) = key.reflect_ref() else {
                    continue;
                };
                let action = action_enum.variant_name().to_string();
                let row = tap_row_for(stats, &action, &action_map);
                let action_bindings = bindings.get(&(action_map.clone(), action.clone()));
                let suppression = ActionSuppression {
                    clashes: clash_groups
                        .get(&(action_map.clone(), action.clone()))
                        .map(|v| v.as_slice()),
                    unmodeled_chord_members: unmodeled_chord_members.get(&action_map),
                };
                observe_action_datum(
                    value,
                    struct_disabled,
                    pressed_this_frame,
                    held_this_frame,
                    action_bindings,
                    &suppression,
                    row,
                );
            }
        }
    }
}

/// Find-or-create the accumulating stats row for (action, map).
fn tap_row_for<'a>(
    stats: &'a mut Vec<LwTapStats>,
    action: &str,
    action_map: &str,
) -> &'a mut LwTapStats {
    if let Some(idx) = stats
        .iter()
        .position(|r| r.action == action && r.action_map == action_map)
    {
        &mut stats[idx]
    } else {
        stats.push(LwTapStats {
            action: action.to_string(),
            action_map: action_map.to_string(),
            ..Default::default()
        });
        stats.last_mut().expect("just pushed")
    }
}

/// Observe one `ActionData`: fire state vs the driver's press set,
/// plus the disabled flag (per-action OR component-wide).
///
/// The row's `input` stays empty until first correlated press: the
/// driver pressed SOMETHING bound to this action. (Multi-binding
/// ambiguity: the correlation assigns ALL of the action's declared
/// bindings that were pressed this frame — recorded on the ACTION
/// row; per-binding split is the reconcile's join with
/// `read_declared`.)
/// The per-action suppression context the tap consults when
/// crediting a press: the CLASH GROUPS (other actions' key/mouse
/// chords in this map — `PrioritizeLongest` suppression) and the
/// UNMODELED-CHORD no-credit set for the map (keyboard/mouse
/// members of chords the reader does not model — see
/// [`unmodeled_chord_member_inputs`]). One struct so
/// `observe_action_datum` keeps a single suppression argument.
struct ActionSuppression<'a> {
    /// Other actions' clashing chord groups for this (map, action).
    clashes: Option<&'a [ClashGroup]>,
    /// Keyboard/mouse members of chords with unmodeled members.
    unmodeled_chord_members: Option<&'a std::collections::BTreeSet<String>>,
}

fn observe_action_datum(
    datum: &dyn PartialReflect,
    struct_disabled: bool,
    pressed_this_frame: &std::collections::BTreeSet<String>,
    held_this_frame: &std::collections::BTreeSet<String>,
    action_bindings: Option<&std::collections::BTreeSet<String>>,
    suppression: &ActionSuppression<'_>,
    row: &mut LwTapStats,
) {
    let ReflectRef::Struct(datum) = datum.reflect_ref() else {
        return;
    };
    // Leafwing's effective disabled gate: struct-level
    // (`ActionState::disable()`) OR per-action datum — exactly
    // `action_disabled()`'s definition in LW 0.22.
    let disabled = struct_disabled
        || datum
            .field("disabled")
            .and_then(|f| f.try_downcast_ref::<bool>())
            .copied()
            .unwrap_or(false);
    if disabled {
        row.disabled = true;
    }

    // Press correlation: did the driver press one of this action's
    // declared keyboard bindings this frame? No declared bindings
    // (gamepad/axis actions, or the reader saw none) = nothing to
    // correlate — absence of a press proves nothing. Record WHICH
    // bindings were pressed (per-binding evidence for the
    // reconcile's alarm arms — HIGH-1) while keeping the counter
    // semantics untouched.
    if let Some(bindings) = action_bindings {
        // Clash suppression, PER FRAME: a binding whose key is
        // claimed by another action's chord is suppressed by
        // `PrioritizeLongest` ONLY on frames where that chord is
        // fully HELD (`chord_held` against the down-now set —
        // "hold Ctrl, then tap S" holds the chord on the S frame
        // even though only S was just pressed) — the same key
        // tapped alone credits normally and can still prove
        // death.
        let suppressed = |input: &str| -> bool {
            suppression.clashes.is_some_and(|groups| {
                groups.iter().any(|g| {
                    g.members.iter().any(|m| m == input) && chord_held(&g.members, held_this_frame)
                })
            })
        };
        // Chords with unmodeled members (KNOWN LIMIT, see
        // `chord_clash_groups`' doc): the clash model cannot see
        // them — no group, no state for the unmodeled member in the
        // held set — so the press of a solo row whose input is a
        // keyboard/mouse member of one is NEVER credited: no credit,
        // no false pressed-never-fired alarm; the binding goes
        // unproven. Strategy-independent (PressAll cannot rescue it:
        // the unmodeled member's state is unobservable either way).
        let unmodeled_chord_claimed = |input: &str| -> bool {
            suppression
                .unmodeled_chord_members
                .is_some_and(|m| m.contains(input))
        };
        let mut any_pressed = false;
        for input in bindings {
            if pressed_this_frame.contains(input)
                && !suppressed(input)
                && !unmodeled_chord_claimed(input)
            {
                any_pressed = true;
                row.pressed_inputs.insert(input.clone());
            }
        }
        if any_pressed {
            // Frames ANY declared binding was pressed. NOTE: the
            // counter inflates per `ActionState` instance (a
            // per-player clone of the map yields one increment
            // each) — it is diagnostic only. The alarm gates read
            // `pressed_inputs` (per-binding set) and the sticky
            // `disabled` flag, never this counter, so the
            // inflation cannot arm a false alarm.
            row.pressed_frames += 1;
        }
    }

    let Some(kind_data) = datum.field("kind_data") else {
        return;
    };
    let ReflectRef::Enum(kind) = kind_data.reflect_ref() else {
        return;
    };
    if kind.variant_name() != "Button" {
        return; // axis/dual-axis actions: out of D1 tap scope
    }
    let Some(button_data) = kind.field_at(0) else {
        return;
    };
    let ReflectRef::Struct(button_data) = button_data.reflect_ref() else {
        return;
    };
    let Some(state) = button_data.field("state") else {
        return;
    };
    let ReflectRef::Enum(state_enum) = state.reflect_ref() else {
        return;
    };
    // Raw `ButtonData.state` transitions to `JustPressed` even for
    // DISABLED actions (empirically confirmed against LW 0.22): the
    // public `just_pressed()` accessor gates on `action_disabled`,
    // and the tap must mirror that gate or a disabled binding would
    // masquerade as live wiring. The `disabled` flag itself is
    // recorded above — the alarm consumes it there.
    if state_enum.variant_name() == "JustPressed" && !disabled {
        row.fired_frames += 1;
    }
}

/// The keys the driver effectively pressed for THIS frame's tap
/// correlation, read post-update: the bot writes `KeyboardInput`
/// events during frame N's `Update`, `InputPlugin` translates them
/// into `ButtonInput<KeyCode>` at frame N+1's `PreUpdate`, and
/// Leafwing fires the action in the same N+1 window — so the
/// post-update `just_pressed()` set and this frame's `JustPressed`
/// actions describe the same causal press. Names go through
/// [`normalize_key_name`] so the set joins the declaration rows on
/// identical strings; keys outside the canonical space (F-keys,
/// media) drop out on both sides alike.
#[cfg(feature = "input-readers")]
pub fn pressed_keys_this_frame(world: &World) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let Some(input) =
        world.get_resource::<bevy_input::ButtonInput<bevy_input::keyboard::KeyCode>>()
    else {
        return out;
    };
    for code in input.get_just_pressed() {
        let raw = format!("{code:?}");
        if let Some(name) = normalize_key_name(&raw) {
            out.insert(name.to_string());
        }
    }
    out
}

/// The inputs currently DOWN — keys AND mouse buttons, in their
/// canonical name spaces. This is the CLASH set `tap_manager_pipeline`
/// tests chord-holding against: a chord is "fully held" when every
/// member is down (not merely just-pressed — "hold Ctrl, then tap S"
/// holds Ctrl+S on the S frame), and mouse members matter because a
/// `Ctrl+MouseLeft` chord IS suppressible while the click is held.
/// Names are canonicalized like the declaration rows so the two
/// join on identical strings.
#[cfg(feature = "input-readers")]
pub fn held_inputs_this_frame(world: &World) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    if let Some(input) =
        world.get_resource::<bevy_input::ButtonInput<bevy_input::keyboard::KeyCode>>()
    {
        for code in input.get_pressed() {
            let raw = format!("{code:?}");
            if let Some(name) = normalize_key_name(&raw) {
                out.insert(name.to_string());
            }
        }
    }
    if let Some(input) =
        world.get_resource::<bevy_input::ButtonInput<bevy_input::mouse::MouseButton>>()
    {
        for button in input.get_pressed() {
            if let Some(name) = crate::scenario::normalize_mouse_button_name(&format!("{button:?}"))
            {
                out.insert(name.to_string());
            }
        }
    }
    out
}

/// The runtime evidence gathered across one run by the tap pass:
/// declared rows + per-action press/fire/disabled stats.
///
/// Serialized onto the `PlaytestReport` (additive fields) so the
/// discovery parent can reconcile without re-reading the (gone)
/// child world.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LwRunEvidence {
    /// Declaration rows (from [`read_declared`], taken at the
    /// first post-update frame where Leafwing state exists).
    pub declared: Vec<LwDeclaration>,
    /// Per (action-map, action) tap statistics across the run.
    pub stats: Vec<LwTapStats>,
}

/// The result of reconciling declared intent against measured
/// reality: entries to ADD to the surface (or upgrade), findings to
/// add, and findings from the draft to RETRACT (the draft emitted
/// `DiscoveredButUndeclared` for an input the reader has now found
/// declared — reconciliation keeps no duplicates).
///
/// Pure function: given the same (declared, stats, draft) it always
/// produces the same output — the determinism gate's byte-stability
/// requirement extends here unchanged.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReconciledLw {
    /// New/updated entries (fully-formed `SurfaceEntry`s with grade
    /// `Declared` or `ManagerPipelineOk`).
    pub entries: Vec<super::surface::SurfaceEntry>,
    /// New findings (`DeclaredButDead` alarms, `ContextUnverified`
    /// coverage notes-as-findings).
    pub findings: Vec<super::surface::DiscoveryFinding>,
    /// Every input the reader declared, sorted and deduped — a
    /// SUPERSET, by construction, of the draft
    /// `DiscoveredButUndeclared` findings it stands to retract:
    /// `reconcile` never sees the draft findings, so it cannot say
    /// which declared inputs actually carried one. The semantics
    /// are applied by the consumer: any draft residue finding on
    /// an input in this list is duplication and must be treated
    /// as retracted.
    pub retracted_residue: Vec<String>,
}

/// Aggregate the Leafwing declared-tier evidence scattered across a
/// discovery sweep's child-run reports into ONE [`LwRunEvidence`].
///
/// Every probe child runs the same game — each child's reader sees
/// the same `InputMap`s (declared rows UNION and dedupe by full
/// row identity), while each child's tap only saw the presses ITS
/// scenario drove: stats rows for the same (action-map, action)
/// MERGE — counters sum, `pressed_inputs` union, `disabled`
/// sticks. The merged evidence is exactly what one holistic run
/// would have recorded, so [`reconcile`] treats it unchanged.
///
/// `None` when no child declared anything (game without Leafwing
/// state, or the `input-readers` feature compiled out of the children)
/// — the surface then honestly carries no lw section at all.
pub fn aggregate_lw_evidence(reports: &[&crate::state::PlaytestReport]) -> Option<LwRunEvidence> {
    let mut declared: Vec<LwDeclaration> = Vec::new();
    // (action_map, action) → merged row; BTreeMap for deterministic
    // output order regardless of report order.
    let mut stats: std::collections::BTreeMap<(String, String), LwTapStats> = Default::default();
    for report in reports {
        for row in &report.lw_declared {
            if !declared.contains(row) {
                declared.push(row.clone());
            }
        }
        for row in &report.lw_tap_stats {
            let k = (row.action_map.clone(), row.action.clone());
            let merged = stats.entry(k).or_insert_with(|| LwTapStats {
                action: row.action.clone(),
                action_map: row.action_map.clone(),
                ..Default::default()
            });
            merged.pressed_frames += row.pressed_frames;
            merged.fired_frames += row.fired_frames;
            merged.disabled |= row.disabled;
            merged
                .pressed_inputs
                .extend(row.pressed_inputs.iter().cloned());
        }
    }
    if declared.is_empty() {
        return None;
    }
    sort_dedup_rows(&mut declared);
    Some(LwRunEvidence {
        declared,
        stats: stats.into_values().collect(),
    })
}

/// Reconcile the declared tier against the draft sweep.
///
/// Alarm discipline (THE point of D1-d — a false alarm destroys the
/// channel, so the rules are exhaustive):
///
/// - **`DeclaredButDead` (alarm)**: fires for a non-chord binding
///   only when the wiring itself is provably dead, in exactly one
///   of two arms:
///   - **disabled arm**: the action was DISABLED (Leafwing
///     `action_disabled`: per-action OR component-wide) at some
///     tapped frame AND never fired — the sticky `disabled` flag is
///     EVIDENCE, overridden by any firing (an action disabled then
///     re-enabled is alive, not dead);
///   - **pressed-never-fired arm**: the driver PRESSED the binding
///     and the action NEVER fired across the whole run.
/// - **NEVER fires for**: chord members (firing needs all members;
///   a single-key probe press is an expected miss, not death —
///   INCLUDING a disabled chord, a deliberate gap: chord firing is
///   unobservable per-member, so no per-member arm can be proven);
///   bindings the driver never pressed (absence of presses proves
///   nothing); tap-ok bindings with no game effect (WIRING live —
///   the game ignoring a fired action is a note, never an alarm);
///   a disabled-then-re-enabled action that FIRED (the firing
///   overrides the sticky disabled evidence).
/// - **`ContextUnverified`** finding: declared ∧ tap-ok (wiring
///   live) ∧ liveness evidence exists but never verified this input
///   — the honest coverage grade for context-gated actions; NOT
///   alarm-grade. Emitted ONLY when `live_inputs` is `Some`: with no
///   liveness evidence at all there is nothing to be unverified
///   against, so the grade would fire on every working binding.
/// - **Retraction**: draft `DiscoveredButUndeclared` findings on
///   inputs the reader declared are duplicated residue — listed in
///   `retracted_residue` for the caller to remove.
///
/// `live_inputs`: inputs independently measured LIVE (effect
/// signature observed). Chord awareness comes from the declaration
/// rows themselves (`LwDeclaration::chord`). With no liveness
/// evidence at all, use [`reconcile_without_liveness`].
pub fn reconcile(
    evidence: &LwRunEvidence,
    live_inputs: &std::collections::BTreeSet<String>,
) -> ReconciledLw {
    reconcile_impl(evidence, Some(live_inputs))
}

/// [`reconcile`] for runs with NO independent liveness evidence (the
/// per-run report path): identical, except no `ContextUnverified`
/// grade is emitted — with nothing to verify against it would flag
/// every working binding.
pub fn reconcile_without_liveness(evidence: &LwRunEvidence) -> ReconciledLw {
    reconcile_impl(evidence, None)
}

fn reconcile_impl(
    evidence: &LwRunEvidence,
    live_inputs: Option<&std::collections::BTreeSet<String>>,
) -> ReconciledLw {
    use super::provenance::ProvenanceGrade;
    use super::surface::{DiscoveryFinding, DiscoveryFindingKind, Evidence};

    // Per (action_map, action) aggregate from the stats.
    let mut fired: std::collections::BTreeMap<(String, String), u64> = Default::default();
    let mut pressed: std::collections::BTreeMap<(String, String), u64> = Default::default();
    let mut pressed_inputs: std::collections::BTreeMap<
        (String, String),
        std::collections::BTreeSet<String>,
    > = Default::default();
    for row in &evidence.stats {
        let k = (row.action_map.clone(), row.action.clone());
        *fired.entry(k.clone()).or_default() += row.fired_frames;
        *pressed.entry(k.clone()).or_default() += row.pressed_frames;
        pressed_inputs
            .entry(k.clone())
            .or_default()
            .extend(row.pressed_inputs.iter().cloned());
        // disabled: row-level, folded below per action.
    }
    let mut disabled_actions: std::collections::BTreeSet<(String, String)> = Default::default();
    for row in &evidence.stats {
        if row.disabled {
            disabled_actions.insert((row.action_map.clone(), row.action.clone()));
        }
    }

    let mut entries = Vec::new();
    let mut findings = Vec::new();
    let mut retracted_residue = Vec::new();
    // One reconcile entry per (action_map, action, input, chord):
    // an action bound to two chords sharing a member (Redo =
    // Ctrl+Y and Ctrl+Shift+Z) yields TWO rows for ControlLeft with
    // different `chord_group`s — identical reconcile-wise. Without
    // this collapse each extra chord-of-the-same-action doubles the
    // entry (and its residue); `chord` stays in the key so a genuine
    // solo row beside a chord row keeps its own entry.
    let mut emitted: std::collections::BTreeSet<(String, String, String, bool)> =
        Default::default();

    for decl in &evidence.declared {
        // Pad rows are evidence data only: no surface entry, no
        // retraction claim, no alarm — the pad was never driven,
        // so none of those could be honestly earned.
        if is_pad_row(decl) {
            continue;
        }
        if !emitted.insert((
            decl.action_map.clone(),
            decl.action.clone(),
            decl.input.clone(),
            decl.chord,
        )) {
            continue;
        }
        let k = (decl.action_map.clone(), decl.action.clone());
        let fired_frames = fired.get(&k).copied().unwrap_or(0);
        let pressed_frames = pressed.get(&k).copied().unwrap_or(0);
        let is_disabled = disabled_actions.contains(&k);

        // Retract draft residue on this input: it IS declared —
        // EXCEPT a chord member: firing needs ALL members held, so
        // a member's row does not declare its SOLO press. Retracting
        // on it would silence the honest DiscoveredButUndeclared
        // finding on a raw, undeclared press of that key.
        if !decl.chord {
            retracted_residue.push(decl.input.clone());
        }

        let wiring_live = fired_frames > 0;
        let grade = if wiring_live {
            ProvenanceGrade::ManagerPipelineOk
        } else {
            ProvenanceGrade::Declared
        };

        // A chord MEMBER'S surface entry mirrors main's behaviour:
        // KeyCode/MouseButton members got one (a real key, really
        // declared — as part of the chord); ModifierKey members got
        // NONE on main (the reader could not decode them, and a
        // modifier press alone is the chord's business, not a solo
        // candidate's). Keep exactly that.
        if decl.chord && decl.input_kind == "ModifierKey" {
            continue;
        }

        let mut ev = vec![Evidence::DeclaredIn {
            source_kind: "leafwing_input_map".to_string(),
        }];
        if wiring_live {
            ev.push(Evidence::TapObserved {
                stage: super::provenance::TAP_STAGE_MANAGER_PIPELINE.to_string(),
            });
        }

        entries.push(super::surface::SurfaceEntry {
            input: decl.input.clone(),
            grade,
            action_label: Some(decl.action.clone()),
            context: super::surface::ContextWitness::Boot,
            evidence: ev,
            notes: reconcile_notes(decl, wiring_live, is_disabled, pressed_frames),
            mutable: false,
            profile: None,
        });

        // THE alarm — only with proof of dead wiring. A firing
        // overrides the sticky disabled flag (H1: disabled-then-
        // re-enabled is alive); pressed-never-fired needs proof THIS
        // binding was pressed (HIGH-1: a sibling binding's press
        // must not arm the alarm for an action's other bindings —
        // `fired_frames` is action-scoped, so any firing silences
        // every binding's pressed-arm, which is correct: wiring
        // proven alive cannot also be proven dead).
        let binding_was_pressed = pressed_inputs
            .get(&k)
            .is_some_and(|inputs| inputs.contains(&decl.input));
        // No clash veto here anymore: the tap now withholds the
        // press credit PER FRAME — only on frames where a
        // clashing chord (another action's, 2+ members) was fully
        // held (`PrioritizeLongest` suppresses the shorter action
        // then, and the tap's `pressed_inputs` reflects that). A
        // binding that reached `pressed_inputs` was pressed on a
        // frame with NO fully-held clashing chord: the press was
        // credited, its silence is honest alarm fuel. A binding
        // pressed ONLY under its clashing chord never reached
        // `pressed_inputs` — no false arm. The DISABLED arm was
        // never clash-explained and stays as main's alarm.
        let alarm = !decl.chord && fired_frames == 0 && (is_disabled || binding_was_pressed);
        if alarm {
            // Per-arm detail (M2): the two arms say different
            // things, and a lying message poisons the channel like
            // a false tap would.
            let detail = if is_disabled {
                format!(
                    "declared action '{}' (map {}) was disabled \
                     (ActionState) and never fired across the run",
                    decl.action, decl.action_map
                )
            } else {
                format!(
                    "declared action '{}' (map {}) never fired \
                     across {} driver-pressed frame(s)",
                    decl.action, decl.action_map, pressed_frames
                )
            };
            findings.push(DiscoveryFinding {
                kind: DiscoveryFindingKind::DeclaredButDead,
                input: decl.input.clone(),
                detail,
            });
        } else if wiring_live
            && !decl.chord
            && live_inputs.is_some_and(|live| !live.contains(&decl.input))
        {
            // Wiring live, liveness evidence exists, but none verified
            // this input's game effect: the honest coverage finding.
            // NEVER for chord members: a satisfied chord under a
            // driver-synchronized multi-press is still an
            // acknowledged probe limitation (single-key taps miss
            // chords by design), so a note — not a finding — is the
            // alarm-discipline-correct channel (brief Part 4).
            findings.push(DiscoveryFinding {
                kind: DiscoveryFindingKind::ContextUnverified,
                input: decl.input.clone(),
                detail: format!(
                    "action '{}' fired under tap but no game effect was verified \
                     outside the boot context (context-gated or ignored by game code)",
                    decl.action
                ),
            });
        }
    }

    retracted_residue.sort();
    retracted_residue.dedup();
    entries.sort_by(|a, b| a.input.cmp(&b.input));
    findings.sort_by(|a, b| a.input.cmp(&b.input));

    ReconciledLw {
        entries,
        findings,
        retracted_residue,
    }
}

/// The per-binding notes, honest by construction:
/// - chord member: expected single-key miss, never an alarm;
/// - disabled: the alarm detail lives on the finding, the note says
///   why;
/// - tap-ok, no verified effect: wiring-only liveness spelled out;
/// - tap-ok + live: full pipeline confirmed.
fn reconcile_notes(
    decl: &LwDeclaration,
    wiring_live: bool,
    is_disabled: bool,
    pressed_frames: u64,
) -> Vec<String> {
    if decl.chord {
        return vec![format!(
            "LW chord member (action '{}'): fires only with all members held; \
             single-key probes are expected misses",
            decl.action
        )];
    }
    if wiring_live {
        if is_disabled {
            return vec![format!(
                "LW action '{}' fired despite an observed disabled interval \
                 (disabled then re-enabled): wiring live (manager_pipeline_ok)",
                decl.action
            )];
        }
        if pressed_frames == 0 {
            return vec![format!(
                "LW action '{}' fired without a recorded driver press (game-side \
                 triggered or unobserved source)",
                decl.action
            )];
        }
        return vec![format!(
            "LW action '{}' fired under driver press: wiring live (manager_pipeline_ok)",
            decl.action
        )];
    }
    if is_disabled {
        return vec![format!(
            "LW action '{}' is disabled (ActionState::disabled) and never fired: dead wiring",
            decl.action
        )];
    }
    if pressed_frames > 0 {
        return vec![format!(
            "LW action '{}' never fired across {} driver-pressed frames",
            decl.action, pressed_frames
        )];
    }
    vec![format!(
        "LW action '{}' declared; driver never pressed this binding during the run",
        decl.action
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tap's join key: an `ActionState<A>` component path must
    /// normalize to the `InputMap<A>` spelling declarations carry,
    /// or the per-press correlation (and reconcile) never joins.
    #[test]
    fn action_state_path_translates_to_map_join_key() {
        assert_eq!(
            action_state_path_as_map(
                "leafwing_input_manager::action_state::ActionState<game::LwPlantAction>"
            ),
            "leafwing_input_manager::input_map::InputMap<game::LwPlantAction>"
        );
        // Idempotent-ish safety: a path that's already map-shaped
        // (future-proofing against reorderings) doesn't corrupt.
        let map_path = "leafwing_input_manager::input_map::InputMap<game::A>";
        assert_eq!(action_state_path_as_map(map_path), map_path);
    }

    /// Raw `ButtonData.state` reaches `JustPressed` even for DISABLED
    /// actions (proven empirically against LW 0.22; the public
    /// `just_pressed()` gates on `action_disabled`). The tap must
    /// mirror that gate: a disabled firing is NOT pipeline liveness.
    #[test]
    fn tap_does_not_count_firings_of_disabled_actions() {
        // bevy_reflect is a direct (non-optional) dep: importing via
        // the `bevy` meta-crate breaks `--no-default-features
        // --features input-readers` builds, where `bevy` is not linked.
        use bevy_reflect::Reflect;

        #[derive(Reflect)]
        enum FakeButtonState {
            JustPressed,
            Pressed,
            JustReleased,
            Released,
        }

        #[derive(Reflect)]
        struct FakeButtonData {
            state: FakeButtonState,
        }

        #[derive(Reflect)]
        enum FakeKind {
            Button(FakeButtonData),
            Axis(f32),
        }

        /// Mirrors LW's `ActionData` shape (struct: disabled +
        /// kind_data enum holding `Button(ButtonData)`).
        #[derive(Reflect)]
        struct FakeActionData {
            disabled: bool,
            kind_data: FakeKind,
        }

        let empty_set = std::collections::BTreeSet::new();
        let no_bindings: Option<&std::collections::BTreeSet<String>> = None;
        let no_suppression = ActionSuppression {
            clashes: None,
            unmodeled_chord_members: None,
        };

        let mut fired_and_disabled = FakeActionData {
            disabled: true,
            kind_data: FakeKind::Button(FakeButtonData {
                state: FakeButtonState::JustPressed,
            }),
        };
        let mut row = LwTapStats::default();
        observe_action_datum(
            &fired_and_disabled,
            false,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(
            row.fired_frames, 0,
            "disabled action's raw JustPressed must not count as a firing"
        );
        assert!(row.disabled, "the disabled flag itself IS recorded");

        let healthy = FakeActionData {
            disabled: false,
            kind_data: FakeKind::Button(FakeButtonData {
                state: FakeButtonState::JustPressed,
            }),
        };
        let mut row = LwTapStats::default();
        observe_action_datum(
            &healthy,
            false,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(row.fired_frames, 1, "enabled action fires once");

        fired_and_disabled.disabled = false;
        let mut row = LwTapStats::default();
        observe_action_datum(
            &fired_and_disabled,
            false,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(row.fired_frames, 1, "the same datum, enabled, fires");
    }

    /// H2: Leafwing's component-wide `ActionState::disable()` sets
    /// the STRUCT-level `disabled: bool` field (public + reflected in
    /// LW 0.22) and gates EVERY accessor via `action_disabled() =
    /// struct.disabled || datum.disabled`. The tap must OR the
    /// struct flag into each row and gate firings on the union, or a
    /// component-wide disable would count raw ticks as firings.
    #[test]
    fn tap_counts_struct_level_disable_like_lw_action_disabled() {
        use bevy_reflect::Reflect;

        #[derive(Reflect)]
        enum FakeButtonState {
            JustPressed,
            Pressed,
            JustReleased,
            Released,
        }

        #[derive(Reflect)]
        struct FakeButtonData {
            state: FakeButtonState,
        }

        #[derive(Reflect)]
        enum FakeKind {
            Button(FakeButtonData),
            Axis(f32),
        }

        #[derive(Reflect)]
        struct FakeActionData {
            disabled: bool,
            kind_data: FakeKind,
        }

        // Drive the same union logic at the datum level with both
        let empty_set = std::collections::BTreeSet::new();
        let no_bindings: Option<&std::collections::BTreeSet<String>> = None;
        let no_suppression = ActionSuppression {
            clashes: None,
            unmodeled_chord_members: None,
        };

        // Datum says enabled, struct says disabled: struct wins
        // (mirrors `action_disabled()`'s short-circuit).
        let datum_enabled = FakeActionData {
            disabled: false,
            kind_data: FakeKind::Button(FakeButtonData {
                state: FakeButtonState::JustPressed,
            }),
        };
        let mut row = LwTapStats::default();
        observe_action_datum(
            &datum_enabled,
            true,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(
            row.fired_frames, 0,
            "component-wide disable must suppress firings of enabled-looking data"
        );
        assert!(row.disabled, "the struct-level disabled flag IS recorded");

        // Struct re-enabled later, datum disabled at the time of the
        // raw tick: the datum's flag still suppresses the firing
        // (both flags contribute to the union).
        let datum_disabled = FakeActionData {
            disabled: true,
            kind_data: FakeKind::Button(FakeButtonData {
                state: FakeButtonState::JustPressed,
            }),
        };
        let mut row = LwTapStats::default();
        observe_action_datum(
            &datum_disabled,
            false,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(row.fired_frames, 0);
        assert!(row.disabled);

        // Neither disabled: fires.
        let mut row = LwTapStats::default();
        observe_action_datum(
            &datum_enabled,
            false,
            &empty_set,
            &empty_set,
            no_bindings,
            &no_suppression,
            &mut row,
        );
        assert_eq!(row.fired_frames, 1);
    }

    fn decl(action: &str, input: &str, chord: bool) -> LwDeclaration {
        LwDeclaration {
            action: action.to_string(),
            input: input.to_string(),
            input_kind: "KeyCode".to_string(),
            chord,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        }
    }

    fn stat(action: &str, input: &str, pressed: u64, fired: u64, disabled: bool) -> LwTapStats {
        LwTapStats {
            action: action.to_string(),
            action_map: "test::GameAction".to_string(),
            pressed_frames: pressed,
            pressed_inputs: if pressed > 0 {
                std::iter::once(input.to_string()).collect()
            } else {
                Default::default()
            },
            fired_frames: fired,
            disabled,
        }
    }

    /// parse_typetag is crate-private; exercised through JSON
    /// fixtures mirroring exactly what the LW reflection-contract
    /// test (known_answer fixture) proved LW emits.
    #[test]
    fn typetag_single_key_and_chord_parse() {
        let mut rows = Vec::new();
        parse_typetag(r#"{"KeyCode":"KeyJ"}"#, "Jump", "m::A", &mut rows);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input, "KeyJ");
        assert!(!rows[0].chord);
        assert_eq!(rows[0].action, "Jump");

        // Chord grouping: every member row carries the whole group.
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"KeyJ"},{"KeyCode":"KeyK"}]}"#,
            "Combo",
            "m::A",
            &mut rows,
        );
        let chord_rows: Vec<_> = rows.iter().filter(|r| r.chord).collect();
        assert_eq!(chord_rows.len(), 2, "chord fans out per member");
        assert!(chord_rows.iter().all(|r| r.chord_group.as_deref()
            == Some(["KeyJ".to_string(), "KeyK".to_string()].as_slice())));
        assert!(chord_rows
            .iter()
            .all(|r| r.input == "KeyJ" || r.input == "KeyK"));

        // Space normalizes; out-of-scope kinds produce nothing.
        parse_typetag(r#"{"KeyCode":"Space"}"#, "Use", "m::A", &mut rows);
        // Gamepad bindings are KEPT as rows, kind saying so (pad
        // evidence, a later step decides delivery).
        parse_typetag(r#"{"GamepadButton":"South"}"#, "Pad", "m::A", &mut rows);
        let pad_row = rows.iter().find(|r| r.action == "Pad").unwrap();
        assert_eq!(pad_row.input, "south");
        assert_eq!(pad_row.input_kind, "GamepadButton");
        assert!(!pad_row.chord);
        let use_row = rows.iter().find(|r| r.action == "Use").unwrap();
        assert_eq!(use_row.input, "Space");

        // Malformed JSON: silently nothing (reader never panics on
        // game data).
        let before = rows.len();
        parse_typetag("{not json", "X", "m::A", &mut rows);
        assert_eq!(rows.len(), before);
    }

    #[test]
    fn chord_member_kinds_keep_their_identity_and_pads_stay_outside_groups() {
        let mut rows = Vec::new();
        // A chord mixing keys and a pad button is INCOMPLETE as a
        // key chord: a partial key group would be a chord that can
        // never fire (the pad member can never join a key group),
        // so the key members get no group at all. The pad member
        // keeps its own chord-class row.
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"ControlLeft"},{"KeyCode":"KeyS"},{"GamepadButton":"South"}]}"#,
            "Hybrid",
            "m::A",
            &mut rows,
        );
        let key_rows: Vec<_> = rows
            .iter()
            .filter(|r| r.action == "Hybrid" && r.input_kind == "KeyCode")
            .collect();
        assert_eq!(key_rows.len(), 2);
        assert!(key_rows.iter().all(|r| r.chord));
        assert!(
            key_rows.iter().all(|r| r.chord_group.is_none()),
            "an incomplete chord must not become a partial key group: {:?}",
            key_rows
        );
        let pad_rows: Vec<_> = rows
            .iter()
            .filter(|r| r.action == "Hybrid" && r.input_kind == "GamepadButton")
            .collect();
        assert_eq!(pad_rows.len(), 1);
        assert!(
            pad_rows[0].chord,
            "a lone pad press cannot satisfy the chord"
        );
        assert_eq!(
            pad_rows[0].chord_group, None,
            "pad members never join a key group"
        );

        // An unemittable member (F9 is outside the canonical key
        // space) breaks the chord the same way: the emittable
        // members keep their rows, but no group — a chord that
        // can never fire must not look like one.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"ControlLeft"},{"KeyCode":"F9"}]}"#,
            "Unemittable",
            "m::A",
            &mut rows,
        );
        assert_eq!(rows.len(), 1, "only the emittable member gets a row");
        assert_eq!(rows[0].input, "ControlLeft");
        assert!(rows[0].chord);
        assert_eq!(
            rows[0].chord_group, None,
            "an incomplete chord never publishes a group"
        );
    }

    /// LW's usual chord form: `ButtonlikeChord::modified(ModifierKey,
    /// KeyCode)` serializes the modifier as a `ModifierKey` member —
    /// decoded to the Left key of its pair, the convention an
    /// authored chord uses. A lone `ModifierKey` binding is a key
    /// row like any other.
    #[test]
    fn modifier_key_members_decode_to_their_left_key() {
        // The usual modified chord.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"ModifierKey":"Control"},{"KeyCode":"KeyS"}]}"#,
            "Save",
            "m::A",
            &mut rows,
        );
        assert_eq!(rows.len(), 2, "both members get their row");
        assert!(rows.iter().all(|r| r.chord_group.as_deref()
            == Some(["ControlLeft".to_string(), "KeyS".to_string()].as_slice())));
        assert!(rows
            .iter()
            .any(|r| r.input == "ControlLeft" && r.input_kind == "ModifierKey"));
        assert!(rows
            .iter()
            .any(|r| r.input == "KeyS" && r.input_kind == "KeyCode"));

        // The emittable modifiers map to their Left key. Super is
        // unemittable (in neither the canonical key space nor the
        // writers) and decodes to nothing.
        for (variant, key) in [
            ("Control", "ControlLeft"),
            ("Shift", "ShiftLeft"),
            ("Alt", "AltLeft"),
        ] {
            assert_eq!(
                decode_payload("ModifierKey", &serde_json::Value::String(variant.into())),
                Some(DecodedInput::Key(key.to_string())),
                "ModifierKey::{variant}"
            );
        }
        // Anything else under the ModifierKey kind is dropped, not
        // guessed.
        assert_eq!(
            decode_payload("ModifierKey", &serde_json::Value::String("Meta".into())),
            None
        );
        assert_eq!(
            decode_payload("ModifierKey", &serde_json::Value::String("Super".into())),
            None,
            "SuperLeft is unemittable: no solo row, no chord member"
        );
        // A Super chord is therefore INCOMPLETE: its emittable
        // members keep rows, but no group — a chord that can never
        // fire must not look like one.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"ModifierKey":"Super"},{"KeyCode":"KeyS"}]}"#,
            "SuperChord",
            "m::A",
            &mut rows,
        );
        assert_eq!(rows.len(), 1, "only the emittable member gets a row");
        assert!(rows[0].chord);
        assert_eq!(
            rows[0].chord_group, None,
            "an incomplete chord has no group"
        );

        // A lone ModifierKey binding (also Buttonlike): a solo key
        // row, chord false.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ModifierKey":"Shift"}"#,
            "ShiftAlone",
            "m::A",
            &mut rows,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input, "ShiftLeft");
        assert_eq!(rows[0].input_kind, "ModifierKey");
        assert!(!rows[0].chord);
        assert_eq!(rows[0].chord_group, None);
    }

    /// Review round 2, item 5: the group keeps BINDING order as the
    /// game wrote it (`ButtonlikeChord::from_single(KeyS).with(
    /// ModifierKey::Control)` gives [KeyS, ControlLeft]), while the
    /// scan spells the same chord [ControlLeft, KeyS]. Every group
    /// is normalized to modifiers first, so the same chord from
    /// different sources arrives as one list and dedupes to ONE
    /// surface candidate.
    #[test]
    fn chord_groups_normalize_to_modifiers_first_whatever_the_binding_order() {
        // Key bound FIRST, modifier second — LW keeps that order.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"KeyS"},{"ModifierKey":"Control"}]}"#,
            "Save",
            "m::A",
            &mut rows,
        );
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter().all(|r| r.chord_group.as_deref()
                == Some(["ControlLeft".to_string(), "KeyS".to_string()].as_slice())),
            "the group is modifiers first, whatever order the game bound: {rows:?}"
        );
        // Several modifiers: stable order regardless of binding
        // order.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"KeyS"},{"ModifierKey":"Shift"},{"ModifierKey":"Control"}]}"#,
            "Save",
            "m::A",
            &mut rows,
        );
        assert!(
            rows.iter().all(|r| r.chord_group.as_deref()
                == Some(
                    [
                        "ControlLeft".to_string(),
                        "ShiftLeft".to_string(),
                        "KeyS".to_string(),
                    ]
                    .as_slice()
                )),
            "modifiers keep their stable order, then the key: {rows:?}"
        );
        // The RAW member count rides every chord row: the chord above
        // was declared with THREE members, whatever the group says.
        assert!(
            rows.iter().all(|r| r.chord_raw_len == 3),
            "the raw member count is carried per row: {rows:?}"
        );
    }

    /// The raw member count is the count AS THE GAME DECLARED IT —
    /// before normalization dedupes the group. A RON-loaded
    /// `ButtonlikeChord([KeyS, KeyS])` fans out to ONE member row
    /// (dedup collapses the identical rows) whose group normalizes to
    /// [KeyS], but Leafwing keeps the duplicate at len 2 — so the raw
    /// count must say 2 while the group says one member.
    #[test]
    fn duplicate_chord_members_keep_their_raw_count() {
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"KeyS"},{"KeyCode":"KeyS"}]}"#,
            "Save",
            "m::A",
            &mut rows,
        );
        // Both member rows are identical; sort_dedup_rows (run by
        // read_declared) keeps one. Here the fan-out itself shows the
        // shape: every row carries the group [KeyS] and the RAW count
        // of the binding's member array.
        assert!(
            rows.iter()
                .all(|r| r.chord_group.as_deref() == Some(["KeyS".to_string()].as_slice())),
            "the duplicate collapses in the group: {rows:?}"
        );
        assert!(
            rows.iter().all(|r| r.chord_raw_len == 2),
            "the raw count keeps the duplicate the game declared: {rows:?}"
        );
        // The incomplete-chord shape (a pad member breaks it): no
        // group, no raw count either — there is nothing to protect.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"KeyCode":"ControlLeft"},{"GamepadButton":"South"}]}"#,
            "Hybrid",
            "m::A",
            &mut rows,
        );
        assert!(
            rows.iter().all(|r| r.chord_raw_len == 0),
            "an incomplete chord never publishes a raw count: {rows:?}"
        );
    }

    /// The unmodeled-member-chord rule: a chord holding a member the
    /// reader does not model (gamepad buttons, sticks, axes, scroll
    /// and mouse-motion directions) publishes no group, but Leafwing
    /// still suppresses a solo keyboard row through it while the
    /// chord is held. The tap never credits a solo row whose input is
    /// a keyboard/mouse member of ANY incomplete chord — no credit,
    /// no false DeclaredButDead; the binding goes unproven. A
    /// NEIGHBOR key with no claim still credits (the rule is not a
    /// blanket silence).
    #[test]
    fn an_incomplete_chord_never_fuels_a_dead_alarm_for_its_key_members() {
        // Combo = [ControlLeft, GamepadButton::South]: the key member
        // ControlLeft has chord=true, no group; the pad member south
        // likewise.
        let combo_mod = LwDeclaration {
            action: "Combo".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        };
        let combo_pad = LwDeclaration {
            action: "Combo".to_string(),
            input: "south".to_string(),
            input_kind: "GamepadButton".to_string(),
            chord: true,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        };
        // Shoot = ControlLeft, solo. Alive = KeyJ, solo — the
        // positive control.
        let shoot = decl("Shoot", "ControlLeft", false);
        let alive = decl("Alive", "KeyJ", false);
        let declared = vec![combo_mod, combo_pad, shoot.clone(), alive.clone()];
        // The tap: a ControlLeft press never credits Shoot (the
        // incomplete-chord claim), a KeyJ press still credits Alive.
        let mut stats = Vec::new();
        let pressed = std::iter::once("ControlLeft".to_string()).collect();
        let held = std::iter::once("ControlLeft".to_string()).collect();
        tap_manager_pipeline_inputless(&shoot, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "an incomplete chord's key member never credits the solo row: {stats:?}"
        );
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyJ".to_string()).collect();
        let held = std::iter::once("KeyJ".to_string()).collect();
        tap_manager_pipeline_inputless(&alive, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.contains("KeyJ"),
            "an unclaimed key still credits (the rule is not a blanket silence): {stats:?}"
        );
        // The alarm: a Shoot that never fired but WAS pressed (per
        // the fake stats) stays unproven — no DeclaredButDead on the
        // claimed key. (pressed_inputs is empty in the realistic
        // scenario; the reconcile keys off pressed_inputs, so the
        // alarm cannot arm.)
        let evidence = LwRunEvidence {
            declared: declared.clone(),
            stats: vec![LwTapStats {
                action: "Shoot".to_string(),
                action_map: "test::GameAction".to_string(),
                pressed_frames: 4,
                pressed_inputs: Default::default(),
                fired_frames: 0,
                disabled: false,
            }],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.findings.iter().any(|f| f.input == "ControlLeft"
                && f.kind == super::super::surface::DiscoveryFindingKind::DeclaredButDead),
            "an incomplete chord's key member never fuels a DeclaredButDead: {:#?}",
            out.findings
        );

        // The scroll-direction shape — the unmodeled member leaves NO
        // ROW AT ALL (decode_payload drops MouseScrollDirection, so
        // unlike the pad button there is not even a pad row marking
        // the chord): Zoom = [ControlLeft, MouseScrollDirection::Up]
        // still claims ControlLeft, so Shoot = ControlLeft never
        // credits and never alarms.
        let zoom_mod = LwDeclaration {
            action: "Zoom".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: None, // the scroll member broke the chord
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        };
        // The scroll member itself produced no row — decode_payload
        // drops it — which is exactly why the pad-row-marked shape
        // above is not enough: this chord is invisible except for
        // its key member's row.
        let declared = vec![zoom_mod, shoot.clone()];
        let mut stats = Vec::new();
        let pressed = std::iter::once("ControlLeft".to_string()).collect();
        let held = std::iter::once("ControlLeft".to_string()).collect();
        tap_manager_pipeline_inputless(&shoot, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "a chord broken by a row-less unmodeled member (scroll) still claims its key member: {stats:?}"
        );
        // And the alarm cannot arm on it either.
        let evidence = LwRunEvidence {
            declared,
            stats: vec![LwTapStats {
                action: "Shoot".to_string(),
                action_map: "test::GameAction".to_string(),
                pressed_frames: 4,
                pressed_inputs: Default::default(),
                fired_frames: 0,
                disabled: false,
            }],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.findings.iter().any(|f| f.input == "ControlLeft"
                && f.kind == super::super::surface::DiscoveryFindingKind::DeclaredButDead),
            "a scroll-broken chord's key member never fuels a DeclaredButDead: {:#?}",
            out.findings
        );
    }

    /// Pad rows are evidence data only (review item 4): they never
    /// enter the tap's press join, the reconcile's entries, its
    /// retracted residue, or its alarms — the pad was never driven,
    /// so none of those could be honestly earned.
    #[test]
    fn pad_rows_never_reach_the_tap_or_the_reconcile() {
        let pad_row = LwDeclaration {
            action: "PadAction".to_string(),
            input: "south".to_string(),
            input_kind: "GamepadButton".to_string(),
            chord: false,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        };
        assert!(is_pad_row(&pad_row));
        let key_row = decl("Alive", "KeyJ", false);
        assert!(!is_pad_row(&key_row));

        // The tap joins only key/mouse bindings: a "south" press
        // string in the pressed set never correlates with the pad
        // row.
        {
            let mut stats = Vec::new();
            let pressed = std::collections::BTreeSet::from(["south".to_string()]);
            let held = std::collections::BTreeSet::from(["south".to_string()]);
            tap_manager_pipeline_inputless(
                &pad_row,
                std::slice::from_ref(&pad_row),
                &pressed,
                &held,
                &mut stats,
            );
            assert!(
                stats.iter().all(|s| s.pressed_inputs.is_empty()),
                "pad rows never join the press correlation: {stats:?}"
            );
        }

        // The reconcile produces no entry, no residue, no finding
        // for a pad row — even one pressed-and-disabled-looking.
        let evidence = LwRunEvidence {
            declared: vec![pad_row, key_row.clone()],
            stats: vec![
                stat("PadAction", "south", 3, 0, true),
                stat("Alive", "KeyJ", 1, 1, false),
            ],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.entries.iter().any(|e| e.input == "south"),
            "no graded surface entry for an undriven pad: {:?}",
            out.entries
        );
        assert!(
            !out.retracted_residue.contains(&"south".to_string()),
            "no retraction claim for a pad row: {:?}",
            out.retracted_residue
        );
        assert!(
            !out.findings.iter().any(|f| f.input == "south"),
            "no alarm or note for a pad row: {:?}",
            out.findings
        );
        // The key row is unaffected.
        assert!(out.entries.iter().any(|e| e.input == "KeyJ"));
    }

    /// A thin wrapper so the tap tests need no Leafwing world: the
    /// binding-join the tap performs, extracted the same way
    /// `tap_manager_pipeline` builds it — clashing bindings STAY in
    /// the join, their press credit withheld only on frames where
    /// the clashing chord is fully held (per-frame suppression, the
    /// default `PrioritizeLongest` strategy). The group list is per
    /// (map, action) and NEVER filtered per binding — the
    /// suppression check itself asks `g.members.contains(input)`,
    /// exactly like `observe_action_datum`. The incomplete-chord
    /// no-credit rule is applied the same way the pipeline applies it.
    fn tap_manager_pipeline_inputless(
        row: &LwDeclaration,
        declared: &[LwDeclaration],
        pressed: &std::collections::BTreeSet<String>,
        held: &std::collections::BTreeSet<String>,
        stats: &mut Vec<LwTapStats>,
    ) {
        let mut bindings: std::collections::BTreeMap<
            (String, String),
            std::collections::BTreeSet<String>,
        > = Default::default();
        let mut clash_groups: std::collections::BTreeMap<(String, String), Vec<ClashGroup>> =
            Default::default();
        let mut unmodeled_chord_members: std::collections::BTreeMap<
            String,
            std::collections::BTreeSet<String>,
        > = Default::default();
        for decl in declared {
            if decl.chord || is_pad_row(decl) {
                continue;
            }
            bindings
                .entry((decl.action_map.clone(), decl.action.clone()))
                .or_default()
                .insert(decl.input.clone());
            clash_groups
                .entry((decl.action_map.clone(), decl.action.clone()))
                .or_insert_with(|| chord_clash_groups(declared, &decl.action_map, &decl.action));
            unmodeled_chord_members
                .entry(decl.action_map.clone())
                .or_insert_with(|| unmodeled_chord_member_inputs(declared, &decl.action_map));
        }
        if let Some(inputs) = bindings.get(&(row.action_map.clone(), row.action.clone())) {
            let clashes = clash_groups.get(&(row.action_map.clone(), row.action.clone()));
            let map_unmodeled_members = unmodeled_chord_members.get(&row.action_map);
            let mut tap_row = LwTapStats {
                action: row.action.clone(),
                action_map: row.action_map.clone(),
                ..Default::default()
            };
            for input in inputs {
                let suppressed = clashes.is_some_and(|groups| {
                    groups
                        .iter()
                        .any(|g| g.members.contains(input) && chord_held(&g.members, held))
                });
                let unmodeled_chord_claimed =
                    map_unmodeled_members.is_some_and(|m| m.contains(input));
                if pressed.contains(input) && !suppressed && !unmodeled_chord_claimed {
                    tap_row.pressed_inputs.insert(input.clone());
                }
            }
            stats.push(tap_row);
        }
    }

    #[test]
    fn gamepad_axis_and_unknown_pad_variants_parse_to_nothing() {
        // GamepadAxis bindings live in the axislike map, which the
        // reader never walks; a button payload spelling we cannot
        // canonically name is dropped, not guessed.
        let mut rows = Vec::new();
        parse_typetag(r#"{"GamepadButton":"Other"}"#, "X", "m::A", &mut rows);
        parse_typetag(r#"{"UnrecognizedKind":"Whatever"}"#, "X", "m::A", &mut rows);
        assert!(rows.is_empty(), "{rows:?}");
    }

    #[test]
    fn reconcile_alarm_matrix() {
        let declared = vec![
            decl("Alive", "KeyJ", false),              // live: fires under press
            decl("DisabledPlant", "KeyN", false),      // disabled: ALARM
            decl("PressedNeverFired", "KeyO", false),  // pressed, never fired: ALARM
            decl("NeverPressed", "KeyP", false),       // no info: NO alarm
            decl("ChordMember", "KeyI", true),         // chord: NEVER alarms
            decl("ReEnabledThenFired", "KeyQ", false), // disabled once, fired anyway
        ];
        let stats = vec![
            stat("Alive", "KeyJ", 2, 1, false),
            stat("DisabledPlant", "KeyN", 1, 0, true),
            stat("PressedNeverFired", "KeyO", 3, 0, false),
            stat("NeverPressed", "KeyP", 0, 0, false),
            stat("ChordMember", "KeyI", 1, 0, false),
            stat("ReEnabledThenFired", "KeyQ", 1, 1, true),
        ];
        let evidence = LwRunEvidence { declared, stats };
        let live = ["KeyJ"]
            .into_iter()
            .map(String::from)
            .collect::<std::collections::BTreeSet<_>>();
        let out = reconcile(&evidence, &live);

        // Alarm discipline: exactly the two dead wirings fire, and
        // only one finding kind is alarm-grade.
        let dead: Vec<_> = out
            .findings
            .iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    super::super::surface::DiscoveryFindingKind::DeclaredButDead
                )
            })
            .collect();
        let inputs: Vec<&str> = dead.iter().map(|f| f.input.as_str()).collect();
        assert_eq!(
            inputs,
            ["KeyN", "KeyO"],
            "alarms: disabled + pressed-never-fired; a firing must \
             override the sticky disabled flag"
        );

        // H1: disabled-then-re-enabled-then-fired: the firing
        // overrides the sticky disabled evidence — grade ok, NO
        // alarm, and the per-arm detail must NOT be claimed.
        let reenabled = out.entries.iter().find(|e| e.input == "KeyQ").unwrap();
        assert!(matches!(
            reenabled.grade,
            super::super::provenance::ProvenanceGrade::ManagerPipelineOk
        ));
        assert!(reenabled.grade_is_consistent());
        assert!(!out.findings.iter().any(|f| f.input == "KeyQ"
            && matches!(
                f.kind,
                super::super::surface::DiscoveryFindingKind::DeclaredButDead
            )));

        // Per-arm alarm detail (M2): the disabled arm and the
        // pressed-never-fired arm must say what they proved.
        let disabled_alarm = dead.iter().find(|f| f.input == "KeyN").unwrap();
        assert!(disabled_alarm.detail.contains("disabled"));
        let pressed_alarm = dead.iter().find(|f| f.input == "KeyO").unwrap();
        assert!(
            pressed_alarm.detail.contains("never fired")
                && !pressed_alarm.detail.contains("disabled"),
            "the pressed-never-fired arm must not claim a disable"
        );

        // Alive: upgraded grade, TapObserved evidence at the
        // manager_pipeline stage.
        let alive = out.entries.iter().find(|e| e.input == "KeyJ").unwrap();
        assert!(matches!(
            alive.grade,
            super::super::provenance::ProvenanceGrade::ManagerPipelineOk
        ));
        assert!(alive
            .evidence
            .iter()
            .any(|e| matches!(e, super::super::surface::Evidence::TapObserved { stage } if stage == "manager_pipeline")));
        assert!(alive.grade_is_consistent());

        // Declared-not-tapped entries stay `Declared` and consistent.
        for input in ["KeyN", "KeyO", "KeyP", "KeyI"] {
            let e = out.entries.iter().find(|e| e.input == input).unwrap();
            assert!(
                matches!(e.grade, super::super::provenance::ProvenanceGrade::Declared),
                "{input} stays Declared"
            );
            assert!(e.grade_is_consistent());
        }

        // Chord member: note present, no alarm, no ContextUnverified.
        let chord = out.entries.iter().find(|e| e.input == "KeyI").unwrap();
        assert!(chord.notes.iter().any(|n| n.contains("chord")));
        assert!(!out.findings.iter().any(|f| f.input == "KeyI"));
    }

    /// HIGH-1: `fired_frames` is action-scoped while `pressed_frames`
    /// used to arm the pressed-never-fired alarm for EVERY binding of
    /// the action — a multi-bound action whose ALIVE binding was
    /// pressed would false-alarm its never-pressed siblings. The
    /// per-binding `pressed_inputs` evidence must attribute the arm.
    #[test]
    fn reconcile_multi_binding_alarm_attributes_the_pressed_binding_only() {
        // One action, two bindings: only KeyJ (the dead wiring) is
        // ever pressed; KeyK never sees a press. The action never
        // fires. Exactly KeyJ alarms — KeyK has no pressed-input
        // evidence and absence of a press proves nothing.
        {
            let declared = vec![decl("Dual", "KeyJ", false), decl("Dual", "KeyK", false)];
            let stats = vec![
                stat("Dual", "KeyJ", 2, 0, false),
                // Same (map, action) row observed twice (two
                // entities' ActionStates): the pressed-input union
                // is what feeds the alarm arm.
                stat("Dual", "KeyJ", 2, 0, false),
            ];
            let evidence = LwRunEvidence { declared, stats };
            let out = reconcile(&evidence, &Default::default());
            let dead: Vec<&str> = out
                .findings
                .iter()
                .filter(|f| {
                    matches!(
                        f.kind,
                        super::super::surface::DiscoveryFindingKind::DeclaredButDead
                    )
                })
                .map(|f| f.input.as_str())
                .collect();
            assert_eq!(
                dead,
                ["KeyJ"],
                "the pressed binding alarms; the never-pressed sibling must not \
                 (multi-binding false-positive, HIGH-1)"
            );
        }

        // Firing silences BOTH bindings' pressed-arms: `fired_frames`
        // is action-scoped, so wiring proven alive cannot also be
        // proven dead — even for the binding that never fired.
        {
            let declared = vec![decl("Dual", "KeyJ", false), decl("Dual", "KeyK", false)];
            let stats = vec![stat("Dual", "KeyJ", 2, 1, false)];
            let evidence = LwRunEvidence { declared, stats };
            let out = reconcile(&evidence, &Default::default());
            assert!(
                !out.findings.iter().any(|f| matches!(
                    f.kind,
                    super::super::surface::DiscoveryFindingKind::DeclaredButDead
                )),
                "an action that fired (via ANY binding) is wiring-alive: no \
                 binding of it may alarm"
            );
            // The fired action upgrades BOTH bindings —
            // ManagerPipelineOk is action-scoped truth.
            assert!(out.entries.iter().all(|e| matches!(
                e.grade,
                super::super::provenance::ProvenanceGrade::ManagerPipelineOk
            )));
        }
    }

    #[test]
    fn tap_ok_but_game_ignores_is_context_unverified_not_alarm() {
        // The honesty-spine case: wiring fires, sweep never saw game
        // liveness. NOTE, never alarm.
        let evidence = LwRunEvidence {
            declared: vec![decl("Ignored", "KeyH", false)],
            stats: vec![stat("Ignored", "KeyH", 1, 1, false)],
        };
        let live: std::collections::BTreeSet<String> = Default::default();
        let out = reconcile(&evidence, &live);
        assert!(out.findings.iter().any(|f| matches!(
            f.kind,
            super::super::surface::DiscoveryFindingKind::ContextUnverified
        )));
        assert!(!out.findings.iter().any(|f| matches!(
            f.kind,
            super::super::surface::DiscoveryFindingKind::DeclaredButDead
        )));
    }

    #[test]
    fn retraction_covers_all_declared_inputs() {
        let evidence = LwRunEvidence {
            declared: vec![decl("A", "KeyJ", false), decl("B", "KeyK", true)],
            stats: vec![],
        };
        let out = reconcile(&evidence, &Default::default());
        // Review round 6, item 3: a chord MEMBER does not declare a
        // solo press, so it retracts nothing — only solo rows
        // retract.
        assert_eq!(out.retracted_residue, ["KeyJ"]);
    }

    /// The sweep aggregation: many child reports, one run-equivalent
    /// evidence — declared rows dedupe by full identity, stats rows
    /// merge per (action_map, action) with summed counters, OR'd
    /// disabled flag, and unioned `pressed_inputs` (so the HIGH-1
    /// per-binding gate survives aggregation). `None` when no
    /// child declared anything.
    #[test]
    fn aggregate_lw_evidence_merges_child_reports() {
        use crate::state::PlaytestReport;

        let mut a = PlaytestReport::crashed_empty();
        a.lw_declared = vec![decl("Live", "KeyJ", false), decl("Ignored", "KeyO", false)];
        a.lw_tap_stats = vec![stat("Live", "KeyJ", 1, 1, false)];

        // Second child: same declared rows (deduped), plus its OWN
        // tap of the same action from a different press frame and a
        // disabled sibling row.
        let mut b = PlaytestReport::crashed_empty();
        b.lw_declared = vec![decl("Ignored", "KeyO", false), decl("Live", "KeyJ", false)];
        b.lw_tap_stats = vec![stat("Live", "KeyJ", 1, 0, false)];

        let evidence =
            aggregate_lw_evidence(&[&a, &b]).expect("declared rows exist: evidence expected");
        assert_eq!(
            evidence.declared.len(),
            2,
            "identical declared rows across children dedupe to one each"
        );
        // Deterministic (action_map, action, input) order.
        assert_eq!(
            evidence
                .declared
                .iter()
                .map(|d| d.action.as_str())
                .collect::<Vec<_>>(),
            ["Ignored", "Live"]
        );
        assert_eq!(evidence.stats.len(), 1, "same (map, action) merges");
        let row = &evidence.stats[0];
        assert_eq!(
            (row.pressed_frames, row.fired_frames, row.disabled),
            (2, 1, false)
        );
        assert_eq!(
            row.pressed_inputs,
            std::iter::once("KeyJ".to_string()).collect::<std::collections::BTreeSet<_>>(),
            "per-binding evidence unions (still just KeyJ — only KeyJ was pressed)"
        );

        // A child with no Leafwing state contributes nothing; all
        // empty → None (honest absence).
        let empty = PlaytestReport::crashed_empty();
        assert!(aggregate_lw_evidence(&[&empty, &empty]).is_none());
    }

    /// Review round 2, item 1: two entities often share one InputMap
    /// (per-player clones), so identical rows arrive interleaved
    /// with different rows. The canonical sort must order by EVERY
    /// field (chord_group included), or the duplicates land apart
    /// and `dedup` — which only removes ADJACENT equals — keeps
    /// both, doubling the reconciliation's entries, residues and
    /// alarms. Same fix, same rule for `aggregate_lw_evidence`.
    #[test]
    fn shared_input_map_clones_dedupe_even_interleaved_with_other_rows() {
        // One map with Save = Ctrl+S and Save2 = Ctrl+Shift+S, two
        // entities' worth of rows interleaved: Save, Save2, Save,
        // Save2 — clones never adjacent.
        let ctrl_s = |group: Option<Vec<String>>| LwDeclaration {
            action: "Save".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: group,
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let ctrl_shift_s = |group: Option<Vec<String>>| LwDeclaration {
            action: "Save2".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: group,
            chord_raw_len: 3,
            action_map: "test::GameAction".to_string(),
        };
        let s_group = Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]);
        let ss_group = Some(vec![
            "ControlLeft".to_string(),
            "ShiftLeft".to_string(),
            "KeyS".to_string(),
        ]);
        // The interleaved arrival order a two-entity walk produces.
        let mut rows = vec![
            ctrl_s(s_group.clone()),
            ctrl_shift_s(ss_group.clone()),
            ctrl_s(s_group.clone()),
            ctrl_shift_s(ss_group.clone()),
        ];
        sort_dedup_rows(&mut rows);
        assert_eq!(
            rows.len(),
            2,
            "every field participates in the sort, so identical rows land adjacent: {rows:?}"
        );
        assert_eq!(rows[0].chord_group, s_group);
        assert_eq!(rows[1].chord_group, ss_group);

        // The aggregation walks the same rule: the same two rows
        // spread across two children's reports still dedupe.
        use crate::state::PlaytestReport;
        let mut a = PlaytestReport::crashed_empty();
        a.lw_declared = vec![ctrl_s(s_group.clone()), ctrl_shift_s(ss_group.clone())];
        let mut b = PlaytestReport::crashed_empty();
        b.lw_declared = vec![ctrl_shift_s(ss_group.clone()), ctrl_s(s_group.clone())];
        let evidence = aggregate_lw_evidence(&[&a, &b]).expect("rows exist");
        assert_eq!(evidence.declared.len(), 2, "{:?}", evidence.declared);
    }

    /// M1: LW serializes `MouseButton` as the bare variant name
    /// ("Left"/"Back"/…) and the reader must map it into the
    /// scenario-canonical mouse space via
    /// `normalize_mouse_button_name` — never through
    /// `normalize_key_name` (whose "left" spelling means ArrowLeft).
    /// All five canonical buttons must join; keys must never become
    /// mouse names and vice versa.
    #[test]
    fn mouse_button_payloads_join_canonical_mouse_names() {
        for (raw, canonical) in [
            ("Left", "Left"),
            ("Right", "Right"),
            ("Middle", "Middle"),
            ("Back", "Back"),
            ("Forward", "Forward"),
        ] {
            let input = decode_payload("MouseButton", &serde_json::Value::String(raw.into()));
            assert_eq!(
                input,
                Some(DecodedInput::Mouse(canonical.to_string())),
                "MouseButton::{raw} must join the canonical mouse space"
            );
        }
        // Unknown mouse variants are dropped, not guessed.
        assert!(
            decode_payload("MouseButton", &serde_json::Value::String("Other".into())).is_none()
        );
        // The key path is untouched: "Left" as a KEY payload would
        // mean nothing (KeyCode has no "Left" variant), and the
        // canonical mouse names never leak into key normalization.
        assert_eq!(
            decode_payload("KeyCode", &serde_json::Value::String("KeyJ".into())),
            Some(DecodedInput::Key("KeyJ".to_string()))
        );
        // Chord member mouse buttons fan out with the same mapping.
        let mut rows = Vec::new();
        parse_typetag(
            r#"{"ButtonlikeChord":[{"MouseButton":"Left"},{"KeyCode":"KeyJ"}]}"#,
            "Combo",
            "m::A",
            &mut rows,
        );
        assert!(rows
            .iter()
            .any(|r| r.chord && r.input == "Left" && r.input_kind == "MouseButton"));
        assert!(rows
            .iter()
            .any(|r| r.chord && r.input == "KeyJ" && r.input_kind == "KeyCode"));
    }

    /// Review round 3, item 4: the canonical sort must order by
    /// EVERY field — `chord` included — or a SOLO row and an
    /// INCOMPLETE-CHORD row for the same action and input (a Super
    /// member leaves the chord without a group) interleave with
    /// different rows and `dedup` keeps both copies.
    #[test]
    fn solo_and_incomplete_chord_rows_for_one_input_still_dedupe() {
        let solo = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: false,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "m::A".to_string(),
        };
        let incomplete = LwDeclaration {
            // Same action, same input, same map: everything but
            // `chord` (and the None group they share).
            chord: true,
            ..solo.clone()
        };
        // Interleaved clones of both, as a two-entity walk emits
        // them.
        let mut rows = vec![solo.clone(), incomplete.clone(), solo, incomplete.clone()];
        sort_dedup_rows(&mut rows);
        assert_eq!(
            rows.len(),
            2,
            "every field sorts, so equal rows land adjacent: {rows:?}"
        );
        assert!(rows.iter().any(|r| !r.chord));
        assert!(rows.iter().any(|r| r.chord && r.chord_group.is_none()));
    }

    /// Review round 5, item 1: one action bound to two chords sharing
    /// a member (Redo = Ctrl+Y and Ctrl+Shift+Z) yields TWO
    /// ControlLeft rows — different `chord_group`s, identical
    /// reconcile-wise. The reconcile must emit ONE entry (and one
    /// residue claim) per (action_map, action, input, chord), not
    /// one per declaration row.
    #[test]
    fn shared_chord_members_collapse_to_one_reconcile_entry() {
        let group = |members: &[&str]| -> Option<Vec<String>> {
            Some(members.iter().map(|m| m.to_string()).collect())
        };
        // Redo = Ctrl+Y, Ctrl+Shift+Z: ControlLeft appears in both
        // chords — plus the ModifierKey-vs-KeyCode spelling of the
        // same key, which also lands as near-duplicate rows.
        let declared = vec![
            LwDeclaration {
                action: "Redo".to_string(),
                input: "ControlLeft".to_string(),
                input_kind: "KeyCode".to_string(),
                chord: true,
                chord_group: group(&["ControlLeft", "KeyY"]),
                chord_raw_len: 2,
                action_map: "test::GameAction".to_string(),
            },
            LwDeclaration {
                action: "Redo".to_string(),
                input: "ControlLeft".to_string(),
                input_kind: "KeyCode".to_string(),
                chord: true,
                chord_group: group(&["ControlLeft", "ShiftLeft", "KeyZ"]),
                chord_raw_len: 3,
                action_map: "test::GameAction".to_string(),
            },
            LwDeclaration {
                action: "Redo".to_string(),
                input: "KeyY".to_string(),
                input_kind: "KeyCode".to_string(),
                chord: true,
                chord_group: group(&["ControlLeft", "KeyY"]),
                chord_raw_len: 2,
                action_map: "test::GameAction".to_string(),
            },
            // A SOLO row for the same input keeps its own entry:
            // `chord` is part of the identity.
            decl("Undo", "ControlLeft", false),
        ];
        let evidence = LwRunEvidence {
            declared,
            stats: vec![],
        };
        let reconciled = reconcile_impl(&evidence, None);
        let ctrl_entries = reconciled
            .entries
            .iter()
            .filter(|e| e.input == "ControlLeft")
            .count();
        assert_eq!(
            ctrl_entries, 2,
            "one CHORD entry and one SOLO entry for ControlLeft, not one per row: {:#?}",
            reconciled.entries
        );
        let chord_residues = reconciled
            .retracted_residue
            .iter()
            .filter(|r| *r == "ControlLeft")
            .count();
        assert_eq!(chord_residues, 1, "residue claims dedupe (sorted + dedup)");
    }

    /// Review round 6, item 3: a chord MEMBER does not declare a
    /// solo press — its row retracts no draft residue, so an
    /// honest DiscoveredButUndeclared finding survives a raw,
    /// undeclared press of that key.
    #[test]
    fn chord_member_rows_retract_no_residue() {
        let evidence = LwRunEvidence {
            declared: vec![
                decl("Save", "KeyJ", false),     // solo: retracts
                decl("SaveChord", "KeyJ", true), // chord member: does not
            ],
            stats: vec![],
        };
        let out = reconcile_without_liveness(&evidence);
        assert_eq!(
            out.retracted_residue
                .iter()
                .filter(|r| *r == "KeyJ")
                .count(),
            1,
            "only the SOLO row retracts KeyJ: {:#?}",
            out.retracted_residue
        );
    }

    /// Review round 6, item 3 (main-parity): a ModifierKey chord
    /// member got NO surface entry on main (the reader could not
    /// decode it) — a modifier press alone is the chord's business.
    /// Keep exactly that.
    #[test]
    fn chord_member_modifier_key_rows_get_no_surface_entry() {
        let modifier_member = LwDeclaration {
            action: "SaveChord".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let evidence = LwRunEvidence {
            declared: vec![modifier_member, decl("Solo", "KeyK", false)],
            stats: vec![],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.entries.iter().any(|e| e.input == "ControlLeft"),
            "a chord-member modifier keeps main's no-entry behaviour: {:#?}",
            out.entries
        );
        assert!(out.entries.iter().any(|e| e.input == "KeyK"));
    }

    /// Review round 6, item 4 (rounds 7-9, generalized and made
    /// per-frame): a solo row whose input is a member of another
    /// action's chord group keeps its press credit EXCEPT on frames
    /// where that chord is fully held — Leafwing's
    /// `PrioritizeLongest` suppresses the shorter action (Sprint =
    /// Shift under Crouch = Shift+C) only then, so the withheld
    /// credit mirrors it exactly. Round 7 extended this from solo
    /// ModifierKey rows to ANY solo row clashing with a chord
    /// member; round 9 made it per-frame.
    #[test]
    fn solo_modifier_key_rows_never_join_the_press_join_or_alarm() {
        // Crouch = ModifierKey::Shift + KeyC, and Sprint = Shift
        // alone: Shift clashes with the chord.
        let crouch_mod = LwDeclaration {
            action: "Crouch".to_string(),
            input: "ShiftLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ShiftLeft".to_string(), "KeyC".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let sprint = LwDeclaration {
            action: "Sprint".to_string(),
            input: "ShiftLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: false,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        };
        // The tap, per frame: a ShiftLeft press WITH KeyC held (the
        // chord fully held) must not credit Sprint — but a Shift
        // press ALONE still credits (no chord held, no suppression:
        // Sprint really was pressed).
        let mut stats = Vec::new();
        let pressed = std::iter::once("ShiftLeft".to_string()).collect();
        let held = std::iter::once("ShiftLeft".to_string()).collect();
        tap_manager_pipeline_inputless(
            &sprint,
            &[crouch_mod.clone(), sprint.clone()],
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.contains("ShiftLeft"),
            "a solo Shift press credits (no chord held): {stats:?}"
        );
        // Review round 10, item 2: HELD, not just-pressed. Hold
        // KeyC down, THEN tap Shift — only Shift is just-pressed,
        // but the chord is fully held, so the credit is withheld.
        let mut stats = Vec::new();
        let pressed = std::iter::once("ShiftLeft".to_string()).collect();
        let held = ["ShiftLeft", "KeyC"]
            .iter()
            .map(|k| k.to_string())
            .collect();
        tap_manager_pipeline_inputless(
            &sprint,
            &[crouch_mod.clone(), sprint.clone()],
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "a chord held ACROSS presses (hold KeyC, tap Shift) still withholds the credit: {stats:?}"
        );
        let mut stats = Vec::new();
        let pressed = ["ShiftLeft", "KeyC"]
            .iter()
            .map(|k| k.to_string())
            .collect::<std::collections::BTreeSet<_>>();
        let held = pressed.clone();
        tap_manager_pipeline_inputless(
            &sprint,
            &[crouch_mod.clone(), sprint.clone()],
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "a fully-held clashing chord withholds the Shift credit: {stats:?}"
        );
        // A KeyCode row still joins: the exclusion needs a clash.
        let key_row = decl("Sprint", "KeyW", false);
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyW".to_string()).collect();
        let held = std::iter::once("KeyW".to_string()).collect();
        tap_manager_pipeline_inputless(
            &key_row,
            std::slice::from_ref(&key_row),
            &pressed,
            &held,
            &mut stats,
        );
        assert_eq!(stats.len(), 1, "a non-clashing row still joins: {stats:?}");

        // The ALARM side: the run never credited Sprint a press
        // (all its presses sat under the fully-held Crouch chord),
        // so pressed-never-fired never arms; the CREDITED solo
        // press arm would, proving per-frame precision.
        let evidence = LwRunEvidence {
            declared: vec![crouch_mod, sprint],
            // All of Sprint's presses sat under the fully-held
            // Crouch chord: per-frame suppression withheld every
            // credit, so pressed_inputs (the alarm's evidence)
            // stayed empty — no arm.
            stats: vec![LwTapStats {
                action: "Sprint".to_string(),
                action_map: "test::GameAction".to_string(),
                pressed_frames: 3,
                pressed_inputs: Default::default(),
                fired_frames: 0,
                disabled: false,
            }],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.findings.iter().any(|f| f.input == "ShiftLeft"),
            "a solo ModifierKey pressed only under its clashing chord never alarms: {:#?}",
            out.findings
        );
    }

    /// Review round 7: a solo KEYCODE binding that is a member of
    /// ANOTHER action's chord (Shoot = KeyS, Save = Ctrl+S) is
    /// clash-suppressed too — pressing Ctrl+S makes Leafwing's
    /// `PrioritizeLongest` suppress Shoot, so the tap must not
    /// credit the KeyS press to Shoot, and the reconcile must not
    /// alarm on its silence.
    #[test]
    fn a_solo_keycode_member_of_another_actions_chord_is_clash_suppressed() {
        // Save = ModifierKey::Control + KeyS (the chord), Shoot =
        // KeyS alone (the clash victim).
        let save_mod = LwDeclaration {
            action: "Save".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let save_key = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let shoot = decl("Shoot", "KeyS", false);
        // The tap, per frame: pressing Ctrl+S (both members, the
        // chord fully held) must not credit KeyS to Shoot — but the
        // binding STAYS in the join (a row exists, its credit for
        // this frame is simply withheld).
        let mut stats = Vec::new();
        let pressed = ["ControlLeft", "KeyS"]
            .iter()
            .map(|k| k.to_string())
            .collect::<std::collections::BTreeSet<_>>();
        let held = pressed.clone();
        tap_manager_pipeline_inputless(
            &shoot,
            &[save_mod.clone(), save_key.clone(), shoot.clone()],
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty() && stats[0].pressed_frames == 0,
            "a fully-held clashing chord withholds the press credit: {stats:?}"
        );
        // Review round 9, item 2: the same key tapped ALONE (no
        // Ctrl held) still credits — a genuinely dead Shoot can
        // still be proven.
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = std::iter::once("KeyS".to_string()).collect();
        tap_manager_pipeline_inputless(
            &shoot,
            &[save_mod, save_key, shoot.clone()],
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.contains("KeyS"),
            "a solo tap of the clashing key still credits (per-frame suppression): {stats:?}"
        );
        // The ALARM: with the credit withheld on chord frames only,
        // no static veto remains — but pressed_inputs from chord
        // frames never reach the reconcile, so a Shoot pressed ONLY
        // under Ctrl+S still never alarms...
        let evidence = LwRunEvidence {
            declared: vec![
                LwDeclaration {
                    action: "Save".to_string(),
                    input: "ControlLeft".to_string(),
                    input_kind: "ModifierKey".to_string(),
                    chord: true,
                    chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
                    chord_raw_len: 2,
                    action_map: "test::GameAction".to_string(),
                },
                LwDeclaration {
                    action: "Save".to_string(),
                    input: "KeyS".to_string(),
                    input_kind: "KeyCode".to_string(),
                    chord: true,
                    chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
                    chord_raw_len: 2,
                    action_map: "test::GameAction".to_string(),
                },
                decl("Shoot", "KeyS", false),
            ],
            // Shoot was never credited a press (all its presses sat
            // under a fully-held Ctrl+S, and per-frame suppression
            // withheld the credit): pressed_frames ticked
            // diagnostically, but pressed_inputs — the alarm's
            // evidence — stayed empty. No alarm arm.
            stats: vec![LwTapStats {
                action: "Shoot".to_string(),
                action_map: "test::GameAction".to_string(),
                pressed_frames: 5,
                pressed_inputs: Default::default(),
                fired_frames: 0,
                disabled: false,
            }],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.findings.iter().any(|f| f.input == "KeyS"
                && f.kind == super::super::surface::DiscoveryFindingKind::DeclaredButDead),
            "a press credited only on fully-held-chord frames never arms the alarm: {:#?}",
            out.findings
        );
        // ...but a Shoot tapped alone (the credited press in
        // pressed_inputs) and still dead DOES alarm — item 2's
        // whole point: a genuinely dead clashing binding is not
        // silenced for the run.
        let evidence = LwRunEvidence {
            declared: vec![
                LwDeclaration {
                    action: "Save".to_string(),
                    input: "ControlLeft".to_string(),
                    input_kind: "ModifierKey".to_string(),
                    chord: true,
                    chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
                    chord_raw_len: 2,
                    action_map: "test::GameAction".to_string(),
                },
                LwDeclaration {
                    action: "Save".to_string(),
                    input: "KeyS".to_string(),
                    input_kind: "KeyCode".to_string(),
                    chord: true,
                    chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
                    chord_raw_len: 2,
                    action_map: "test::GameAction".to_string(),
                },
                decl("Shoot", "KeyS", false),
            ],
            // Shoot WAS credited a press (a solo tap, no chord held)
            // and never fired: the alarm must stay.
            stats: vec![stat("Shoot", "KeyS", 1, 0, false)],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            out.findings.iter().any(|f| f.input == "KeyS"),
            "a clashing binding with a credited solo press still alarms when dead: {:#?}",
            out.findings
        );
        let evidence = LwRunEvidence {
            declared: vec![decl("Ghost", "KeyG", false)],
            stats: vec![stat("Ghost", "KeyG", 2, 0, false)],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            out.findings.iter().any(|f| f.input == "KeyG"),
            "a non-clashing dead solo row still alarms: {:#?}",
            out.findings
        );
    }

    /// Review round 8, item 1: clash suppression gates the PRESS
    /// arm only. PrioritizeLongest explains a missing firing after
    /// a press; an action disabled at every tapped frame is dead
    /// with no press needed — main's alarm, unrestored by the
    /// exemption.
    #[test]
    fn clash_suppression_never_vetoes_the_disabled_arm() {
        // Shoot = KeyS disabled all run; KeyS sits in Save's chord.
        let save_mod = LwDeclaration {
            action: "Save".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let save_key = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        // Disabled AND never pressed: the disabled arm must still
        // alarm — the clash set explains nothing here.
        let evidence = LwRunEvidence {
            declared: vec![save_mod, save_key, decl("Shoot", "KeyS", false)],
            stats: vec![stat("Shoot", "KeyS", 0, 0, true)],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            out.findings.iter().any(|f| f.input == "KeyS"),
            "a disabled action alarms whatever chord claims its key: {:#?}",
            out.findings
        );
    }

    /// Review round 8, item 2: an action never clashes with ITSELF —
    /// Leafwing's resolve_clash skips same-action pairs — so an
    /// action's OWN chord groups never exempt its solo bindings.
    /// Save bound to KeyS AND Ctrl+S keeps its
    /// pressed-never-fired alarm.
    #[test]
    fn an_actions_own_chord_never_exempts_its_solo_binding() {
        let save_mod = LwDeclaration {
            action: "Save".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let save_key = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        // KeyS pressed, Save never fired: the Ctrl+S chord is Save's
        // OWN — it does not exempt the solo KeyS row, and the
        // pressed-never-fired alarm must stay.
        let evidence = LwRunEvidence {
            declared: vec![save_mod, save_key, decl("Save", "KeyS", false)],
            stats: vec![stat("Save", "KeyS", 4, 0, false)],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            out.findings.iter().any(|f| f.input == "KeyS"),
            "an action's own chord never exempts its solo binding: {:#?}",
            out.findings
        );
        // The tap join agrees: a solo KeyS press credits Save.
        let solo_save = decl("Save", "KeyS", false);
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = std::iter::once("KeyS".to_string()).collect();
        tap_manager_pipeline_inputless(
            &solo_save,
            std::slice::from_ref(&solo_save),
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.iter().any(|s| s.pressed_inputs.contains("KeyS")),
            "a solo row survives its own action's chord in the join: {stats:?}"
        );
    }

    /// Review round 8, item 3: a "chord" of fewer than TWO members
    /// is not a chord — Leafwing's clashes_with requires
    /// `group.len() > 1`. A single-member group
    /// (ButtonlikeChord::from_single(KeyS), or a duplicate-member
    /// group normalized down to one key) suppresses nothing and
    /// must not exempt Shoot = KeyS.
    #[test]
    fn single_member_chord_groups_never_exempt_anything() {
        // from_single(KeyS): the group is [KeyS] alone.
        let single = LwDeclaration {
            action: "FakeChord".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["KeyS".to_string()]),
            chord_raw_len: 1,
            action_map: "test::GameAction".to_string(),
        };
        // Shoot = KeyS pressed, never fired: no suppression — the
        // alarm must stay.
        let evidence = LwRunEvidence {
            declared: vec![single, decl("Shoot", "KeyS", false)],
            stats: vec![stat("Shoot", "KeyS", 3, 0, false)],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            out.findings.iter().any(|f| f.input == "KeyS"),
            "a one-member group suppresses nothing: {:#?}",
            out.findings
        );
        // The tap join agrees.
        let shoot = decl("Shoot", "KeyS", false);
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = std::iter::once("KeyS".to_string()).collect();
        tap_manager_pipeline_inputless(
            &shoot,
            std::slice::from_ref(&shoot),
            &pressed,
            &held,
            &mut stats,
        );
        assert!(
            stats.iter().any(|s| s.pressed_inputs.contains("KeyS")),
            "a one-member group exempts nothing in the join: {stats:?}"
        );
    }

    /// A RON-loaded duplicate-member chord — `ButtonlikeChord([KeyS,
    /// KeyS])` — keeps its duplicate to Leafwing (the binding holds
    /// TWO members, `clashes_with` sees len 2 and PrioritizeLongest
    /// culls `Simple(KeyS)` while the chord is held), while row dedup
    /// collapses the reader's rows to one member. The clash model
    /// reads the binding's RAW member count (`chord_raw_len`), so
    /// the normalized-one-member group still counts as a 2-input
    /// chord: Shoot = KeyS is suppressed while Ctrl... no — while the
    /// chord is held, exactly like Leafwing, and a genuinely dead
    /// Shoot still alarms when tapped alone.
    #[test]
    fn a_duplicate_member_chord_still_counts_as_two_inputs() {
        // Save = ButtonlikeChord([KeyS, KeyS]): both member rows are
        // identical after decoding, so row dedup keeps ONE — the
        // group normalizes to [KeyS], but the RAW count rides the
        // row: Leafwing sees a 2-input chord.
        let dup = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["KeyS".to_string()]),
            chord_raw_len: 2, // [KeyS, KeyS] as the game declared it
            action_map: "test::GameAction".to_string(),
        };
        let shoot = decl("Shoot", "KeyS", false);
        let declared = vec![dup, shoot.clone()];
        // The clash groups for Shoot must still hold the
        // [KeyS]-normalized group at len 2 — the raw count.
        let groups = chord_clash_groups(&declared, "test::GameAction", "Shoot");
        assert!(
            groups.len() == 1
                && groups[0].members == vec!["KeyS".to_string()]
                && groups[0].len == 2,
            "a duplicate-member chord keeps its raw 2-input len: {groups:?}"
        );
        // The tap: a KeyS press with the chord held (KeyS down) is
        // suppressed; a KeyS press ALONE... is indistinguishable
        // here (the chord's only member IS KeyS), so the realistic
        // scenario is the run never crediting Shoot — and no false
        // alarm.
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = std::iter::once("KeyS".to_string()).collect();
        tap_manager_pipeline_inputless(&shoot, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "the duplicate-member chord suppresses the solo KeyS press: {stats:?}"
        );
        // And the reconcile: Shoot never fired, was never credited a
        // press — no DeclaredButDead (the OLD model collapsed the
        // group to one member, kept the credit, and raised a FALSE
        // alarm).
        let evidence = LwRunEvidence {
            declared,
            stats: vec![LwTapStats {
                action: "Shoot".to_string(),
                action_map: "test::GameAction".to_string(),
                pressed_frames: 4,
                pressed_inputs: Default::default(),
                fired_frames: 0,
                disabled: false,
            }],
        };
        let out = reconcile_without_liveness(&evidence);
        assert!(
            !out.findings.iter().any(|f| f.input == "KeyS"
                && f.kind == super::super::surface::DiscoveryFindingKind::DeclaredButDead),
            "a duplicate-member chord's suppressed press never fuels a false DeclaredButDead: {:#?}",
            out.findings
        );
    }

    /// Review round 10, item 1: the per-(map, action) clash-group
    /// list is NEVER filtered per binding. Shoot = KeyS + KeyX next
    /// to Save = Ctrl+S: the group [ControlLeft, KeyS] survives the
    /// KeyX pass, so a KeyS press under a held Ctrl is still
    /// withheld — an in-place filter would let KeyX eat the group
    /// and the false alarm return.
    #[test]
    fn a_second_solo_binding_does_not_eat_the_first_ones_clash_group() {
        let save_mod = LwDeclaration {
            action: "Save".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let save_key = LwDeclaration {
            action: "Save".to_string(),
            input: "KeyS".to_string(),
            input_kind: "KeyCode".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "KeyS".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let shoot_s = decl("Shoot", "KeyS", false);
        let shoot_x = decl("Shoot", "KeyX", false);
        let declared = [save_mod, save_key, shoot_s.clone(), shoot_x];
        // Shoot's group list must still hold [ControlLeft, KeyS]
        // AFTER the KeyX row was visited — and the KeyS frame reads
        // it.
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = ["ControlLeft", "KeyS"]
            .iter()
            .map(|k| k.to_string())
            .collect();
        tap_manager_pipeline_inputless(&shoot_s, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "the group [ControlLeft, KeyS] survives the KeyX pass and withholds the KeyS credit: {stats:?}"
        );
        // The same key tapped alone still credits.
        let mut stats = Vec::new();
        let pressed = std::iter::once("KeyS".to_string()).collect();
        let held = std::iter::once("KeyS".to_string()).collect();
        tap_manager_pipeline_inputless(&shoot_s, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.contains("KeyS"),
            "the second solo binding does not silence the first one's solo tap: {stats:?}"
        );
    }

    /// Review round 10, item 3: a chord with a MOUSE member
    /// (Ctrl+MouseLeft = Grab) counts as held when Ctrl is down and
    /// the left button is held — the clash set sees held mouse
    /// buttons, so a solo Ctrl row (Shoot = Ctrl... absurd, say
    /// PanCamera = ControlLeft) is suppressed during the
    /// Ctrl+click. Leafwing does suppress the shorter action then,
    /// so the credit must be withheld.
    #[test]
    fn mouse_chord_members_count_as_held() {
        let grab_mod = LwDeclaration {
            action: "Grab".to_string(),
            input: "ControlLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "Left".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let grab_mouse = LwDeclaration {
            action: "Grab".to_string(),
            input: "Left".to_string(),
            input_kind: "MouseButton".to_string(),
            chord: true,
            chord_group: Some(vec!["ControlLeft".to_string(), "Left".to_string()]),
            chord_raw_len: 2,
            action_map: "test::GameAction".to_string(),
        };
        let solo_ctrl = decl("PanCamera", "ControlLeft", false);
        let declared = [grab_mod, grab_mouse, solo_ctrl.clone()];
        // Ctrl down, left button held: the chord is fully held and
        // the solo Ctrl credit withheld.
        let mut stats = Vec::new();
        let pressed = std::iter::once("ControlLeft".to_string()).collect();
        let held = ["ControlLeft", "Left"]
            .iter()
            .map(|k| k.to_string())
            .collect();
        tap_manager_pipeline_inputless(&solo_ctrl, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "a mouse-bearing chord fully held suppresses the solo Ctrl: {stats:?}"
        );
        // Without the click, the solo Ctrl credits normally.
        let mut stats = Vec::new();
        let pressed = std::iter::once("ControlLeft".to_string()).collect();
        let held = std::iter::once("ControlLeft".to_string()).collect();
        tap_manager_pipeline_inputless(&solo_ctrl, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.contains("ControlLeft"),
            "no click held: the solo Ctrl credits: {stats:?}"
        );
    }

    /// Review round 10, item 4: Leafwing's decompose expands each
    /// `ModifierKey` member into BOTH physical sides, so
    /// `from_single(ModifierKey::Shift)` is a TWO-input chord to
    /// `clashes_with` and DOES suppress Sprint = ShiftLeft — the
    /// decompressed count, not the normalized list length, decides
    /// whether a group is a chord at all.
    #[test]
    fn a_solo_modifier_key_chord_decompresses_to_two_and_suppresses() {
        // Sprint action bound SOLO to ShiftLeft, plus Crouch bound
        // to a single ModifierKey::Shift (decomposes [ShiftLeft,
        // ShiftRight], len 2 — a real clash for Sprint).
        let crouch_mod = LwDeclaration {
            action: "Crouch".to_string(),
            input: "ShiftLeft".to_string(),
            input_kind: "ModifierKey".to_string(),
            chord: true,
            chord_group: Some(vec!["ShiftLeft".to_string()]),
            chord_raw_len: 1,
            action_map: "test::GameAction".to_string(),
        };
        let sprint = decl("Sprint", "ShiftLeft", false);
        let declared = [crouch_mod, sprint.clone()];
        // Shift held: the Crouch "chord" (decomposed len 2) is fully
        // held — Sprint's press credit is withheld.
        let mut stats = Vec::new();
        let pressed = std::iter::once("ShiftLeft".to_string()).collect();
        let held = std::iter::once("ShiftLeft".to_string()).collect();
        tap_manager_pipeline_inputless(&sprint, &declared, &pressed, &held, &mut stats);
        assert!(
            stats.len() == 1 && stats[0].pressed_inputs.is_empty(),
            "from_single(ModifierKey::Shift) decomposes to 2 inputs and suppresses Sprint: {stats:?}"
        );
        // Sanity: a plain KeyCode single-member group is NOT a
        // chord (already covered by
        // single_member_chord_groups_never_exempt_anything) — this
        // test pins the modifier-members-count-twice rule only.
    }

    /// Review round 9, item 3: clash suppression applies only under
    /// Leafwing's default `PrioritizeLongest`. Under `PressAll` the
    /// shorter action fires too, so no press credit is withheld —
    /// the reflected `ClashStrategy` resource, when the game
    /// registers and inserts one, decides. No resource (or an
    /// unreadable one) means the default strategy, and the
    /// conservative default is to suppress. Leafwing ships the type
    /// without `Reflect`, so the test drives the lookup through a
    /// REFLECTED STAND-IN under its own path (the lookup is by type
    /// path, exactly what a game registering a stand-in produces).
    #[test]
    fn press_all_disables_clash_suppression() {
        use bevy_ecs::prelude::*;
        use bevy_reflect::Reflect;

        // The wire shape the reader reflects: a Resource-deriving
        // enum with ClashStrategy's variant spellings, carrying the
        // reflected-component data the resource route reads through
        // (Bevy's reflected resources are read via the resource
        // ENTITY's component).
        #[derive(Resource, Reflect, Default, PartialEq, Eq, Clone, Copy, Debug)]
        #[reflect(Component)]
        enum StrategyStandIn {
            #[default]
            PrioritizeLongest,
            PressAll,
        }

        let mut world = World::new();
        let registry_arc = bevy_ecs::reflect::AppTypeRegistry::default();
        let mut registry = registry_arc.write();
        let path = <StrategyStandIn as bevy_reflect::TypePath>::type_path().to_owned();

        // With NO registration: the default strategy applies —
        // suppress.
        assert!(
            clash_strategy_enables_suppression(&world, &registry, &path),
            "not registered: the default PrioritizeLongest applies"
        );
        // Registered but NOT inserted: still the default.
        registry.register::<StrategyStandIn>();
        assert!(
            clash_strategy_enables_suppression(&world, &registry, &path),
            "registered but absent: the default PrioritizeLongest applies"
        );
        // Inserted as PressAll: NO suppression.
        world.insert_resource(StrategyStandIn::PressAll);
        assert!(
            !clash_strategy_enables_suppression(&world, &registry, &path),
            "PressAll never suppresses the shorter action"
        );
        // Inserted as PrioritizeLongest: suppression.
        world.insert_resource(StrategyStandIn::PrioritizeLongest);
        assert!(
            clash_strategy_enables_suppression(&world, &registry, &path),
            "an explicit PrioritizeLongest suppresses"
        );
        drop(registry);
    }
}
