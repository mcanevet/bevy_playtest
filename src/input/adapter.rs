//! The port adapter: the ONE module that knows how Bevy 0.20.x wants
//! synthetic input injected and interaction surfaces declared. Every
//! Bevy-version-volatile assumption lives here so the move to 0.21 is
//! a rewrite of this file (plus what its inventory names), not a
//! hunt through the harness. Nothing outside this module names
//! `bevy_ui::Interaction` or writes a raw `bevy_window::WindowEvent`
//! (pinned by the `port_gate_confines_version_volatile_names` test
//! below over the crate's input/driver/discovery sources).
//!
//! # What this module owns on 0.20.x
//!
//! - The faithful input writers every bot delivers through: keyboard
//!   (raw and window-wrapped forms, tracked modifiers, derived
//!   `logical_key`/`text`), mouse (raw button, motion, wheel, the
//!   wrapped window forms bevy_picking reads, and the window cursor
//!   position `Interaction` reads) and gamepad (the backend role:
//!   connection and raw button/axis events), plus the
//!   canonical-name lookups and the delivery ledger they feed.
//! - The discovery-facing interaction probes (feature `takeover`):
//!   the deprecated `bevy_ui::Interaction` widget census
//!   ([`interaction_entities`]), the disabled-marker re-export
//!   ([`InteractionDisabled`]) and the `TabIndex`-means-focusable
//!   marker ([`tabindex_entities`]).
//!
//! # The 0.21 swap (bevy_dev_tools::synthetic_input)
//!
//! When the harness moves past 0.20, each item below is DELETED or
//! rewritten here; the callers (bots, delivery, surface, discovery)
//! keep their shapes and re-point at the new primitives:
//!
//! 1. **Dual-form injection → `WindowEvent` only.** The raw
//!    `KeyboardInput` / `MouseButtonInput` / `MouseMotion` /
//!    `MouseWheel` writers exist because 0.20's `InputPlugin`
//!    translation systems read the raw forms and bevy_picking reads
//!    the wrapped ones; 0.21's synthetic_input writes the wrapped
//!    `WindowEvent` forms and the engine derives the rest, so the
//!    `raw`/`motion`/`wheel` fields and their seeding in
//!    `input::prepare_channels` go (~180 loc here + ~60 loc there),
//!    keeping only the `window` arms of `key_event`, `click`,
//!    `cursor_moved`, `scroll`.
//! 2. **Writers → synthetic_input handle.** `BotKeyboardWriters`,
//!    `BotMouseWriters`, `BotGamepadWriters` and the cursor-position
//!    third form (`Window::set_cursor_position`, the
//!    `ui_focus_system`/`Interaction` channel) are replaced by the
//!    `bevy_dev_tools::synthetic_input` API; the gilrs-parity gamepad
//!    dual-channel block and `connect_pad`'s message plumbing are
//!    absorbed by it.
//! 3. **Virtual pointers.** `CursorInputResource`'s position bookkeeping
//!    (which callers combine with the deltas above) and the
//!    teleport-disclosure interactions around it stay, but their
//!    delivery becomes the tool's pointer API.
//! 4. **Widget events → real events.** 0.20's hover/press state is the
//!    deprecated `bevy_ui::Interaction` component fed by
//!    `ui_focus_system` + the window cursor position; 0.21's widgets
//!    observe real `Pointer*` events, so `interaction_entities` and
//!    the `With<bevy_ui::Interaction>` leg go, and discovery
//!    reclassifies around `Focusable` + widget components.
//! 5. **Focus discovery: `TabIndex` → `Focusable`.** 0.21 grows a
//!    `Focusable` marker via `#[require]` (bevy#25675), so
//!    `tabindex_entities` becomes a `Focusable` query and the
//!    "TabIndex means interactable" assumption dies with the marker.
//! 6. **`bevy_annotations` ranges.** Value-range evidence (slider/
//!    spin-button bounds) becomes readable from `bevy_annotations`;
//!    nothing here implements it yet — the inventory line reserves
//!    the swap site next to the widget-role probes.
//!
//! # Deletion inventory (evidence-backed, measured on the 0.20 tree)
//!
//! Per planned swap: the concrete files/functions that shrink, and
//! the approximate line counts (read off `wc -l` and the spans, not
//! guessed) for what will be deleted or rewritten ON TOP of this
//! module's own swap:
//!
//! - `src/input/adapter.rs` (this file, 599 loc baseline): the raw
//!   message fields and arms of all three writer bundles, the derived
//!   `logical_key`/`text` synthesis (`logical_key_for_code`, ~40 loc),
//!   the canonical-name→`KeyCode` tables consumed by raw injection
//!   (~90 loc), the window cursor-position arm of `cursor_moved`
//!   (~12 loc) and the gamepad dual-channel machinery (~65 loc) —
//!   roughly 350 of 599 loc deleted or replaced by thin synthetic_input
//!   delegation; the delivery ledger, the modifier state and the
//!   canonical-name PUBLIC surface (schema-facing lookups used by
//!   `action`/`surface`/drivers) survive as-is.
//! - `src/input/mod.rs::prepare_channels` (~127 loc file): the raw
//!   message registrations + `ButtonInput` seeding + the six
//!   translation systems behind the `!InputPlugin` guard (~70 loc)
//!   delete; wrapped `WindowEvent` registration and the gamepad raw
//!   channels stay until 0.21 proves the tool writes them.
//! - `src/discovery/ui_surface.rs` (1211 loc): the
//!   `With<bevy_ui::Interaction>` widget census leg (~10 loc incl.
//!   its comment) deletes outright; the `TabIndex` leg (~6 loc)
//!   rewrites to `Focusable`; the forward-hazard doc block about
//!   bevy#25675 (~6 loc) deletes. The rest of the file (geometry,
//!   observers, tracking) is version-stable.
//! - `src/input/surface.rs::ui_candidates` cluster (the declared-UI →
//!   candidate translation, ~490 loc across `ui_candidates`,
//!   `on_screen_candidates`, `OffUi`, `nearest_ancestor`,
//!   `renders_to_primary_window` and the helper predicates): the
//!   hit-test/geometry translation survives as calls into
//!   discovery, but the `Interaction`-era portions (disabled-marker
//!   special-casing tied to the deprecated widget state) rewrite to
//!   widget-event reality; net expected deletion ~100–150 loc.
//! - Test scaffolding that seeds the raw channels by hand
//!   (`src/driver/scripted.rs::tests::app_with_bots`'s message
//!   registrations, ~10 loc; `src/fuzz.rs`'s two writer-resource
//!   inserts) shrinks when the tool owns seeding.
//!
//! Ledger item of record: the 0.21 pre-port plan names synthetic_input,
//! Focusable-based discovery and `bevy_annotations` ranges; this
//! inventory is the file-level receipt for that plan.

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryState;
use bevy_ecs::system::SystemParam;
use bevy_input::keyboard::{KeyCode, KeyboardInput};
use bevy_input::ButtonState;
use bevy_math::Vec2;
use std::collections::HashSet;

