use super::chaos_mouse::{CursorInputResource, MouseHoldState};
use super::run::RunState;
use super::{RunViolations, ScenarioResource};
use crate::input::writers::*;
#[cfg(test)]
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_math::Vec2;

/// Scripted mouse motion (`mouse_motion`): frame-indexed logical-px
/// deltas, applied for `repeat_frames` frames starting at `frame`.
/// Orthogonal to the bot type like `mouse_clicks`, and to clicks in
/// the same scenario (clicks apply first within a frame — system
/// order in the Update tuple; a same-frame click then moves FROM the
/// click's position, the sequence a real user produces).
///
/// Semantics vs the first appearance: a motion script applies its
/// first delta from the cursor's CURRENT position — the window-space
/// origin (0, 0) when the cursor was previously unset (e.g. a
/// motion-only scenario). Unlike a scripted click (a teleport-in
/// carrying no motion), the delta IS the input here, so the raw
/// `MouseMotion` is delivered on EVERY frame of the window, including
/// the first, and the wrapped `CursorMoved` carries the full delta
/// from the starting position. This mirrors real winit, whose
/// device-event `MouseMotion` is unconditional. Consequence for probe
/// design: probes carry no clicks, so a balanced +d/−d oscillation
/// starts at the origin and returns there — net displacement zero.
/// Overlapping windows are legal: each window containing the current
/// frame applies its delta in entry order, emitting one
/// `MouseMotion` and `CursorMoved` pair per entry — real winit
/// batches multiple device deltas per frame the same way.
///
/// Timing nuance vs real winit: the bot writes `MouseMotion` during
/// `Update`, and `accumulate_mouse_motion_system` (engine or
/// fallback) drains it in `PreUpdate`, so a game reading
/// `AccumulatedMouseMotion` sees a bot delta one frame LATER than
/// under real winit (whose device events arrive before the frame's
/// `PreUpdate`). Probe and control share the timing, so the
/// differential is unaffected.
pub(super) fn scripted_motion_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut cursor: ResMut<CursorInputResource>,
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut writers: BotMouseWriters,
) {
    let window = primary_window.single().ok();
    // Passive defense-in-depth: validation (hoisted in the scenario
    // loader) already rejects any scripted motion declared alongside
    // "passive", so this loop is empty here. Guard anyway: the
    // promise is "emit no inputs", and a future validation gap must
    // not turn into a silent input leak. (Nothing held can leak
    // either: with no scripted entry ever applied, no hold started.)
    // Fleets carry no singular bot (v1 rule 7: bots entries are
    // keyboard-only) — nothing for this system to do.
    let Some(single_bot) = scenario.0.bot.as_ref() else {
        return;
    };
    if single_bot.passive {
        return;
    }
    for motion in &single_bot.mouse_motion {
        // Window [frame, frame + repeat_frames): strict bounds so a
        // zero-repeat entry (rejected by validation, but defensive)
        // applies nothing. Saturating add: frame windows are
        // author-controlled u64s and validation only rejects entries
        // starting at/past the run end, not huge spans.
        if state.frame < motion.frame
            || state.frame >= motion.frame.saturating_add(motion.repeat_frames)
        {
            continue;
        }
        // Raw form only reaches the driver: steering forms were
        // compiled to raw deltas at load (run_scenario) before this
        // system ever saw the resource; a residual steering entry
        // would be a compile-pipeline bug, so fail loud rather than
        // write a wrong stream.
        let (Some(dx), Some(dy)) = (motion.dx, motion.dy) else {
            if motion.turn_to.is_some() || motion.aim_at_point.is_some() {
                panic!(
                    "scripted_motion_system: uncompiled steering \
                     entry at frame {} — compile_into_deltas was \
                     skipped (pipeline bug)",
                    motion.frame
                );
            }
            continue;
        };
        let delta = Vec2::new(dx, dy);
        // Park-at-origin on first application (see system docs).
        let last_pos = cursor.position().unwrap_or(Vec2::ZERO);
        let pos = last_pos + delta;
        cursor.set(pos);
        writers.cursor_moved(window, pos, Some(last_pos));
        state.metrics.input_count += 1;
    }
}

