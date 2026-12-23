use super::run::RunState;
use super::ScenarioResource;
use crate::input::adapter::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;

/// Scripted keyboard bot: replays scheduled key presses through the real
/// keyboard input chain. Presses are held for `hold_frames` frames before
/// release to avoid the same-frame press+release cancellation bug.
/// ONE bot's scheduled-keyboard hold queue. A bots fleet gets one
/// queue PER BOT (memo §3.2, D-1): each queue independently tracks
/// its own press/hold/release cycle, and the driver merges the
/// per-bot emissions onto the one game-visible `KeyboardInput`
/// stream (there is no cross-bot arbitration — two players can
/// hold the same key at once, and both holds produce their own
/// Pressed/Released pairs, exactly like two people sharing one
/// keyboard).
#[derive(Resource, Default)]
pub(super) struct ScheduledHoldState {
    /// Hold queues, one per effective bot, in `effective_bots()`
    /// order (entry index). Singleton scenarios use slot 0.
    pub(super) held: Vec<Vec<(bevy_input::keyboard::KeyCode, u64)>>,
}

pub(super) fn scripted_bot_system(
    mut state: ResMut<RunState>,
    scenario: Res<ScenarioResource>,
    mut hold_state: ResMut<ScheduledHoldState>,
    primary_window: Query<Entity, With<bevy_window::PrimaryWindow>>,
    mut keyboard: BotKeyboardWriters,
) {
    let effective_bots: Vec<&crate::scenario::BotConfig> = scenario.0.effective_bots().collect();
    // Defense-in-depth (per-bot, matching the hoisted lint): a
    // passive bot promised no inputs. Validation already rejected a
    // passive bot declaring scripted inputs, so the list below is
    // empty for passive bots — but a future validation gap must not
    // turn into a silent input leak.
    // Resize the per-bot queue fleet to match the effective set.
    // Extra slots only appear when the scenario was mutated mid-run
    // (not a supported operation); shrink likewise.
    if hold_state.held.len() != effective_bots.len() {
        hold_state.held.resize(effective_bots.len(), Vec::new());
    }
    // Release pass first (all bots), so press and release of the
    // same key in the same frame by different bots merge as
    // bot-0-release-then-bot-1-press on the stream (author order,
    // stable).
    for queue in hold_state.held.iter_mut() {
        queue.retain(|(code, release_at)| {
            if state.frame >= *release_at {
                keyboard.key_event_with_hold(
                    *code,
                    ButtonState::Released,
                    primary_window.single().ok(),
                    Some(*release_at),
                );
                false
            } else {
                true
            }
        });
    }
    // Press pass: iterate bots in AUTHOR order (the declared entry
    // order — stable, deterministic), firing each bot's frame-scheduled
    // presses. Same-key, same-frame presses from different bots are
    // both emitted (D-1: per-bot messages — a shared keyboard sees
    // both key-downs, exactly like two people).
    for (slot, bot) in effective_bots.iter().enumerate() {
        if bot.passive {
            continue;
        }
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
            // Per-press hold duration (default 1 frame after the press).
            let hold_frames = kp.hold_frames.max(1);
            let release_frame = state.frame + hold_frames;
            // Dual-form emission mirrors winit's pipeline: raw `KeyboardInput`
            // plus wrapped `WindowEvent::KeyboardInput`, with `logical_key`
            // derived for the key code and `text` set on printable presses.
            keyboard.key_event_with_hold(
                code,
                ButtonState::Pressed,
                primary_window.single().ok(),
                Some(release_frame),
            );
            state.metrics.input_count += 1;
            hold_state.held[slot].push((code, release_frame));
        }
    }
}