/// Placeholder logical key for synthetic events (physical keycode drives
/// behavior; the game's input handling reads key_code/`text`).
pub(crate) const KEY_UNIDENTIFIED: bevy_input::keyboard::Key =
    bevy_input::keyboard::Key::Unidentified(bevy_input::keyboard::NativeKey::Unidentified);

/// Canonical key name -> KeyCode. Shared by the keyboard bot and the
/// raw keyboard fallback.
pub(crate) fn keycode_from_canonical(canonical: &str) -> Option<KeyCode> {
    Some(match canonical {
        "Space" => KeyCode::Space,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Tab" => KeyCode::Tab,
        "Backspace" => KeyCode::Backspace,
        "ArrowUp" => KeyCode::ArrowUp,
        "ArrowDown" => KeyCode::ArrowDown,
        "ArrowLeft" => KeyCode::ArrowLeft,
        "ArrowRight" => KeyCode::ArrowRight,
        "ShiftLeft" => KeyCode::ShiftLeft,
        "ControlLeft" => KeyCode::ControlLeft,
        "AltLeft" => KeyCode::AltLeft,
        // "KeyW" -> KeyCode::KeyW ... "Digit5" -> KeyCode::Digit5
        other => {
            const KEYS: [&str; 26] = [
                "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ",
                "KeyK", "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT",
                "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
            ];
            const DIGITS: [&str; 10] = [
                "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7",
                "Digit8", "Digit9",
            ];
            if let Some(i) = KEYS.iter().position(|k| *k == other) {
                return KEY_CODE_LETTERS.get(i).copied();
            }
            if let Some(i) = DIGITS.iter().position(|k| *k == other) {
                return KEY_CODE_DIGITS.get(i).copied();
            }
            return None;
        }
    })
}

pub(crate) const KEY_CODE_LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