/// Scripted scroll wheel (`mouse_scrolls`): frame-indexed
/// `(dx, dy)` deltas in `MouseScrollUnit` units, delivered through
/// BOTH message forms (see `BotMouseWriters::scroll`). Orthogonal
/// to the bot type and to clicks/motion in the same scenario.
///
/// Scroll moves no cursor and holds nothing, so — unlike clicks —
/// there is no per-frame state machine: one authored entry is one
/// emission on its exact frame. Multiple entries may share a frame
/// (real winit can batch multiple wheel notches into one frame the
/// same way); each writes its own message pair in author order.
///
/// Timing nuance shared with motion: the bot writes `MouseWheel`
/// during `Update`, and `accumulate_mouse_scroll_system` (engine or
/// fallback) drains it in `PreUpdate`, so a game reading
/// `AccumulatedMouseScroll` sees a bot delta one frame LATER than
/// under real winit. Probe and control share the timing, so the
/// differential is unaffected.
pub(super) fn scripted_scroll_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut cursor: ResMut<CursorInputResource>,
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut writers: BotMouseWriters,
) {
    let window = primary_window.single().ok();
    // Fleets carry no singular bot (v1 rule 7: bots entries are
    // keyboard-only, mouse inputs rejected) — nothing for this
    // system to do.
    let Some(single_bot) = scenario.0.bot.as_ref() else {
        return;
    };
    // Passive defense-in-depth: validation (hoisted in the scenario
    // loader) already rejects any scripted scroll declared alongside
    // "passive". Guard anyway: the promise is "emit no inputs", and a
    // future validation gap must not turn into a silent input leak.
    if single_bot.passive {
        return;
    }
    for scroll in &single_bot.mouse_scrolls {
        if scroll.frame != state.frame {
            continue;
        }
        // Validation rejects unknown units; a residual one here would
        // be a loader bug — fail loud rather than silently guess lines.
        let Some(unit) = crate::scenario::scroll_unit_from_authored(&scroll.unit) else {
            panic!(
                "scripted_scroll_system: unknown unit '{}' at frame {} — \
                 validation was skipped (pipeline bug)",
                scroll.unit, scroll.frame
            );
        };
        // Optional cursor position: teleport before the wheel, so a
        // picking-driven scroll consumer sees the pointer over the
        // target (the action-language Scroll moves then wheels).
        if let (Some(x), Some(y)) = (scroll.x, scroll.y) {
            let pos = Vec2::new(x, y);
            let last_pos = cursor.position();
            cursor.set(pos);
            writers.cursor_moved(window, pos, last_pos);
        }
        writers.scroll(window, unit, scroll.dx, scroll.dy);
        state.metrics.input_count += 1;
    }
}

/// Scripted gamepad (`gamepad_connects` + `gamepad_buttons` +
/// `gamepad_axes`): frame-indexed backend-role emulation, exactly
/// as keys/clicks/scrolls are scripted. The bot PLAYS the backend:
/// a `gamepad_connects` entry spawns the pad entity and writes the
/// engine `GamepadConnectionEvent` (what bevy_gilrs does in a live
/// run — the entity is spawned by the backend and the connection
/// event carries it); button/axis entries write raw
/// backend-parity events against the FIRST declared pad.
///
/// Frame discipline (validated at load, documented in the schema):
/// the bot writes during `Update`, the engine's
/// `gamepad_connection_system` inserts `Name`+`Gamepad` in
/// `PreUpdate` of frame connect+1, and `gamepad_event_processing_
/// system` (ordered `.after` it) folds button/axis events — so input
/// frames must be STRICTLY AFTER the connect frame; an input at
/// connect+1 is safe (the pad exists by that frame's PreUpdate).
/// Holds mirror `mouse_clicks`/`key_presses`: a press writes the
/// raw value at `frame`, the release at `frame + hold_frames` —
/// the digital state PERSISTS between the two (ButtonInput
/// semantics on the Gamepad component; no per-frame repeats),
/// unlike a real backend's ButtonRepeated stream, which games
/// cannot observe anyway (repeat frames carry no transition).
/// Multiple entries may share a frame; each writes its own event
/// in author order.
#[derive(Resource, Default)]
pub(super) struct GamepadHoldState {
    /// Pending scripted button holds: (button, release_frame), one
    /// entry per outstanding press; every press gets its matching
    /// release event. Overlapping holds on the same button are
    /// legal (a second press writes 1.0 again — a no-op analog
    /// write — and the two releases both write 0.0; the engine's
    /// digital state idempotence absorbs it, same as gilrs
    /// delivering overlapping press/release pairs).
    pending: Vec<(bevy_input::gamepad::GamepadButton, u64)>,
    /// The pad entity driven by button/axis entries (first
    /// declared connect). Spawned in `run_scenario`'s
    /// driver-loop-prologue seam below so connection events stay
    /// frame-authored; `None` until the connect frame fires.
    driven_pad: Option<bevy_ecs::entity::Entity>,
}

