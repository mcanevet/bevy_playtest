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
    /// Explore-mode drag in progress: the cursor moves from `from` to
    /// `to` while the chaos hold lasts, arriving on frame `end` (the
    /// release frame).
    chaos_drag: Option<ChaosDrag>,
}

#[derive(Clone, Copy)]
struct ChaosDrag {
    from: Vec2,
    to: Vec2,
    start: u64,
    end: u64,
}

/// Frames an explore-mode drag takes from press to release: one short
/// of two default ticks, so the release (a frame with no new press)
/// does not land on the mouse's next tick.
const DRAG_FRAMES: u64 = 11;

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
    /// Name and disabled flag of each center, same order (explorer).
    pub(crate) ids: Vec<(String, bool)>,
    /// Whether each center can be dragged, same order.
    pub(crate) draggable: Vec<bool>,
    /// Whether each center accepts drops, same order.
    pub(crate) drop_target: Vec<bool>,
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

/// The node a click on `hovered` should credit, if any. A game handling
/// clicks with one global observer recognizes its targets by one of its
/// own components (`TileCell`, `ButtonAction`), so the credit goes to
/// the hovered node or its nearest ancestor (up to three levels) that
/// carries a game-defined component: a cell's number label credits the
/// cell, and plain labels or layout containers are never learned. When
/// component names are unreadable (bevy `debug` off) the hovered node
/// itself is credited. A node covering half the window or more is
/// layout, never a target.
#[cfg(feature = "takeover")]
fn credited_node(world: &World, hovered: Entity, window_area: f32) -> Option<Entity> {
    let mut entity = hovered;
    for _ in 0..=3 {
        let computed = world.get::<bevy_ui::ComputedNode>(entity)?;
        let size = computed.size;
        if window_area > 0.0 && size.x * size.y >= 0.5 * window_area {
            return None;
        }
        match has_game_component(world, entity) {
            Some(true) => return Some(entity),
            None => return Some(hovered),
            Some(false) => {}
        }
        entity = world.get::<ChildOf>(entity)?.parent();
    }
    None
}

/// Whether `entity` carries a component defined outside the engine and
/// the standard library; None when component names are masked.
#[cfg(feature = "takeover")]
fn has_game_component(world: &World, entity: Entity) -> Option<bool> {
    let entity_ref = world.get_entity(entity).ok()?;
    let mut game = false;
    for &id in entity_ref.archetype().components() {
        let name = world.components().get_info(id)?.name().to_string();
        if name.starts_with('<') {
            return None;
        }
        if !crate::explorer::is_engine_type_path(&name) {
            game = true;
        }
    }
    Some(game)
}