pub(crate) const KEY_CODE_DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// Derives `logical_key` for a key code the way winit would on a US
/// QWERTY layout — the same assumption the `KeyCode` names themselves
/// make. Non-printable keys get their named `Key` variant. When
/// `shift_held` is true, letter keys map to their uppercase `Character`
/// variant, matching winit's modifier-aware logical key.
///
/// This matters for consumers like bevy_text's editable-text path,
/// which derives `TextEdit::Insert` from `KeyboardInput::logical_key`:
/// without a `Key::Character` logical key, text inputs are deaf to bot
/// typing even though `ButtonInput<KeyCode>` sees the press.
pub(crate) fn logical_key_for_code(code: KeyCode, shift_held: bool) -> bevy_input::keyboard::Key {
    use bevy_input::keyboard::{Key, KeyCode as KC};

    // Letter keys: case follows Shift (winit resolves the level before
    // reporting the logical key).
    if let Some(i) = KEY_CODE_LETTERS.iter().position(|&k| k == code) {
        let base = if shift_held {
            (b'a' + i as u8).to_ascii_uppercase()
        } else {
            b'a' + i as u8
        };
        return Key::Character((base as char).to_string().into());
    }

    match code {
        KC::Space => Key::Space,
        KC::Enter => Key::Enter,
        KC::Tab => Key::Tab,
        KC::Backspace => Key::Backspace,
        KC::ArrowUp => Key::ArrowUp,
        KC::ArrowDown => Key::ArrowDown,
        KC::ArrowLeft => Key::ArrowLeft,
        KC::ArrowRight => Key::ArrowRight,
        KC::Escape => Key::Escape,
        KC::ShiftLeft | KC::ShiftRight => Key::Shift,
        KC::ControlLeft | KC::ControlRight => Key::Control,
        KC::AltLeft | KC::AltRight => Key::Alt,
        KC::SuperLeft | KC::SuperRight => Key::Super,
        KC::Digit0 => Key::Character("0".into()),
        KC::Digit1 => Key::Character("1".into()),
        KC::Digit2 => Key::Character("2".into()),
        KC::Digit3 => Key::Character("3".into()),
        KC::Digit4 => Key::Character("4".into()),
        KC::Digit5 => Key::Character("5".into()),
        KC::Digit6 => Key::Character("6".into()),
        KC::Digit7 => Key::Character("7".into()),
        KC::Digit8 => Key::Character("8".into()),
        KC::Digit9 => Key::Character("9".into()),
        _ => KEY_UNIDENTIFIED.clone(),
    }
}

/// Canonical mouse-button name -> MouseButton. Mirrors the keyboard
/// name-normalization layer (lowercase shortcuts + canonical spellings).
pub(crate) fn mouse_button_from_canonical(
    canonical: &str,
) -> Option<bevy_input::mouse::MouseButton> {
    use bevy_input::mouse::MouseButton;
    Some(match canonical.to_ascii_lowercase().as_str() {
        "left" => MouseButton::Left,
        "right" => MouseButton::Right,
        "middle" => MouseButton::Middle,
        "back" => MouseButton::Back,
        "forward" => MouseButton::Forward,
        _ => return None,
    })
}

/// Authored gamepad-button name -> bevy's `GamepadButton`. Input is
/// the already-normalized canonical spelling (validation resolves
/// and rejects unknowns); the lowercase compare is defensive.
pub(crate) fn gamepad_button_from_canonical(
    canonical: &str,
) -> Option<bevy_input::gamepad::GamepadButton> {
    use bevy_input::gamepad::GamepadButton;
    Some(match canonical.to_ascii_lowercase().as_str() {
        "south" => GamepadButton::South,
        "east" => GamepadButton::East,
        "north" => GamepadButton::North,
        "west" => GamepadButton::West,
        "c" => GamepadButton::C,
        "z" => GamepadButton::Z,
        "left_trigger" => GamepadButton::LeftTrigger,
        "left_trigger2" => GamepadButton::LeftTrigger2,
        "right_trigger" => GamepadButton::RightTrigger,
        "right_trigger2" => GamepadButton::RightTrigger2,
        "select" => GamepadButton::Select,
        "start" => GamepadButton::Start,
        "mode" => GamepadButton::Mode,
        "left_thumb" => GamepadButton::LeftThumb,
        "right_thumb" => GamepadButton::RightThumb,
        "dpad_up" => GamepadButton::DPadUp,
        "dpad_down" => GamepadButton::DPadDown,
        "dpad_left" => GamepadButton::DPadLeft,
        "dpad_right" => GamepadButton::DPadRight,
        _ => return None,
    })
}

/// Authored gamepad-axis name -> bevy's `GamepadAxis` (canonical
/// input, defensive lowercase — see
/// [`gamepad_button_from_canonical`]).
pub(crate) fn gamepad_axis_from_canonical(
    canonical: &str,
) -> Option<bevy_input::gamepad::GamepadAxis> {
    use bevy_input::gamepad::GamepadAxis;
    Some(match canonical.to_ascii_lowercase().as_str() {
        "left_stick_x" => GamepadAxis::LeftStickX,
        "left_stick_y" => GamepadAxis::LeftStickY,
        "left_z" => GamepadAxis::LeftZ,
        "right_stick_x" => GamepadAxis::RightStickX,
        "right_stick_y" => GamepadAxis::RightStickY,
        "right_z" => GamepadAxis::RightZ,
        _ => return None,
    })
}

/// Per-injected-press pending ledger (B1 cheap tier): writers append
/// on every Pressed write; the driver loop drains it frame-after.
/// The entry's frame is stamped at DRAIN time (once per tick, before
/// resolve), so the writers never need `RunState` — systems holding
/// `ResMut<RunState>` (every bot) would conflict with a `Res`
/// in the writer param.
#[derive(Resource, Default)]
pub(crate) struct InputDeliveryLedger {
    pub(crate) pending: Vec<PendingDelivery>,
}