pub(super) fn scripted_gamepad_system(
    mut commands: Commands,
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut holds: ResMut<GamepadHoldState>,
    mut writers: BotGamepadWriters,
) {
    // Fleets carry no singular bot (v1 rule 7: bots entries are
    // keyboard-only, gamepad inputs rejected) — nothing for this
    // system to do.
    let Some(single_bot) = scenario.0.bot.as_ref() else {
        return;
    };
    // Passive defense-in-depth: validation (hoisted in the scenario
    // loader) already rejects any scripted gamepad list declared
    // alongside "passive". Guard anyway: the promise is "emit no
    // inputs", and a future validation gap must not turn into a
    // silent input leak — including release tails.
    if single_bot.passive {
        return;
    }
    // Release scripted holds whose duration expired: one raw 0.0
    // write per entry, at its exact release frame.
    let mut i = 0;
    while i < holds.pending.len() {
        let (button, release_at) = holds.pending[i];
        if state.frame >= release_at {
            if let Some(pad) = holds.driven_pad {
                writers.button_event(pad, button, 0.0);
                state.metrics.input_count += 1;
            }
            holds.pending.remove(i);
        } else {
            i += 1;
        }
    }
    for connect in &single_bot.gamepad_connects {
        if connect.frame != state.frame {
            continue;
        }
        // Backend role, gilrs parity: the backend spawns the entity
        // and the connection event carries it. The engine's
        // `gamepad_connection_system` consumes the event in the NEXT
        // frame's PreUpdate and inserts Name + Gamepad (Gamepad's
        // `require` pulls in GamepadSettings).
        let entity = commands.spawn_empty().id();
        if holds.driven_pad.is_none() {
            holds.driven_pad = Some(entity);
        }
        let name = connect
            .name
            .clone()
            .unwrap_or_else(crate::scenario::default_pad_name);
        let ev = bevy_input::gamepad::GamepadConnectionEvent::new(
            entity,
            bevy_input::gamepad::GamepadConnection::Connected {
                name,
                vendor_id: connect.vendor_id,
                product_id: connect.product_id,
            },
        );
        // The connection rides BOTH the dedicated channel (what the
        // engine's connection system consumes) and the umbrella raw
        // channel (what a GamepadEvent reader would see in a gilrs
        // run — `From` conversion, gilrs parity).
        writers.raw.write(ev.clone().into());
        writers.connection.write(ev);
        state.metrics.input_count += 1;
    }
    let Some(pad) = holds.driven_pad else {
        return;
    };
    for button in &single_bot.gamepad_buttons {
        if button.frame != state.frame {
            continue;
        }
        // Validation rejects unknown names; a residual one here
        // would be a loader bug — fail loud rather than silently
        // dropping the scripted press.
        let Some(btn) = gamepad_button_from_canonical(&button.button) else {
            panic!(
                "scripted_gamepad_system: unknown button '{}' at \
                 frame {} — validation was skipped (pipeline bug)",
                button.button, button.frame
            );
        };
        let hold_frames = button.hold_frames.max(1);
        writers.button_event(pad, btn, 1.0);
        state.metrics.input_count += 1;
        holds
            .pending
            .push((btn, button.frame.saturating_add(hold_frames)));
    }
    for axis in &single_bot.gamepad_axes {
        if axis.frame != state.frame {
            continue;
        }
        let Some(ax) = gamepad_axis_from_canonical(&axis.axis) else {
            panic!(
                "scripted_gamepad_system: unknown axis '{}' at \
                 frame {} — validation was skipped (pipeline bug)",
                axis.axis, axis.frame
            );
        };
        writers.axis_event(pad, ax, axis.value);
        state.metrics.input_count += 1;
    }
}

