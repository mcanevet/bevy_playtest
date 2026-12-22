//! Delivery of [`Action`]s: one system plays the queued actions, one at
//! a time, through the faithful input writers.
//!
//! A bot pushes actions onto the [`ActionQueue`]; each frame the system
//! writes the ops of the running action's timeline that fall on that
//! frame, then starts the next action once the running one has used
//! its frames. Every action is logged with the frame it started on, so
//! the log is a replayable record of what the run did.
//!
//! The system runs only while an `ActionQueue` resource exists, and
//! while it does the queue owns the input devices: the driver keeps
//! the older bots off, so nothing else holds a key or button the
//! queue releases, moves the cursor, or connects a second pad.

use std::collections::VecDeque;

use bevy_ecs::prelude::*;
use bevy_input::mouse::MouseScrollUnit;
use bevy_input::ButtonState;
use bevy_window::PrimaryWindow;

use super::action::{compile, Action, Op, Timeline};
use super::adapter::{BotGamepadWriters, BotKeyboardWriters, BotMouseWriters};
use crate::driver::{CursorInputResource, RunState};

/// One action as delivered: the queue frame it started on, and why it
/// was skipped if it did not compile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActionRecord {
    pub(crate) frame: u64,
    pub(crate) action: Action,
    pub(crate) error: Option<String>,
}

struct Running {
    timeline: Timeline,
    started: u64,
    next_op: usize,
}

/// Actions waiting to be delivered, the one being delivered, and the
/// log of what was delivered. Frames count from the queue's first
/// delivery run.
///
/// Insert it before the run's first frame and never remove it: the
/// older bots stand down only while it exists, and their pending
/// releases (or the running action's) would be lost across a handover.
#[derive(Resource, Default)]
pub struct ActionQueue {
    pending: VecDeque<Action>,
    running: Option<Running>,
    frame: u64,
    /// The virtual gamepad, once connected.
    pad: Option<Entity>,
    pub(crate) log: Vec<ActionRecord>,
}

impl ActionQueue {
    pub fn push(&mut self, action: Action) {
        self.pending.push_back(action);
    }

    /// Start the queue's frame clock at `base`, so delivery log frames
    /// use the run's global frame numbering across episodes.
    pub fn set_frame_base(&mut self, base: u64) {
        self.frame = base;
    }

    /// Nothing running and nothing waiting.
    pub fn is_idle(&self) -> bool {
        self.running.is_none() && self.pending.is_empty()
    }
}

/// Plays the queued actions. See the module docs.
pub fn deliver_actions_system(
    mut queue: ResMut<ActionQueue>,
    // The cursor position every mouse writer shares: motion deltas
    // start from it, and readers of the cursor see the queue's moves.
    mut cursor: ResMut<CursorInputResource>,
    mut run: ResMut<RunState>,
    mut commands: Commands,
    windows: Query<Entity, With<PrimaryWindow>>,
    // Both write `WindowEvent` and the delivery ledger.
    mut writers: ParamSet<(BotKeyboardWriters, BotMouseWriters)>,
    mut pads: BotGamepadWriters,
) {
    let window = windows.iter().next();
    let queue = &mut *queue;
    let frame = queue.frame;
    queue.frame += 1;

    if queue.running.is_none() {
        // Start the next action that compiles; the ones that don't are
        // logged with the reason and skipped.
        while let Some(action) = queue.pending.pop_front() {
            let compiled = compile(&action);
            queue.log.push(ActionRecord {
                frame,
                action,
                error: compiled.as_ref().err().cloned(),
            });
            if let Ok(timeline) = compiled {
                queue.running = Some(Running {
                    timeline,
                    started: frame,
                    next_op: 0,
                });
                break;
            }
        }
    }
    let Some(running) = queue.running.as_mut() else {
        return;
    };

    let offset = (frame - running.started) as u32;
    while let Some((at, op)) = running.timeline.ops.get(running.next_op) {
        if *at != offset {
            break;
        }
        running.next_op += 1;
        run.count_input();
        match op {
            Op::Key(code, down) => writers.p0().key_event(*code, state(*down), window),
            Op::Button(button, down) => writers.p1().click(window, *button, state(*down)),
            // No `cursor_teleport` disclosure: like the explorer mixer,
            // the queue is a bot, and bots place the cursor directly.
            // The disclosure is for authored scripted positions.
            Op::Cursor(pos) => {
                writers.p1().cursor_moved(window, *pos, cursor.position());
                cursor.set(*pos);
            }
            Op::Wheel(dx, dy) => {
                writers.p1().scroll(window, MouseScrollUnit::Line, *dx, *dy);
            }
            Op::PadConnect => {
                connect_pad(&mut queue.pad, &mut commands, &mut pads);
            }
            Op::PadButton(button, value) => {
                let pad = connect_pad(&mut queue.pad, &mut commands, &mut pads);
                pads.button_event(pad, *button, *value);
            }
            Op::PadAxis(axis, value) => {
                let pad = connect_pad(&mut queue.pad, &mut commands, &mut pads);
                pads.axis_event(pad, *axis, *value);
            }
        }
    }
    if offset + 1 >= running.timeline.frames {
        queue.running = None;
    }
}

fn state(down: bool) -> ButtonState {
    if down {
        ButtonState::Pressed
    } else {
        ButtonState::Released
    }
}