/// Bundled message writers for the keyboard bots: the raw
/// `KeyboardInput` form (feeds `ButtonInput<KeyCode>` / `ButtonInput<Key>`)
/// and the wrapped `bevy_window::WindowEvent` form. Mirrors the mouse-bot
/// dual-form pattern from #50 so consumers of either stream see bot keys.
#[derive(SystemParam)]
pub(crate) struct BotKeyboardWriters<'w> {
    pub(crate) raw: MessageWriter<'w, KeyboardInput>,
    pub(crate) window: MessageWriter<'w, bevy_window::WindowEvent>,
    pub(crate) modifiers: ResMut<'w, KeyboardModifierState>,
    /// Delivery ledger: every Pressed write registers a pending
    /// check (B1 cheap tier). Owned by the writers so every
    /// injection path — scheduled holds, scripted key
    /// presses, explorer escapes, combo modifiers — traces through
    /// ONE chokepoint. The frame is stamped at drain time (see
    /// [`InputDeliveryLedger`]).
    pub(crate) ledger: ResMut<'w, InputDeliveryLedger>,
}

/// Held-modifier tracking for the bot keyboard pipeline, mirroring the
/// OS-side state winit consults when resolving `logical_key`/`text`.
/// Tracked per physical Shift key so overlapping holds (ShiftLeft still
/// down when ShiftRight releases) don't clear the modifier early.
///
/// This state is owned by the harness rather than read from
/// `ButtonInput<KeyCode>` because the bot writes messages during
/// `Update`; the message→`ButtonInput` translation runs in the next
/// frame's `PreUpdate`, so the resource lags the bot by one frame.
#[derive(Resource, Default)]
pub(crate) struct KeyboardModifierState {
    pub(crate) shift_left_held: bool,
    pub(crate) shift_right_held: bool,
    /// Control, Alt and Super keys currently held (left and right
    /// tracked separately): while any is down, a press types no text.
    pub(crate) command_held: std::collections::BTreeSet<KeyCode>,
}

impl KeyboardModifierState {
    pub(crate) fn shift_held(&self) -> bool {
        self.shift_left_held || self.shift_right_held
    }
}

/// Control, Alt and Super: with one held, winit delivers no `text`.
pub(crate) fn is_command_modifier(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

impl BotKeyboardWriters<'_> {
    /// Writes a bot key event through BOTH message forms, mirroring
    /// winit's pipeline: the raw `KeyboardInput` (feeds
    /// `ButtonInput<KeyCode>` via `keyboard_input_system`) and the
    /// wrapped `bevy_window::WindowEvent::KeyboardInput` (what
    /// wrapped-stream consumers read). `logical_key` and `text` are
    /// derived via `logical_key_for_code` (US QWERTY assumption, same
    /// as the `KeyCode` names), with letter case following the tracked
    /// Shift state; text is set only for presses of printable keys
    /// (Character and Space — space is printable in winit's
    /// text-input pipeline), matching winit's shape.
    pub(crate) fn key_event(
        &mut self,
        key_code: KeyCode,
        btn_state: ButtonState,
        primary_window: Option<Entity>,
    ) {
        // Resolve the modifier state the OS would have had at this
        // event, then fold the event itself into the tracked state.
        let shift_held = self.modifiers.shift_held();
        let command_held = !self.modifiers.command_held.is_empty();
        match key_code {
            KeyCode::ShiftLeft => self.modifiers.shift_left_held = btn_state.is_pressed(),
            KeyCode::ShiftRight => self.modifiers.shift_right_held = btn_state.is_pressed(),
            code if is_command_modifier(code) => {
                if btn_state.is_pressed() {
                    self.modifiers.command_held.insert(code);
                } else {
                    self.modifiers.command_held.remove(&code);
                }
            }
            _ => {}
        }
        let logical_key = logical_key_for_code(key_code, shift_held);
        let raw = KeyboardInput {
            key_code,
            logical_key: logical_key.clone(),
            state: btn_state,
            // Ctrl+S is a shortcut, not typing: no text while a
            // Control/Alt/Super key is held (winit's behavior).
            text: match (&logical_key, btn_state) {
                _ if command_held => None,
                (bevy_input::keyboard::Key::Character(s), ButtonState::Pressed) => Some(s.clone()),
                (bevy_input::keyboard::Key::Space, ButtonState::Pressed) => Some(" ".into()),
                _ => None,
            },
            repeat: false,
            window: primary_window.unwrap_or(Entity::PLACEHOLDER),
        };
        self.raw.write(raw.clone());
        if primary_window.is_some() {
            self.window
                .write(bevy_window::WindowEvent::KeyboardInput(raw));
        }
        // Delivery trace (B1 cheap tier): presses register a pending
        // check against ButtonInput (`just_pressed` at the check
        // frame — the fresh-press signal; `pressed` alone survives a
        // mid-frame clear(), probed empirically), resolved by the
        // driver loop the frame after. Releases carry no state to
        // trace. The frame is stamped at drain time.
        if btn_state.is_pressed() {
            self.ledger.pending.push(PendingDelivery {
                frame: None,
                kind: "key",
                code: format!("{key_code:?}"),
                key: Some(key_code),
                button: None,
            });
        }
    }
}

