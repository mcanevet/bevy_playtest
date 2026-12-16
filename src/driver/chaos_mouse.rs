use super::run::RunState;
use super::{RunChoices, ScenarioResource};
use crate::input::writers::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_math::Vec2;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Mouse bots (chaos + scripted)
// ---------------------------------------------------------------------------

/// Theoretical viewport size used for headless chaos cursor placement.
/// Windows don't exist under the takeover (winit is dropped); chaos
/// positions are normalized to [0,1]² and scaled into this box so clicks
/// land somewhere plausible inside a default-sized viewport.
const HEADLESS_CLICK_EXTENT: f32 = 1280.0;

/// Shared mouse hold state for BOTH the chaos and scripted mouse bots,
/// keyed by button with a hold count. Overlapping holds on the same
/// physical button (e.g. chaos pressing `Left` while a scripted click
/// still holds it) must NOT emit `Released` while another holder is
/// active — `ButtonInput::pressed` would clear prematurely. The
/// `Released` message is emitted only when the LAST holder lets go.
#[derive(Resource, Default)]
pub(super) struct MouseHoldState {
    /// Outstanding holds per button across all sources (chaos +
    /// scripted). A button leaves this map when its count reaches 0.
    pub(super) counts: HashMap<bevy_input::mouse::MouseButton, u32>,
    /// Pending chaos hold: one button at a time. `(button, release_frame)`.
    chaos_pending: Option<(bevy_input::mouse::MouseButton, u64)>,
    /// Pending scripted holds: one entry per outstanding scripted click
    /// `(button, release_frame)`. A Vec, not a single slot — the schema
    /// accepts multiple clicks per frame and clicks scheduled while a
    /// hold is active; every declared click gets a matching release.
    pub(super) scripted_pending: Vec<(bevy_input::mouse::MouseButton, u64)>,
}

impl MouseHoldState {
    /// Register a press from one source. Emits `true` when the
    /// 0 -> 1 transition happened (the caller writes the `Pressed`
    /// message — which it does unconditionally anyway).
    pub(super) fn press(&mut self, button: bevy_input::mouse::MouseButton) {
        *self.counts.entry(button).or_insert(0) += 1;
    }

    /// Register a release from one source. Returns `true` when the
    /// last holder let go — only then must the caller write the
    /// `Released` message (an early release would clear another
    /// source's hold on the same button).
    pub(super) fn release(&mut self, button: bevy_input::mouse::MouseButton) -> bool {
        match self.counts.get_mut(&button) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                self.counts.remove(&button);
                true
            }
            None => false, // unbalanced release; nothing to clear
        }
    }
}

/// Cursor position resource: the harness owns the cursor under the
/// takeover (winit, which normally writes it, is dropped). Headless by
/// construction — a plain f32 pair, never an OS event.
#[derive(Resource, Default)]
pub struct CursorInputResource {
    /// Window-space position in logical pixels. None until the first
    /// mouse bot event.
    position: Option<Vec2>,
}

impl CursorInputResource {
    pub(crate) fn set(&mut self, pos: Vec2) {
        self.position = Some(pos);
    }

    /// Current window-space cursor position, if the bot moved it.
    pub fn position(&self) -> Option<Vec2> {
        self.position
    }
}

/// Enumerated UI click targets for the chaos mouse bot
/// (`takeover` feature): window-space PHYSICAL-pixel centers of
/// declared interactables, captured after the first frame and
/// RE-MIRRORED on every periodic recapture by the driver loop
/// (never a scheduled system — same census / static-scan neutrality
/// doctrine as the lw capture; see `driver.rs`'s recorder
/// comments). Between recaptures (up to one interval, ~0.5s) the
/// centers lag the world: the bot can briefly aim at a moved or
/// despawned widget's old position and cannot yet aim at a newly
/// opened one. The resource itself is
/// unconditional so the bot's targeting math compiles identically
/// in every build; feature-off builds simply leave `centers`
/// empty, which keeps the legacy targeting path byte-for-byte.
/// Harness bookkeeping is doubly invisible: the digest excludes
/// `bevy_playtest::`-prefixed resources, and insertion happens
/// after the capability-census and static-scan capture points.
#[derive(Resource, Default)]
pub(crate) struct UiClickTargets {
    /// Interactable centers in physical window pixels,
    /// deterministically ordered (entity index — `enumerate_ui`'s
    /// order).
    pub(crate) centers: Vec<Vec2>,
}

