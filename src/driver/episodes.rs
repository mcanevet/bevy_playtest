//! Explorer v2 episode driver: runs live exploration, and when it stalls
//! replays an under-explored archived place's action sequence in a fresh
//! App before continuing exploration live from there.
//!
//! Episode design:
//!
//! - Episode 0 is live: a fresh App is built by `build()`, the explorer
//!   records the place archive and findings normally.
//! - When live exploration observes no new archived place for
//!   [`super::run::STALL_WINDOW_FRAMES`] driver frames and the archive
//!   has an under-explored place (an archived place no action was ever
//!   emitted from), the live episode ends and the frontier entry with
//!   the shortest action sequence (ties: fewest visits, then lowest
//!   place key) is replayed in a fresh App.
//! - The replay episode pushes the concrete archived actions through the
//!   normal `ActionQueue` as it drains, without drawing from the choice
//!   stream. Each settled frame is reduced with the same
//!   [`crate::input::archive::compute_place_key`] recipe used for
//!   recording; the place matches once the target key holds for
//!   [`super::run::MATCH_SETTLE_FRAMES`] consecutive idle frames.
//! - If the prefix finishes and the target does not match within
//!   [`super::run::MATCH_TIMEOUT_FRAMES`] frames, the entry is marked
//!   abandoned (never retried) and the next frontier entry is tried; if
//!   none remain, a fresh live episode resumes.
//! - On a match, oracle reporting resumes, the detector, scheduler and
//!   learned sets are reset fresh, and normal exploration continues from
//!   that place under the remaining shared frame budget.
//!
//! Frames are global across episodes: each episode's `RunState.frame`
//! starts at the global frame it resumes on (`frame_base`), the action
//! queue's frame clock is seeded to the same base, and findings carry
//! those global frames so the merged report's frame numbering stays
//! monotonic and unique across episodes. Findings from the replay prefix
//! are suppressed (oracles stand down and panic/log capture is muted
//! until the place matches).

use bevy_app::App;

use super::run::{run_scenario_inner, EpisodeConfig, EpisodePhase, EpisodeSignal};
use crate::input::action::Action;
use crate::input::archive::{Archive, PlaceKey};
use crate::scenario::{Scenario, ScenarioError};
use crate::state::{PlaytestReport, Violations};

/// Run a scenario with explorer-v2 place archive replay. `build` must
/// construct a fresh, reconstruction-safe App on every call (the same
/// contract as [`crate::replay::run_scenario_verified`]).
pub fn run_scenario_with_archive(
    build: impl Fn() -> App,
    scenario: &Scenario,
) -> Result<PlaytestReport, ScenarioError> {
    crate::scenario::validate_scenario(scenario)?;
    let tps = scenario.tps as u64;
    let total_frames = (scenario.duration_s * tps as f32).ceil() as u64;
    let mut archive: Option<Archive> = Some(Archive::default());

    let mut base = 0u64;
    let mut merged_violations = Violations::default();
    let mut action_log = Vec::new();
    let mut input_trace = Vec::new();
    let mut choices = Vec::new();
    let mut input_count = 0u64;
    let mut worst_frame_ms = 0f64;
    let mut last_report: Option<PlaytestReport> = None;
    let mut pending_replay: Option<(PlaceKey, Vec<Action>)> = None;

    while base < total_frames {
        let current_target = pending_replay.as_ref().map(|(target, _)| *target);
        let phase = match pending_replay.take() {
            Some((target, actions)) => EpisodePhase::Replay { target, actions },
            None => EpisodePhase::Live {
                trigger_stall: true,
            },
        };
        let mut app = build();
        let config = EpisodeConfig {
            frame_base: base,
            end_frame: total_frames,
            phase,
        };
        let (mut report, signal) = run_scenario_inner(&mut app, scenario, config, &mut archive)?;
        let advanced = report.frame_count.saturating_sub(base);
        merged_violations.merge(&mut Violations {
            entries: report
                .violations
                .drain(..)
                .map(|v| ((v.rule.name().to_string(), v.target.clone()), v))
                .collect(),
        });
        action_log.append(&mut report.action_log);
        input_trace.append(&mut report.input_trace);
        choices.append(&mut report.choices);
        input_count += report.metrics.input_count;
        worst_frame_ms = worst_frame_ms.max(report.metrics.worst_frame_ms);
        let crash = report.metrics.crash_detected;
        last_report = Some(report);
        base += advanced;

        if crash {
            break;
        }
        match signal {
            EpisodeSignal::Completed => {
                if advanced == 0 {
                    break;
                }
            }
            EpisodeSignal::Stalled => {
                pending_replay = archive.as_ref().and_then(Archive::next_frontier);
                if pending_replay.is_none() {
                    break;
                }
            }
            EpisodeSignal::ReplayAbandoned => {
                if let (Some(target), Some(archive)) = (current_target, archive.as_mut()) {
                    archive.mark_replay_abandoned(target);
                }
                if advanced == 0 {
                    break;
                }
                pending_replay = archive.as_ref().and_then(Archive::next_frontier);
                // No frontier left: `None` means the next iteration runs
                // a fresh live episode.
            }
        }
    }

    let mut final_report = last_report.ok_or_else(|| {
        ScenarioError::Rejected("run_scenario_with_archive: zero frame budget".to_string())
    })?;
    final_report.violations = merged_violations.snapshot();
    final_report.action_log = action_log;
    final_report.input_trace = input_trace;
    final_report.choices = choices;
    final_report.metrics.input_count = input_count;
    final_report.metrics.worst_frame_ms = worst_frame_ms;
    final_report.frame_count = base;
    if final_report.tps > 0 {
        final_report.simulated_duration_s = base as f64 / final_report.tps as f64;
    }
    final_report.metrics.frame_count = base;
    final_report.archive = archive.as_ref().map(Archive::summary);
    Ok(final_report)
}
