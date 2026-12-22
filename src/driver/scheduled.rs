use super::run::RunState;
use super::ScenarioResource;
use crate::input::adapter::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;

/// Scripted keyboard bot: replays scheduled key presses through the real
/// keyboard input chain. Presses are held for `hold_frames` frames before
/// release to avoid the same-frame press+release cancellation bug.
#[derive(Resource, Default)]
pub(super) struct ScheduledHoldState {
    /// Outstanding scripted key holds: `(key, release_frame)`.
    pub(super) held: Vec<(bevy_input::keyboard::KeyCode, u64)>,
}

pub(super) fn scripted_bot_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut hold_state: ResMut<ScheduledHoldState>,
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut keyboard: BotKeyboardWriters,
) {
    let Some(bot) = scenario.0.bot.as_ref() else {
        return;
    };
    // Defense-in-depth (matching the hoisted lint): a passive bot
    // promised no inputs. Validation already rejected a passive bot
    // declaring scripted inputs, so the loop below is empty — but a
    // future validation gap must not turn into a silent input leak.
    if bot.passive {
        return;
    }
    // Release pass first, so press and release of the same key in the
    // same frame merge as release-then-press.
    hold_state.held.retain(|(code, release_at)| {
        if state.frame >= *release_at {
            keyboard.key_event(*code, ButtonState::Released, primary_window.single().ok());
            false
        } else {
            true
        }
    });
    for kp in &bot.key_presses {
        if kp.frame != state.frame {
            continue;
        }
        let Some(canonical) = crate::scenario::normalize_key_name(&kp.key) else {
            continue;
        };
        let Some(code) = keycode_from_canonical(canonical) else {
            continue;
        };
        let hold_frames = kp.hold_frames.max(1);
        // Dual-form emission mirrors winit's pipeline: raw `KeyboardInput`
        // plus wrapped `WindowEvent::KeyboardInput`, with `logical_key`
        // derived for the key code and `text` set on printable presses.
        keyboard.key_event(code, ButtonState::Pressed, primary_window.single().ok());
        state.metrics.input_count += 1;
        hold_state.held.push((code, state.frame + hold_frames));
    }
}