/// Bundled message writers for the mouse bots: the raw
/// `MouseButtonInput` form (feeds `ButtonInput<MouseButton>`), the raw
/// `MouseMotion` form (feeds `AccumulatedMouseMotion`), and the wrapped
/// `bevy_window::WindowEvent` form (what bevy_picking reads).
#[derive(SystemParam)]
pub(crate) struct BotMouseWriters<'w, 's> {
    pub(crate) raw: MessageWriter<'w, bevy_input::mouse::MouseButtonInput>,
    pub(crate) motion: MessageWriter<'w, bevy_input::mouse::MouseMotion>,
    pub(crate) wheel: MessageWriter<'w, bevy_input::mouse::MouseWheel>,
    pub(crate) window: MessageWriter<'w, bevy_window::WindowEvent>,
    /// The primary window itself: its cursor position is what bevy_ui's
    /// `ui_focus_system` reads to compute `Interaction` (winit sets it
    /// in a real run; the takeover has no winit).
    pub(crate) primary:
        Query<'w, 's, &'static mut bevy_window::Window, With<bevy_window::PrimaryWindow>>,
    /// Delivery ledger (B1 cheap tier): see
    /// [`BotKeyboardWriters::ledger`].
    pub(crate) ledger: ResMut<'w, InputDeliveryLedger>,
}

impl BotMouseWriters<'_, '_> {
    /// Writes a bot click through BOTH message forms, mirroring
    /// winit's pipeline: the raw `MouseButtonInput` (feeds
    /// `ButtonInput<MouseButton>`) and the wrapped
    /// `bevy_window::WindowEvent` (what bevy_picking's mouse backend
    /// reads; without it, pointer-driven games never see the click).
    pub(crate) fn click(
        &mut self,
        primary_window: Option<Entity>,
        button: bevy_input::mouse::MouseButton,
        btn_state: ButtonState,
    ) {
        let raw = bevy_input::mouse::MouseButtonInput {
            button,
            state: btn_state,
            window: primary_window.unwrap_or(Entity::PLACEHOLDER),
        };
        self.raw.write(raw);
        if primary_window.is_some() {
            self.window
                .write(bevy_window::WindowEvent::MouseButtonInput(raw));
        }
        // Delivery trace (B1 cheap tier): see `BotKeyboardWriters`.
        // The frame is stamped at drain time.
        if btn_state.is_pressed() {
            self.ledger.pending.push(PendingDelivery {
                frame: None,
                kind: "mouse_button",
                code: format!("{button:?}").to_ascii_lowercase(),
                key: None,
                button: Some(button),
            });
        }
    }

    /// Writes the cursor move through BOTH message forms, mirroring
    /// winit's split: the raw `MouseMotion` (what
    /// `accumulate_mouse_motion_system` sums into
    /// `AccumulatedMouseMotion` — Bevy's canonical frame-delta motion
    /// API) and the wrapped `WindowEvent::CursorMoved` (the only form
    /// bevy_picking consumes). Without the raw form, motion-reader
    /// games (camera pan, look-based controls) see NOTHING from the
    /// bot: winit derives `MouseMotion` from device events, and a
    /// headless takeover has no device-event source.
    ///
    /// The raw form is written even WINDOWLESS: `MouseMotion` has no
    /// window field (it is a device event in real winit), so unlike
    /// the wrapped form it needs no primary window — a MinimalPlugins
    /// app still gets motion, matching the seeding block's rationale.
    ///
    /// Parity is approximate, not literal: real winit sources
    /// `MouseMotion` from unconditional device events and
    /// `CursorMoved.delta` from window events, so the two can
    /// disagree; the harness synthesizes both from one logical-px
    /// position stream, so `MouseMotion.delta` and
    /// `CursorMoved.delta` always match. Sound as a takeover model
    /// (same deltas a real OS-level mouse move would produce), but
    /// not what winit literally emits in multi-window or
    /// device-event-only setups.
    ///
    /// Like winit's `CursorMoved.delta`, the motion is `None` when no
    /// prior cursor position existed (first appearance is a
    /// teleport, not a movement).
    pub(crate) fn cursor_moved(
        &mut self,
        primary_window: Option<Entity>,
        pos: Vec2,
        last_pos: Option<Vec2>,
    ) {
        if let Some(delta) = last_pos.map(|last| pos - last) {
            self.motion.write(bevy_input::mouse::MouseMotion { delta });
        }
        if let Some(entity) = primary_window {
            self.window.write(bevy_window::WindowEvent::CursorMoved(
                bevy_window::CursorMoved {
                    window: entity,
                    position: pos,
                    delta: last_pos.map(|last| pos - last),
                },
            ));
        }
        // Third form: the window's own cursor position, which winit
        // updates on every move. bevy_ui's `ui_focus_system` reads ONLY
        // this (`Window::physical_cursor_position`) to compute
        // `Interaction`, so without it no `Interaction`-driven button
        // (bevy_ui `Button`, common despite the 0.20 deprecation) could
        // ever be hovered or pressed under the takeover. This marks the
        // Window `Changed` on every move, exactly as winit does (it sets
        // the position through `&mut Window` on each real cursor move).
        if let Ok(mut window) = self.primary.single_mut() {
            window.set_cursor_position(Some(pos));
        }
    }

