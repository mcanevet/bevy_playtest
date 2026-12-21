//! Shared physical-input primitives for the declared input tiers.
//!
//! The Leafwing tier ([`super::lw`]) and the `bevy_enhanced_input`
//! tier ([`super::bei`]) both need the same two backend-neutral
//! primitives, read straight from the engine — never from either
//! input manager:
//!
//! - [`pressed_inputs_this_frame`]: the inputs that transitioned to
//!   down THIS frame, read from the engine's `ButtonInput` resources
//!   and canonicalized into the scenario's name spaces. The tiers
//!   differ only in scope (Leafwing asks keys-only; BEI asks keys
//!   and mouse), so one walker with an explicit scope flag replaces
//!   two near-identical bodies without touching either tier's
//!   semantics.
//! - [`canonical_pad_variant`]: the case-and-underscore-insensitive
//!   match from a Rust enum variant spelling (`LeftStickX`,
//!   `DPadUp`) to a canonical pad name, shared by the two readers
//!   and the source scan.

use bevy_ecs::prelude::World;

/// The inputs that transitioned to down THIS frame, canonicalized.
/// Keys always; mouse buttons additionally when `include_mouse`.
/// Names are canonicalized like the declaration rows so the two
/// join on identical strings.
pub(crate) fn pressed_inputs_this_frame(
    world: &World,
    include_mouse: bool,
) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    if let Some(input) =
        world.get_resource::<bevy_input::ButtonInput<bevy_input::keyboard::KeyCode>>()
    {
        for code in input.get_just_pressed() {
            let raw = format!("{code:?}");
            if let Some(name) = crate::scenario::normalize_key_name(&raw) {
                out.insert(name.to_string());
            }
        }
    }
    if include_mouse {
        if let Some(input) =
            world.get_resource::<bevy_input::ButtonInput<bevy_input::mouse::MouseButton>>()
        {
            for button in input.get_just_pressed() {
                let raw = format!("{button:?}");
                if let Some(name) = crate::scenario::normalize_mouse_button_name(&raw) {
                    out.insert(name.to_string());
                }
            }
        }
    }
    out
}

/// Canonical pad name for a Rust enum variant spelling
/// (`LeftStickX`, `DPadUp`): the scenario's canonical names are
/// snake_case, the source or serialized spelling is CamelCase, so
/// the match ignores case and underscores both. `None` for anything
/// outside the scriptable universe (`Other(3)`, vendor variants).
pub(crate) fn canonical_pad_variant<'a>(variant: &str, known: &'a [&'a str]) -> Option<&'a str> {
    let squeeze = |s: &str| -> String {
        s.bytes()
            .filter(|b| *b != b'_')
            .map(|b| b.to_ascii_lowercase() as char)
            .collect()
    };
    let squeezed = squeeze(variant);
    known.iter().copied().find(|name| squeeze(name) == squeezed)
}