pub(super) fn scripted_mouse_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut hold_state: ResMut<MouseHoldState>,
    mut cursor: ResMut<CursorInputResource>,
    mut violations: ResMut<RunViolations>,
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut writers: BotMouseWriters,
) {
    let window = primary_window.single().ok();
    // Fleets carry no singular bot (v1 rule 7: bots entries are
    // keyboard-only) — nothing for this system to do.
    let Some(single_bot) = scenario.0.bot.as_ref() else {
        return;
    };
    // Passive defense-in-depth: validation (hoisted in the scenario
    // loader) already rejects any scripted click declared alongside
    // "passive", so no scripted hold was ever pressed and this
    // release loop finds nothing. Guard before both halves anyway:
    // the promise is "emit no inputs" — including Released tails —
    // and a future validation gap must not turn into a silent
    // input leak.
    if single_bot.passive {
        return;
    }
    // Release scripted holds whose duration expired. Only the last
    // outstanding hold on a button emits `Released`.
    let mut i = 0;
    while i < hold_state.scripted_pending.len() {
        let (button, release_at) = hold_state.scripted_pending[i];
        if state.frame >= release_at {
            if hold_state.release(button) {
                writers.click(window, button, ButtonState::Released);
            }
            hold_state.scripted_pending.remove(i);
        } else {
            i += 1;
        }
    }

    for click in &single_bot.mouse_clicks {
        if click.frame != state.frame {
            continue;
        }
        let Some(button) = mouse_button_from_canonical(&click.button) else {
            continue;
        };
        let hold_frames = click.hold_frames.max(1);
        // Cursor-teleport slice (B2, roundtable v0.25): a click with
        // NO authored position fires IN PLACE — a real OS click
        // without a preceding move produces no CursorMoved and no
        // MouseMotion, so neither is written here. Games that read
        // the cursor position still see the click land wherever the
        // cursor already is (parked at the first-appearance origin,
        // Vec2::ZERO, when nothing ever moved it).
        let last_pos = cursor.position();
        match (click.x, click.y) {
            (None, None) => {}
            // Legacy teleport form: jump the cursor first, disclosing
            // every synthesized frame delta (below) — the
            // compensating-motion hazard (motion-reader games
            // consuming the jump as a player drag) is loud, never
            // silent.
            (Some(x), Some(y)) => {
                let pos = Vec2::new(x, y);
                cursor.set(pos);
                // First appearance is a teleport, not a movement —
                // cursor_moved's `None` last_pos writes no raw
                // MouseMotion and a window CursorMoved whose delta
                // is None, exactly as a first real OS move does. A
                // POSITIONED first click therefore discloses
                // nothing (there is no delta to disclose); only
                // actual jumps synthesize motion.
                writers.cursor_moved(window, pos, last_pos);
                if let Some(last) = last_pos {
                    let delta = pos - last;
                    cursor_teleport_disclosure(&mut violations, state.frame, x, y, delta);
                }
            }
            // Mixed presence is rejected at load; unreachable here.
            (Some(_), None) | (None, Some(_)) => {}
        }
        writers.click(window, button, ButtonState::Pressed);
        state.metrics.input_count += 1;
        hold_state.press(button);
        hold_state
            .scripted_pending
            .push((button, state.frame + hold_frames));
    }
}

/// Disclose a cursor teleport: one informational `cursor_teleport`
/// finding per synthesized jump, so the report reader sees exactly
/// which clicks moved the cursor and by how much.
fn cursor_teleport_disclosure(
    violations: &mut ResMut<RunViolations>,
    frame: u64,
    x: f32,
    y: f32,
    delta: Vec2,
) {
    violations.0.report(
        crate::rules::Rule::CursorTeleport,
        "cursor",
        format!(
            "teleport to ({:.1},{:.1}) synthesized a ({:+.1},{:+.1}) \
             frame delta consumed by motion readers as a drag",
            x, y, delta.x, delta.y
        ),
        frame,
    );
}
/// Runtime backstop proof for the `passive` promise: the scenario
/// validator rejects any scripted input declared alongside
/// `"passive": true` (negative_validation.rs pins that), so these
/// scenarios never reach a real run — but the scripted systems run
/// against the RAW scenario resource, and the promise "a passive
/// bot emits NO inputs" must hold even if a future validation gap
/// lets one through. Each test drives the system directly with the
/// invalid-by-validation scenario and asserts total silence: no key
/// events, no cursor movement, no click presses, and — the subtle
/// half — no hold bookkeeping that a later frame could turn into a
/// `Released` tail.
#[cfg(test)]
mod passive_backstop_tests {
    use super::*;
    use crate::driver::scheduled::{synthetic_keyboard_bot_system, ScheduledHoldState};
    use crate::scenario::Scenario;
    use bevy_input::keyboard::KeyboardInput;