    /// Writes a scroll-wheel event through BOTH message forms, mirroring
    /// winit's pipeline: the raw `bevy_input::mouse::MouseWheel` (what
    /// `accumulate_mouse_scroll_system` sums into `AccumulatedMouseScroll`
    /// — Bevy's canonical zoom-reader API) and the wrapped
    /// `bevy_window::WindowEvent::MouseWheel` (the only form
    /// bevy_picking's mouse backend reads; without it, scrollable-UI
    /// games never see the wheel). Scroll moves no cursor and holds no
    /// button — it is a pure per-frame message pair, so unlike clicks
    /// and motion there is no ledger entry (no `ButtonInput` channel
    /// underlies it) and no hold bookkeeping.
    ///
    /// The raw form is written even WINDOWLESS, mirroring `MouseMotion`:
    /// the raw message's window field carries a placeholder entity and
    /// only the wrapped form targets the primary window — a
    /// MinimalPlugins app still gets scroll.
    pub(crate) fn scroll(
        &mut self,
        primary_window: Option<Entity>,
        unit: bevy_input::mouse::MouseScrollUnit,
        dx: f32,
        dy: f32,
    ) {
        let raw = bevy_input::mouse::MouseWheel {
            unit,
            x: dx,
            y: dy,
            window: primary_window.unwrap_or(Entity::PLACEHOLDER),
            // Real mouse wheels always report TouchPhase::Moved (the
            // field exists for trackpad momentum carries).
            phase: bevy_input::touch::TouchPhase::Moved,
        };
        self.wheel.write(raw);
        if primary_window.is_some() {
            self.window.write(bevy_window::WindowEvent::MouseWheel(raw));
        }
    }
}

/// Scripted mouse clicks (`mouse_clicks`): frame-indexed position +
/// button + hold, through the same MouseButtonInput chain. Orthogonal
/// to the bot type — a scripted scenario may still script clicks.
/// Shares `MouseHoldState` so overlapping holds on
/// the same button refcount: `Released` is emitted only when the last
/// holder lets go.
///
/// Cursor-teleport slice (B2, roundtable v0.25): a click with NO
/// authored position fires in place (no cursor events, real-OS
/// parity); a click WITH position teleports as before but every
/// synthesized frame delta is disclosed as an informational
/// `cursor_teleport` finding.
/// Bundled message writers for the gamepad bot: the RAW backend
/// form (`RawGamepadEvent` — the channel bevy's own tests inject
/// through and the one `gamepad_event_processing_system` consumes)
/// and the dedicated per-kind raw channels
/// (`RawGamepadButtonChangedEvent`/`RawGamepadAxisChangedEvent`),
/// mirroring exactly what bevy_gilrs writes for each device change
/// (gilrs_system.rs writes BOTH the umbrella and the per-kind
/// channel for every button/axis event). The engine derives the
/// processed streams (`Gamepad*ChangedEvent`, `GamepadEvent`) and
/// the `Gamepad` component state from these — the derived forms are
/// the game-facing half of the gamepad dual delivery, produced by
/// the engine rather than duplicated by the bot (documented in the
/// schema page: unlike keys/mouse there is no wrapped WindowEvent
/// form and no `ButtonInput` resource — digital state lives on the
/// `Gamepad` component, so the B1 input-trace ledger has NO
/// gamepad entry to resolve; delivery assurance rides the twin
/// tests instead).
#[derive(SystemParam)]
pub(crate) struct BotGamepadWriters<'w> {
    pub(crate) raw: MessageWriter<'w, bevy_input::gamepad::RawGamepadEvent>,
    pub(crate) button: MessageWriter<'w, bevy_input::gamepad::RawGamepadButtonChangedEvent>,
    pub(crate) axis: MessageWriter<'w, bevy_input::gamepad::RawGamepadAxisChangedEvent>,
    pub(crate) connection: MessageWriter<'w, bevy_input::gamepad::GamepadConnectionEvent>,
}

