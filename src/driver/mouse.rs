use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Mouse input state (scripted + explorer)
// ---------------------------------------------------------------------------

/// Shared mouse hold state for scripted mouse clicks,
/// keyed by button with a hold count. Overlapping holds on the same
/// physical button must NOT emit `Released` while another holder is
/// active — `ButtonInput::pressed` would clear prematurely. The
/// `Released` message is emitted only when the LAST holder lets go.
#[derive(Resource, Default)]
pub(super) struct MouseHoldState {
    /// Outstanding holds per button. A button leaves this map when its
    /// count reaches 0.
    pub(super) counts: HashMap<bevy_input::mouse::MouseButton, u32>,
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

/// Enumerated UI click targets captured by the driver loop.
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
/// empty, which simply leaves the target list empty.
/// Harness bookkeeping is doubly invisible: the digest excludes
/// `bevy_playtest::`-prefixed resources, and insertion happens
/// after the capability-census and static-scan capture points.
#[derive(Resource, Default)]
pub(crate) struct UiClickTargets {
    /// Interactable centers in physical window pixels,
    /// deterministically ordered (entity index — `enumerate_ui`'s
    /// order).
    #[cfg_attr(not(feature = "takeover"), allow(dead_code))]
    pub(crate) centers: Vec<Vec2>,
}

/// The BEI-declared KEY surface (`input-readers`), captured post-
/// update by the driver loop from `discovery::bei::read_declared`
/// for the explorer's declared-surface seeding. Same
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