    /// The invalid-by-validation shape: `passive: true` WITH scripted
    /// inputs — the exact object the loader would reject. Building it
    /// by deserializing and then re-asserting the flag sidesteps the
    /// loader's gate, which is the point: the backstops must hold for
    /// ANY scenario value, not only validated ones.
    fn passive_with_scripted() -> Scenario {
        let mut s: Scenario = serde_json::from_str(
            r#"{"bot":{"type":"synthetic_keyboard","passive":true,
            "key_presses":[{"frame":0,"key":"KeyW"}],
            "mouse_clicks":[{"frame":0,"x":10.0,"y":10.0,"button":"Left"}],
            "mouse_motion":[{"frame":0,"dx":5.0,"dy":5.0}]}}"#,
        )
        .unwrap();
        s.bot.as_mut().unwrap().passive = true;
        s
    }

    fn app_with_bots() -> App {
        // Bare App (house pattern: no plugins — the systems under
        // test only need their resources, and every system param
        // resolves with an empty world plus the inserts below).
        let mut app = App::new();
        // Message flows the writer params declare (a bare App has
        // none): initialize them so the systems' params validate.
        app.add_message::<KeyboardInput>();
        app.add_message::<bevy_input::keyboard::KeyboardFocusLost>();
        app.add_message::<bevy_input::mouse::MouseButtonInput>();
        app.add_message::<bevy_input::mouse::MouseMotion>();
        app.add_message::<bevy_input::mouse::MouseWheel>();
        app.add_message::<bevy_window::WindowEvent>();
        app.init_resource::<KeyboardModifierState>();
        app.insert_resource(RunState::default());
        // Delivery ledger (B1 trace): the writer params require it
        // even on the passive path.
        app.insert_resource(InputDeliveryLedger::default());
        // RunViolations: pre-existing omission (the clicks backstop
        // panicked on the missing resource even before the delivery
        // trace) — seeded so the rig exercises the early-return path
        // rather than aborting the system.
        app.insert_resource(RunViolations::default());
        app.insert_resource(ScenarioResource(std::sync::Arc::new(
            passive_with_scripted(),
        )));
        app.init_resource::<ScheduledHoldState>();
        app.init_resource::<MouseHoldState>();
        app.init_resource::<CursorInputResource>();
        app
    }

    #[test]
    fn passive_backstop_blocks_synth_keys() {
        let mut app = app_with_bots();
        app.add_systems(Update, synthetic_keyboard_bot_system);
        app.update();
        // No hold bookkeeping: an unguarded frame-0 KeyW press would
        // land in `held` for its hold_frames duration. The state is a
        // per-bot fleet (outer = one slot per effective bot); BOTH
        // levels must be empty of holds.
        assert!(
            app.world()
                .resource::<ScheduledHoldState>()
                .held
                .iter()
                .all(|queue| queue.is_empty()),
            "passive backstop: no scheduled hold may linger"
        );
        // And no input was counted: the press arm increments
        // input_count, so zero means the loop never fired.
        assert_eq!(
            app.world().resource::<RunState>().metrics.input_count,
            0,
            "passive backstop: no scripted key may count as an input"
        );
    }

    #[test]
    fn passive_backstop_blocks_scripted_clicks() {
        let mut app = app_with_bots();
        app.add_systems(Update, scripted_mouse_system);
        app.update();
        // No cursor teleport: position stays None (parking never ran).
        assert!(
            app.world()
                .resource::<CursorInputResource>()
                .position()
                .is_none(),
            "passive backstop: cursor must stay parked (position None)"
        );
        // No hold bookkeeping: a pressed-but-never-released pair
        // would leak a Released tail on a later frame.
        assert!(
            app.world().resource::<MouseHoldState>().counts.is_empty(),
            "passive backstop: no scripted hold may start"
        );
        assert!(
            app.world()
                .resource::<MouseHoldState>()
                .scripted_pending
                .is_empty(),
            "passive backstop: no scripted release may be pending"
        );
    }

    #[test]
    fn passive_backstop_blocks_scripted_motion() {
        let mut app = app_with_bots();
        app.add_systems(Update, scripted_motion_system);
        app.update();
        assert!(
            app.world()
                .resource::<CursorInputResource>()
                .position()
                .is_none(),
            "passive backstop: no scripted motion may move the cursor"
        );
    }
}