/// Archetypes of the laid-out UI nodes the mouse pointer hovers.
#[cfg(feature = "takeover")]
pub(super) fn hovered_archetypes(world: &World) -> Vec<Vec<usize>> {
    let Some(hover) = world.get_resource::<bevy_picking::hover::HoverMap>() else {
        return Vec::new();
    };
    let Some(hits) = hover.get(&bevy_picking::pointer::PointerId::Mouse) else {
        return Vec::new();
    };
    let window_area = world
        .iter_entities()
        .find_map(|e| {
            e.get::<bevy_window::PrimaryWindow>()?;
            let w = e.get::<bevy_window::Window>()?;
            Some(w.physical_width() as f32 * w.physical_height() as f32)
        })
        .unwrap_or(0.0);
    let mut entities: Vec<Entity> = hits
        .keys()
        .filter_map(|&e| credited_node(world, e, window_area))
        .collect();
    entities.sort_unstable_by_key(|e| e.index());
    entities.dedup();
    let mut keys: Vec<Vec<usize>> = entities
        .into_iter()
        .filter_map(|e| crate::discovery::ui_surface::archetype_key(world, e))
        .collect();
    keys.sort();
    keys.dedup();
    keys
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
    mut explorer: ResMut<crate::explorer::Explorer>,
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

    // Drag in progress: one cursor step per frame (picking needs
    // motion WHILE pressed for DragStart/Drag), reaching `to` on the
    // release frame, before the release below.
    if let Some(drag) = hold_state.chaos_drag {
        if state.frame > drag.start {
            let t = ((state.frame - drag.start) as f32 / (drag.end - drag.start) as f32).min(1.0);
            let pos = drag.from.lerp(drag.to, t);
            let last_pos = cursor.position();
            cursor.set(pos);
            writers.cursor_moved(window.map(|(e, _, _)| e), pos, last_pos);
        }
        if state.frame >= drag.end {
            hold_state.chaos_drag = None;
        }
    }

    // Release held button if its hold duration expired. Only the last
    // outstanding hold on a button emits `Released` — a scripted click
    // holding the same button keeps it pressed.
    let mut released_now = false;
    if let Some((button, release_at)) = hold_state.chaos_pending {
        if state.frame >= release_at {
            if hold_state.release(button) {
                writers.click(window.map(|(e, _, _)| e), button, ButtonState::Released);
            }
            hold_state.chaos_pending = None;
            released_now = true;
            // Cursor stays where it was — hover state persists.
        }
    }
    // Explore mode: no new press on a release frame (a drop's reaction
    // would be credited to the new click).
    if explorer.enabled && released_now {
        return;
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
    // Explore mode: the mouse presses on its own tick, or takes the
    // keyboard's when the keyboard (which runs first) left it unused.
    let mut own_tick = true;
    if explorer.enabled {
        own_tick = crate::explorer::Explorer::mouse_turn(state.frame, interval);
        let spare = crate::explorer::Explorer::keyboard_turn(state.frame, interval)
            && !explorer.keyboard_acted(state.frame);
        if !own_tick && !spare {
            return;
        }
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
    // Explore mode: 3 of 4 clicks go to the least-tried ENABLED widget
    // on this screen (tie broken by the draw's upper bits), 1 of 4 keep
    // the random position so undeclared regions are still probed.
    // Explore mode: every few mouse actions is a drag (often when a
    // node on screen declares drag handling, rarely otherwise, see
    // `Explorer::drag_due`). A drag starts from a draggable node when
    // there is one, else picks its start like a click.
    let enabled: Vec<usize> = (0..ui_targets.centers.len())
        .filter(|&i| ui_targets.ids.get(i).is_some_and(|(_, disabled)| !disabled))
        .collect();
    let draggable: Vec<usize> = enabled
        .iter()
        .copied()
        .filter(|&i| ui_targets.draggable.get(i).copied().unwrap_or(false))
        .collect();
    let drop_targets: Vec<usize> = enabled
        .iter()
        .copied()
        .filter(|&i| ui_targets.drop_target.get(i).copied().unwrap_or(false))
        .collect();
    let is_drag =
        explorer.enabled && explorer.drag_due(!draggable.is_empty() || !drop_targets.is_empty());
    let action = if is_drag { "drag" } else { "click" };
    let starts = if is_drag && !draggable.is_empty() {
        &draggable
    } else {
        &enabled
    };
    let explore_target = if explorer.enabled && !pos_draw.is_multiple_of(4) {
        let names: Vec<&str> = starts
            .iter()
            .map(|&i| ui_targets.ids[i].0.as_str())
            .collect();
        if names.is_empty() {
            None
        } else {
            let tied = explorer.least_tried(action, &names);
            let pick = tied[((pos_draw >> 2) as usize) % tied.len()];
            explorer.record(action, names[pick]);
            // Index into `enabled`, so the drag destination can skip it.
            let start = enabled
                .iter()
                .position(|&i| i == starts[pick])
                .unwrap_or(pick);
            Some((start, ui_targets.centers[starts[pick]]))
        }
    } else {
        None
    };
    let start_widget = explore_target.map(|(pick, _)| pick);
    let pos = if let Some((_, center_physical)) = explore_target {
        let scale = window.map(|(_, _, scale)| scale).unwrap_or(1.0);
        center_physical / scale
    } else if !explorer.enabled && pos_draw % 2 == 1 && !ui_targets.centers.is_empty() {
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
    let mut release_at = state.frame + hold_frames;
    if explorer.enabled {
        explorer.note_mouse_action(is_drag);
    }
    if is_drag {
        // Destination: a second recorded position draw, same frame.
        // 3 of 4: a drop target other than the start when there is one,
        // else another enabled widget (so DragDrop can fire on it);
        // otherwise a random point, as for clicks.
        let to_draw = choices.0.below_kind(
            state.frame,
            1u64 << 32,
            crate::choice::ChoiceKind::MousePosition,
        );
        let scale = window.map(|(_, _, scale)| scale).unwrap_or(1.0);
        let drops: Vec<usize> = (0..enabled.len())
            .filter(|&i| Some(i) != start_widget && drop_targets.contains(&enabled[i]))
            .collect();
        let others: Vec<usize> = if drops.is_empty() {
            (0..enabled.len())
                .filter(|&i| Some(i) != start_widget)
                .collect()
        } else {
            drops
        };
        let to = if !to_draw.is_multiple_of(4) && !others.is_empty() {
            let other = others[((to_draw >> 2) as usize) % others.len()];
            ui_targets.centers[enabled[other]] / scale
        } else {
            Vec2::new(
                (to_draw >> 16) as f32 / 65536.0 * extent.x,
                (to_draw & 0xFFFF) as f32 / 65536.0 * extent.y,
            )
        };
        release_at = state.frame + DRAG_FRAMES;
        hold_state.chaos_drag = Some(ChaosDrag {
            from: pos,
            to,
            start: state.frame,
            end: release_at,
        });
    }
    hold_state.chaos_pending = Some((button, release_at));
    if explorer.enabled {
        // Only a click arms the learning probe: a drag sweeps the cursor
        // over other nodes, whose reactions are not the start node's.
        // Only a click on the mouse's own tick arms the learning probe:
        // a drag sweeps the cursor over other nodes, and a borrowed
        // keyboard tick has key releases landing right after it.
        explorer.note_press(
            state.frame,
            start_widget.is_none() && !is_drag && own_tick,
            release_at,
            is_drag,
        );
    }
}