/// The BEI-declared KEY surface (`input-readers`), captured post-
/// update by the driver loop from `discovery::bei::read_declared`
/// and consumed next tick by the chaos keyboard turn. Same
/// resource-bridge doctrine as [`UiClickTargets`]: the bot's
/// in-schedule code cannot reach driver-loop locals, and seeding
/// the explorer pool from the game's real intent surface (memo
/// §3.4) is exactly this kind of one-way, one-writer channel.
/// Holds KEY-ELIGIBLE canonical names only (bare Keyboard /
/// MouseButton with empty mod_keys — memo N4; motion/wheel/gamepad/
/// AnyKey/Custom/None never seed a key-press pool).
#[cfg(feature = "input-readers")]
#[derive(Resource, Default)]
pub(crate) struct BeiKeySurface {
    /// Canonical key names, deterministically ordered (reader row
    /// order — context entity, action entity, binding entity).
    pub(crate) keys: Vec<String>,
}

/// Chaos mouse bot: on input-rate ticks, picks a random surface button,
/// moves the cursor to a random position, presses, and releases after
/// the hold window — mirroring the chaos keyboard bot's scheduling so
/// `mode_parity` semantics stay aligned between modes.
///
/// Draw order per click event: position first (one draw), then button.
/// Position is quantized into a u32 (16 bits per axis) — identical
/// seeds replay identically with no float-formatting drift.
///
/// Delivery goes through BOTH message forms, mirroring winit's real
/// pipeline: the raw `MouseButtonInput` (feeds ButtonInput<MouseButton>)
/// and the wrapped `WindowEvent` (what bevy_picking's mouse backend
/// reads; without it, pointer-driven games never see the click). The
/// cursor move is likewise written as a wrapped `WindowEvent::CursorMoved`
/// targeted at the primary window entity — picking normalizes the
/// event's window against `PrimaryWindow` and silently drops
/// non-primary targets.
// Eight SystemParams: the standard bot state quintet (state,
// scenario, choices, hold, cursor) + the enumerated UI targets +
// window lookup + message writers. Grouping further would need a
// bespoke SystemParam bundle per system — not worth it for one
// system.
#[allow(clippy::too_many_arguments)]
pub(super) fn chaos_mouse_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut choices: ResMut<RunChoices>,
    mut hold_state: ResMut<MouseHoldState>,
    mut cursor: ResMut<CursorInputResource>,
    ui_targets: Res<UiClickTargets>,
    // Entity only: the Window itself is read through `writers.primary`
    // (a second `&Window` query would conflict with its `&mut Window`).
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut writers: BotMouseWriters,
) {
    let rate = scenario.single_bot().input_rate_hz.max(1);
    let interval = (state.tps / rate as u64).max(1);
    let hold_frames = 2u64;

    // One (window, size, scale) snapshot per frame; None = no window
    // (pure headless apps) — fall back to the theoretical extent and
    // skip the wrapped WindowEvent forms (nothing consumes them
    // without a window anyway).
    let window = primary_window
        .single()
        .ok()
        .zip(writers.primary.single().ok())
        .map(|(entity, w)| {
            (
                entity,
                // Logical extent: scale bot positions INTO the real window
                // so clicks land on-screen (picking ignores off-window hits).
                Vec2::new(w.width(), w.height()),
                // Physical→logical conversion for enumerated widget
                // centers (physical px, see ui_surface.rs).
                w.scale_factor(),
            )
        });

    // Release held button if its hold duration expired. Only the last
    // outstanding hold on a button emits `Released` — a scripted click
    // holding the same button keeps it pressed.
    if let Some((button, release_at)) = hold_state.chaos_pending {
        if state.frame >= release_at {
            if hold_state.release(button) {
                writers.click(window.map(|(e, _, _)| e), button, ButtonState::Released);
            }
            hold_state.chaos_pending = None;
            // Cursor stays where it was — hover state persists.
        }
    }

    if hold_state.chaos_pending.is_some() || !state.frame.is_multiple_of(interval) {
        return;
    }
    // Passive opt-in: the bot promised no inputs — emit none (the
    // empty-surface arm below covers declared-surface passivity;
    // this covers the default-surface case).
    if scenario.single_bot().passive {
        return;
    }
    // Surface: declared mouse_buttons. `Some(surface)` is authoritative:
    // an explicitly empty list opts OUT of chaos mouse (keyboard-only
    // chaos). Absent surface = default three buttons (default-on).
    let buttons: Vec<String> = match &scenario.single_bot().raw_surface {
        Some(surface) => surface.mouse_buttons.clone(),
        None => vec!["Left".into(), "Right".into(), "Middle".into()],
    };
    if buttons.is_empty() {
        return; // chaos mouse opted out
    }

    // Draw order: position first (single u32 draw), then button.
    let pos_draw = choices.0.below_kind(
        state.frame,
        1u64 << 32,
        crate::choice::ChoiceKind::MousePosition,
    );
    let button_idx = choices.0.below_kind(
        state.frame,
        buttons.len() as u64,
        crate::choice::ChoiceKind::MouseButton,
    ) as usize;
    // Divide by 65536, not 65535: the max quantized axis value is
    // 0xFFFF, and dividing by 65535 would yield exactly 1.0 — placing
    // the cursor AT the width/height edge, outside the viewport's
    // half-open bounds ([0, width) x [0, height)). Picking (and any
    // hit test) would drop those clicks even on a fullscreen target.
    let x_norm = (pos_draw >> 16) as f32 / 65536.0;
    let y_norm = (pos_draw & 0xFFFF) as f32 / 65536.0;

    let Some(button_name) = buttons.get(button_idx) else {
        return;
    };
    let Some(button) = mouse_button_from_canonical(button_name) else {
        return;
    };

    // Scale the normalized position into the target viewport: the real
    // window's logical size when it exists (so clicks land ON-SCREEN —
    // picking ignores off-window positions), else the theoretical
    // extent.
    //
    // UI-target interleave (`takeover`): the SAME single draw's
    // lowest bit routes — odd targets an enumerated widget center
    // (selected by the remaining 31 bits over the captured list),
    // even keeps the legacy quantized-random position. Deterministic
    // and replay-safe: `below_kind` stores the REDUCED draw, so the
    // routing bit is part of the recorded value and replays
    // identically. Empty target list (feature off, capture pending,
    // or no declared UI) degenerates to the even path everywhere.
    // ~50% of clicks still explore undeclared regions — counts are
    // annotations, never licenses to prune probe surfaces.
    let extent = window
        .map(|(_, size, _)| size)
        .unwrap_or(Vec2::splat(HEADLESS_CLICK_EXTENT));
    let pos = if pos_draw % 2 == 1 && !ui_targets.centers.is_empty() {
        // Select the widget by the remaining bits, deterministically:
        // the list is entity-index-ordered (see UiClickTargets).
        let index = ((pos_draw >> 1) as usize) % ui_targets.centers.len();
        let center_physical = ui_targets.centers[index];
        // Centers are physical window px; the cursor is logical px.
        // No window (headless fallback) means no scale factor: the
        // centers were captured against HEADLESS_CLICK_EXTENT-less
        // synthetic viewport geometry and need no conversion.
        let scale = window.map(|(_, _, scale)| scale).unwrap_or(1.0);
        center_physical / scale
    } else {
        Vec2::new(x_norm * extent.x, y_norm * extent.y)
    };
    let last_pos = cursor.position();
    cursor.set(pos);
    // Both forms: raw MouseMotion needs no window (device event in
    // real winit); the wrapped CursorMoved targets a window.
    writers.cursor_moved(window.map(|(e, _, _)| e), pos, last_pos);
    writers.click(window.map(|(e, _, _)| e), button, ButtonState::Pressed);
    state.metrics.input_count += 1;
    hold_state.press(button);
    let release_at = state.frame + hold_frames;
    hold_state.chaos_pending = Some((button, release_at));
}