/// The virtual gamepad, connecting it first if needed: a pad input
/// before any `pad_connect` plugs the pad in on the same frame, as a
/// player picking up a controller would. The engine processes the
/// connection before the input in `InputSystems`.
/// Marks the gamepad entity [`deliver_actions_system`] plugs in, so
/// the reaction detector can leave its spawn out of the game's.
#[derive(Component, Debug, Default, Clone, Copy)]
pub(crate) struct VirtualPad;

#[cfg(test)]
/// How many virtual pads `world` holds. Registration-safe: zero when
/// the marker was never registered.
pub(crate) fn virtual_pad_count(world: &World) -> usize {
    bevy_ecs::query::QueryState::<(), With<VirtualPad>>::try_new(world)
        .map(|mut state| state.iter(world).count())
        .unwrap_or(0)
}

fn connect_pad(
    pad: &mut Option<Entity>,
    commands: &mut Commands,
    writers: &mut BotGamepadWriters,
) -> Entity {
    if let Some(entity) = *pad {
        return entity;
    }
    // Marked so the reaction detector does not count the pad's spawn as
    // the game reacting. Not `HarnessInjected`: games insert their own
    // components on pads, and those are game state.
    let entity = commands.spawn(VirtualPad).id();
    let ev = bevy_input::gamepad::GamepadConnectionEvent::new(
        entity,
        bevy_input::gamepad::GamepadConnection::Connected {
            name: crate::scenario::default_pad_name(),
            vendor_id: None,
            product_id: None,
        },
    );
    writers.raw.write(ev.clone().into());
    writers.connection.write(ev);
    *pad = Some(entity);
    entity
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::adapter::{InputDeliveryLedger, KeyboardModifierState};
    use bevy_app::App;
    use bevy_input::gamepad::{Gamepad, GamepadButton};
    use bevy_input::keyboard::KeyCode;
    use bevy_input::mouse::MouseButton;
    use bevy_input::prelude::ButtonInput;

    fn app() -> App {
        let mut app = App::new();
        crate::input::prepare_channels(&mut app);
        app.init_resource::<KeyboardModifierState>();
        app.init_resource::<InputDeliveryLedger>();
        app.init_resource::<ActionQueue>();
        app.init_resource::<CursorInputResource>();
        app.init_resource::<RunState>();
        app.add_systems(
            bevy_app::prelude::PreUpdate,
            deliver_actions_system.before(bevy_input::InputSystems),
        );
        app
    }

    fn push(app: &mut App, action: Action) {
        app.world_mut().resource_mut::<ActionQueue>().push(action);
    }

    fn keys(app: &App) -> &ButtonInput<KeyCode> {
        app.world().resource::<ButtonInput<KeyCode>>()
    }

    // Delivery writes in PreUpdate before InputSystems translation, so a
    // write on frame N is visible to Update on frame N.

    #[test]
    fn a_chord_is_held_then_released() {
        let mut app = app();
        push(
            &mut app,
            Action::Keys {
                keys: vec!["ControlLeft".into(), "KeyS".into()],
                hold: 2,
            },
        );
        app.update(); // frame 0: press
        assert!(keys(&app).just_pressed(KeyCode::ControlLeft));
        assert!(keys(&app).just_pressed(KeyCode::KeyS));
        app.update(); // frame 1: still held
        assert!(keys(&app).pressed(KeyCode::KeyS));
        app.update(); // frame 2: release
        assert!(!keys(&app).pressed(KeyCode::KeyS));
        assert!(!keys(&app).pressed(KeyCode::ControlLeft));
        assert!(app.world().resource::<ActionQueue>().is_idle());
        // Two presses and two releases.
        assert_eq!(app.world().resource::<RunState>().input_count(), 4);
    }

    #[test]
    fn actions_run_back_to_back_and_are_logged() {
        let mut app = app();
        push(
            &mut app,
            Action::Click {
                button: "left".into(),
                at: [5.0, 5.0],
                count: 1,
                hold: 1,
            },
        );
        push(
            &mut app,
            Action::Keys {
                keys: vec!["NoSuchKey".into()],
                hold: 1,
            },
        );
        push(&mut app, Action::Wait { frames: 1 });
        // Click: hover frame 0, press 1, release 2, done after 3 frames.
        app.update();
        app.update();
        assert!(app
            .world()
            .resource::<ButtonInput<MouseButton>>()
            .just_pressed(MouseButton::Left));
        app.update();
        app.update();
        let log = &app.world().resource::<ActionQueue>().log;
        assert_eq!(log.len(), 3);
        assert_eq!(log[0].frame, 0);
        assert_eq!((log[1].frame, log[2].frame), (3, 3));
        assert!(log[1].error.as_deref().unwrap().contains("NoSuchKey"));
        assert!(log[2].error.is_none());
    }

    #[test]
    fn a_pad_button_connects_the_pad_first() {
        let mut app = app();
        push(
            &mut app,
            Action::PadButton {
                button: "south".into(),
                hold: 3,
            },
        );
        app.update(); // frame 0: connect + press
        app.update();
        let mut pads = app.world_mut().query::<&Gamepad>();
        let pad = pads.single(app.world()).expect("one pad connected");
        assert!(pad.pressed(GamepadButton::South));
        assert_eq!(
            virtual_pad_count(app.world()),
            1,
            "the virtual pad is marked"
        );
    }
}