impl BotGamepadWriters<'_> {
    /// Writes one button change through both raw channels, gilrs
    /// parity. `value` is the raw analog level (1.0 press / 0.0
    /// release for a digital script; the engine's ButtonSettings
    /// thresholds turn it into digital state).
    pub(crate) fn button_event(
        &mut self,
        pad: bevy_ecs::entity::Entity,
        button: bevy_input::gamepad::GamepadButton,
        value: f32,
    ) {
        let ev = bevy_input::gamepad::RawGamepadButtonChangedEvent::new(pad, button, value);
        self.raw.write(ev.into());
        self.button.write(ev);
    }

    /// Writes one axis change through both raw channels, gilrs
    /// parity. `value` is the raw authored analog value; the engine
    /// clamps on READ (`Axis::get`, axis.rs:52-59; `set` stores
    /// verbatim, axis.rs:48-50) and applies the pad's AxisSettings filter.
    pub(crate) fn axis_event(
        &mut self,
        pad: bevy_ecs::entity::Entity,
        axis: bevy_input::gamepad::GamepadAxis,
        value: f32,
    ) {
        let ev = bevy_input::gamepad::RawGamepadAxisChangedEvent::new(pad, axis, value);
        self.raw.write(ev.into());
        self.axis.write(ev);
    }
}

/// Per-injected-press delivery ledger (B1, roundtable v0.25, cheap
/// tier). PRESS sites append a pending entry (frame, kind, code);
/// the driver loop resolves it the frame AFTER injection by reading
/// `ButtonInput` straight from the world — no schedule placement can
/// guarantee ordering vs game systems, and the checked quantity
/// (`just_pressed || pressed`) is stable across the whole post-update
/// window, so observing outside all schedules is exact. Double
/// registration or a foreign `clear()` would erase the state before
/// our check, which is precisely the anomaly class the trace exists
/// to surface.
pub(crate) struct PendingDelivery {
    /// Frame the press was injected on; `None` until the driver
    /// loop's drain stamps it (writers run inside systems that
    /// already hold `ResMut<RunState>` — the ledger cannot read
    /// the frame itself without a system-param conflict).
    pub(crate) frame: Option<u64>,
    /// `key` or `mouse_button`.
    pub(crate) kind: &'static str,
    /// Canonical code name as authored/bot-labeled.
    pub(crate) code: String,
    /// Resolved `KeyCode` / `MouseButton` for the channel check.
    pub(crate) key: Option<bevy_input::keyboard::KeyCode>,
    pub(crate) button: Option<bevy_input::mouse::MouseButton>,
}

/// Register the wrapped window-event channel the adapter's writers
/// deliver through: bevy_picking's mouse backend reads
/// `WindowEvent::CursorMoved`/`WindowEvent::MouseButtonInput` (what
/// winit writes). The mouse bots write these alongside the raw forms
/// so pointer-driven games (bevy_ui picking) see bot input. Owned by
/// the adapter so the raw-writer↔`WindowEvent` coupling is stated in
/// one place; on 0.21 the wrapped form IS the injection form.
///
/// Callers: `input::prepare_channels` (production) and the scripted
/// bot test rig (bare App has no plugins to do it).
pub(crate) fn add_window_event_channel(app: &mut bevy_app::App) {
    app.add_message::<bevy_window::WindowEvent>();
}

/// Tests that must resolve the adapter's param types on a bare App
/// call this instead of seeding the raw channels one by one: it is
/// the same registration set `prepare_channels` performs, without
/// the plugin-graph dependencies (a test App carries no plugins).
#[cfg(test)]
pub(crate) fn add_adapter_channels_for_test(app: &mut bevy_app::App) {
    use bevy_input::keyboard::{KeyboardFocusLost, KeyboardInput};
    use bevy_input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
    app.add_message::<KeyboardInput>();
    app.add_message::<KeyboardFocusLost>();
    app.add_message::<MouseButtonInput>();
    app.add_message::<MouseMotion>();
    app.add_message::<MouseWheel>();
    add_window_event_channel(app);
}

// ---------------------------------------------------------------------------
// Discovery-facing interaction probes (`takeover`): the OTHER
// version-volatile surface. These are the only places in the crate
// that name `bevy_ui::Interaction` or the disabled marker, and the
// only place that encodes "TabIndex means keyboard-focusable" — the
// assumptions the 0.21 swap reclassifies (see the module docs).
// ---------------------------------------------------------------------------

/// Deprecated 0.20 hover/press state of the legacy `Button` path,
/// re-exported so the adapter is the single naming site: consumers
/// (discovery test rigs) see the marker through this alias and the
/// 0.21 swap deletes it here and nowhere else.
///
/// [`interaction_entities`] explains why the census must still exist
/// on 0.20.
#[cfg(feature = "takeover")]
#[allow(unused_imports)]
pub(crate) use bevy_ui::InteractionDisabled;

/// Entities carrying the deprecated [`InteractionDisabled`] marker:
/// the adapter's single handle on "this widget claims to be off".
#[cfg(feature = "takeover")]
pub(crate) fn interaction_disabled_present(world: &World, entity: Entity) -> bool {
    #[allow(deprecated)]
    {
        world.get::<bevy_ui::InteractionDisabled>(entity).is_some()
    }
}

/// The entities carrying the deprecated 0.20 `bevy_ui::Interaction`
/// component (the hover/press state of the older `Button` path,
/// deprecated in 0.20 but common): a node carrying it reacts to
/// clicks, so it is a widget too. Without this, games built that way
/// (thetawave's menus) showed no clickable surface at all.
///
/// **0.21 swap:** deleted outright — 0.21's widgets react to real
/// `Pointer*` events, the component is gone, and discovery
/// reclassifies around widget components + `Focusable`. Empty set
/// when the component is not registered (never here after the swap).
#[cfg(feature = "takeover")]
#[allow(deprecated)]
pub(crate) fn interaction_entities(world: &World) -> HashSet<Entity> {
    QueryState::<Entity, With<bevy_ui::Interaction>>::try_new(world)
        .map(|mut state| state.iter(world).collect())
        .unwrap_or_default()
}

/// The `TabIndex`-carrying entities: on 0.20 this marker IS the
/// keyboard-focusable declaration (the tab/directional navigation
/// systems key off it), so "TabIndex means interactable" is a
/// version-shaped assumption, encoded here and nowhere else.
///
/// **0.21 swap:** the query rewrites to `Focusable` (`TabIndex` grows
/// a `Focusable` marker via `#[require]`, bevy#25675): worlds built
/// against 0.21 can hold focusable entities WITHOUT an explicit
/// `TabIndex`, which the `With<TabIndex>` query alone would
/// under-report.
#[cfg(feature = "takeover")]
pub(crate) fn tabindex_entities(world: &World) -> HashSet<Entity> {
    use bevy_input_focus::tab_navigation::TabIndex;
    QueryState::<Entity, With<TabIndex>>::try_new(world)
        .map(|mut state| state.iter(world).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod port_gate_tests {
    //! Port-readiness gate: pins the confinement contract that makes
    //! the 0.21 port mechanical — no file outside this module names
    //! `bevy_ui::Interaction`/`InteractionDisabled` or writes a raw
    //! `bevy_window::WindowEvent`. Textual by design: the volatile
    //! surface is the SPELLING, and a compile-time check cannot see
    //! a name that appears only in cfg'd-out code or docs.

    /// Files that must stay free of the version-volatile spellings.
    /// `src/input/adapter.rs` (this module) is the sanctioned site.
    const SCAN: &[&str] = &[
        "src/input/mod.rs",
        "src/input/action.rs",
        "src/input/deliver.rs",
        "src/input/scheduler.rs",
        "src/input/surface.rs",
        "src/input/reaction.rs",
        "src/input/archive.rs",
        "src/input/learned.rs",
        "src/driver/mod.rs",
        "src/driver/mouse.rs",
        "src/driver/scheduled.rs",
        "src/driver/scripted.rs",
        "src/driver/explorer.rs",
        "src/driver/run.rs",
        "src/discovery/ui_surface.rs",
        "src/discovery/mod.rs",
    ];

    const FORBIDDEN: &[&str] = &[
        "bevy_ui::Interaction",
        "InteractionDisabled",
        "bevy_window::WindowEvent",
    ];

    #[test]
    fn port_gate_confines_version_volatile_names() {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let mut violations = Vec::new();
        for file in SCAN {
            let path = std::path::Path::new(manifest).join(file);
            let Ok(source) = std::fs::read_to_string(&path) else {
                panic!("port gate: cannot read {}", path.display());
            };
            // Every volatile spelling is adapter-only, as written. The
            // qualified WindowEvent form is what raw injection names;
            // the probe fns are what discovery calls. `InteractionDisabled`
            // is matched except when written as the adapter's re-export
            // (`crate::input::adapter::InteractionDisabled`) — the one
            // spelling the gate is there to force.
            for needle in FORBIDDEN {
                let mut hits = 0;
                let mut rest = source.as_str();
                while let Some(idx) = rest.find(needle) {
                    let preceded_by_adapter = rest[..idx].ends_with("crate::input::adapter::");
                    if !preceded_by_adapter {
                        hits += 1;
                    }
                    rest = &rest[idx + needle.len()..];
                }
                if hits > 0 {
                    violations.push(format!("{file}: {needle} ({hits})"));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "version-volatile names leaked outside the adapter \
             (the 0.21 port must stay a one-module swap): {violations:#?}"
        );
    }

    /// The adapter itself still names every volatile surface: the gate
    /// must not pass because the names vanished from the whole crate
    /// (e.g. an accidental bulk edit), or the isolation stopped
    /// protecting anything.
    #[test]
    fn port_gate_has_teeth() {
        let adapter = include_str!("adapter.rs");
        for needle in FORBIDDEN {
            assert!(
                adapter.contains(needle),
                "adapter no longer contains '{needle}' — the gate is \
                 vacuous; either restore the sanctioned use site or fix \
                 the gate"
            );
        }
        // And the discovery-facing probes exist as the single call sites.
        assert!(adapter.contains("fn interaction_entities"));
        assert!(adapter.contains("fn tabindex_entities"));
    }
}
