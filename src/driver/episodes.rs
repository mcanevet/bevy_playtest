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

use std::collections::BTreeMap;

use super::run::{
    finalize_merged_report, run_scenario_inner, EpisodeConfig, EpisodePhase, EpisodeSignal,
};
use crate::enums::BotType;
use crate::input::action::Action;
use crate::input::archive::{Archive, PlaceKey};
use crate::scenario::{Scenario, ScenarioError};
use crate::state::{PlaytestReport, Violations};

fn is_explorer_scenario(scenario: &Scenario) -> bool {
    scenario
        .bot
        .as_ref()
        .is_some_and(|b| b.bot_type == BotType::Explorer && !b.passive)
}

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
    let explorer = is_explorer_scenario(scenario);
    let mut archive: Option<Archive> = explorer.then(Archive::default);

    let mut base = 0u64;
    let mut merged_violations = Violations::default();
    let mut action_log = Vec::new();
    let mut input_trace = Vec::new();
    let mut choices = Vec::new();
    let mut input_count = 0u64;
    let mut worst_frame_ms = 0f64;
    let mut last_report: Option<PlaytestReport> = None;
    let mut pending_replay: Option<(PlaceKey, Vec<Action>)> = None;
    let mut merged_trace: Option<crate::discovery::state_trace::StateTrace> = None;
    let mut merged_digest = Vec::new();
    let mut merged_progress = Vec::new();
    let mut merged_captures = Vec::new();
    let mut merged_exploration: Option<crate::explorer::ExplorationSummary> = None;
    let mut merged_held: Vec<crate::held::HeldInvariant> = Vec::new();
    #[cfg(feature = "takeover")]
    let mut merged_ui_surface = None;
    #[cfg(feature = "takeover")]
    let mut merged_a11y_tree = None;
    #[cfg(feature = "takeover")]
    let mut merged_entities_on_screen = None;
    #[cfg(feature = "render")]
    let mut merged_render_liveness = None;
    #[cfg(feature = "screen")]
    let mut merged_screen_liveness = None;
    let mut crash_seen = false;

    while base < total_frames {
        let current_target = pending_replay.as_ref().map(|(target, _)| *target);
        let phase = match pending_replay.take() {
            Some((target, actions)) => {
                if let Some(archive) = archive.as_mut() {
                    archive.mark_replay_attempted(target);
                }
                EpisodePhase::Replay { target, actions }
            }
            None => EpisodePhase::Live {
                trigger_stall: true,
            },
        };
        let mut app = build();
        let config = EpisodeConfig {
            frame_base: base,
            end_frame: total_frames,
            phase,
            finalize: false,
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
        crash_seen |= crash;
        merge_report_fields(
            &mut report,
            &mut merged_trace,
            &mut merged_digest,
            &mut merged_progress,
            &mut merged_captures,
            &mut merged_exploration,
            &mut merged_held,
            #[cfg(feature = "takeover")]
            &mut merged_ui_surface,
            #[cfg(feature = "takeover")]
            &mut merged_a11y_tree,
            #[cfg(feature = "takeover")]
            &mut merged_entities_on_screen,
            #[cfg(feature = "render")]
            &mut merged_render_liveness,
            #[cfg(feature = "screen")]
            &mut merged_screen_liveness,
        );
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
    final_report.metrics.crash_detected = crash_seen;
    final_report.error = crash_seen.then(|| "run loop panicked".to_string());
    final_report.state_trace = merged_trace;
    final_report.state_digest = merged_digest;
    final_report.progress_samples = merged_progress;
    final_report.captures = merged_captures;
    final_report.exploration = merged_exploration;
    // Drop held records for invariants that failed anywhere in the merged
    // run (the standalone collector applies the same failed-invariant
    // filter against its snapshot).
    merged_held.retain(|h| !final_report.violations.iter().any(|v| v.target == h.name));
    final_report.held_invariants = merged_held;
    #[cfg(feature = "takeover")]
    {
        final_report.ui_surface = merged_ui_surface;
        final_report.a11y_tree = merged_a11y_tree;
        final_report.entities_on_screen = merged_entities_on_screen;
    }
    #[cfg(feature = "render")]
    {
        final_report.render_liveness = merged_render_liveness;
    }
    #[cfg(feature = "screen")]
    {
        final_report.screen_liveness = merged_screen_liveness;
    }
    final_report.archive = archive.as_ref().map(Archive::summary);
    // Finalize on the COMPLETE merged violations: verdict, finding summary
    // and issue-DB gate/mint must see every episode's findings.
    finalize_merged_report(&mut final_report, scenario, crash_seen)?;
    Ok(final_report)
}

#[allow(clippy::too_many_arguments)]
fn merge_report_fields(
    report: &mut PlaytestReport,
    trace: &mut Option<crate::discovery::state_trace::StateTrace>,
    digest: &mut Vec<crate::digest::StateDigest>,
    progress: &mut Vec<crate::progress::ProgressSample>,
    captures: &mut Vec<crate::state::ReportCapture>,
    exploration: &mut Option<crate::explorer::ExplorationSummary>,
    held: &mut Vec<crate::held::HeldInvariant>,
    #[cfg(feature = "takeover")] ui_surface: &mut Option<
        crate::discovery::ui_surface::UiSurfaceResult,
    >,
    #[cfg(feature = "takeover")] a11y_tree: &mut Option<crate::discovery::a11y_tree::A11yTreeDump>,
    #[cfg(feature = "takeover")] entities: &mut Option<
        crate::discovery::entities_on_screen::EntitiesOnScreenDump,
    >,
    #[cfg(feature = "render")] render_liveness: &mut Option<
        crate::discovery::render_liveness::RenderLivenessResult,
    >,
    #[cfg(feature = "screen")] screen_liveness: &mut Option<
        crate::discovery::screen_liveness::ScreenLivenessResult,
    >,
) {
    if let Some(new_trace) = report.state_trace.take() {
        match trace {
            Some(acc) => {
                acc.schedules_run.extend(new_trace.schedules_run);
                for s in new_trace.schedules_never_run {
                    if !acc.schedules_never_run.contains(&s) {
                        acc.schedules_never_run.push(s);
                    }
                }
                acc.schedules_never_run.sort();
                for n in new_trace.notes {
                    if !acc.notes.contains(&n) {
                        acc.notes.push(n);
                    }
                }
                let mut by_name: BTreeMap<String, crate::discovery::state_trace::ResourceChange> =
                    acc.resource_changes
                        .drain(..)
                        .map(|r| (r.name.clone(), r))
                        .collect();
                for rc in new_trace.resource_changes {
                    match by_name.get_mut(&rc.name) {
                        Some(existing) => {
                            existing.first_frame = existing.first_frame.min(rc.first_frame);
                            existing.last_frame = existing.last_frame.max(rc.last_frame);
                            existing.frames_changed += rc.frames_changed;
                            existing.change_frames.extend(rc.change_frames);
                            existing.change_frames.sort_unstable();
                            existing.change_frames.dedup();
                            existing
                                .change_frames
                                .truncate(crate::discovery::state_trace::MAX_CHANGE_FRAMES);
                        }
                        None => {
                            by_name.insert(rc.name.clone(), rc);
                        }
                    }
                }
                acc.resource_changes = by_name.into_values().collect();
            }
            None => *trace = Some(new_trace),
        }
    }
    digest.append(&mut report.state_digest);
    progress.append(&mut report.progress_samples);
    captures.append(&mut report.captures);
    if let Some(new_expl) = report.exploration.take() {
        match exploration {
            Some(acc) => {
                acc.screens_seen += new_expl.screens_seen;
                acc.states_entered.extend(new_expl.states_entered);
                acc.states_entered.sort();
                acc.states_entered.dedup();
                acc.widgets_never_clicked
                    .extend(new_expl.widgets_never_clicked);
                acc.widgets_never_clicked.sort();
                acc.widgets_never_clicked.dedup();
                acc.keys_never_pressed.extend(new_expl.keys_never_pressed);
                acc.keys_never_pressed.sort();
                acc.keys_never_pressed.dedup();
                acc.keys_found.extend(new_expl.keys_found);
                acc.keys_found.sort();
                acc.keys_found.dedup();
                acc.combos_tried += new_expl.combos_tried;
                acc.combos_found.extend(new_expl.combos_found);
                acc.combos_found.sort();
                acc.combos_found.dedup();
                acc.learned_targets += new_expl.learned_targets;
                acc.drags += new_expl.drags;
                acc.back_outs += new_expl.back_outs;
                acc.last_discovery_frame =
                    acc.last_discovery_frame.max(new_expl.last_discovery_frame);
                acc.frames += new_expl.frames;
                acc.verdict = new_expl.verdict;
            }
            None => *exploration = Some(new_expl),
        }
    }
    merge_held(held, &mut report.held_invariants);
    #[cfg(feature = "takeover")]
    {
        if report.ui_surface.is_some() {
            *ui_surface = report.ui_surface.take();
        }
        if report.a11y_tree.is_some() {
            *a11y_tree = report.a11y_tree.take();
        }
        if report.entities_on_screen.is_some() {
            *entities = report.entities_on_screen.take();
        }
    }
    #[cfg(feature = "render")]
    if report.render_liveness.is_some() {
        *render_liveness = report.render_liveness.take();
    }
    #[cfg(feature = "screen")]
    if report.screen_liveness.is_some() {
        *screen_liveness = report.screen_liveness.take();
    }
}

fn merge_held(
    acc: &mut Vec<crate::held::HeldInvariant>,
    episode: &mut Vec<crate::held::HeldInvariant>,
) {
    for entry in episode.drain(..) {
        let Some(existing) = acc
            .iter_mut()
            .find(|h| h.name == entry.name && h.rule == entry.rule)
        else {
            acc.push(entry);
            continue;
        };
        existing.frames_matched += entry.frames_matched;
        if let Some(v) = existing.observed_min {
            if entry.observed_min.is_some_and(|e| e < v) {
                existing.observed_min = entry.observed_min;
            }
        } else {
            existing.observed_min = entry.observed_min;
        }
        if let Some(v) = existing.observed_max {
            if entry.observed_max.is_some_and(|e| e > v) {
                existing.observed_max = entry.observed_max;
            }
        } else {
            existing.observed_max = entry.observed_max;
        }
        match (existing.met_at_frame, entry.met_at_frame) {
            (Some(a), Some(b)) => existing.met_at_frame = Some(a.min(b)),
            (None, b) => existing.met_at_frame = b,
            _ => {}
        }
        for (a, b) in [
            (&mut existing.entity_judgments, entry.entity_judgments),
            (&mut existing.pair_judgments, entry.pair_judgments),
            (&mut existing.entries_clean, entry.entries_clean),
            (&mut existing.episodes_observed, entry.episodes_observed),
        ] {
            if let Some(b) = b {
                *a = Some(a.unwrap_or(0) + b);
            }
        }
        if let Some(b) = entry.worst_frame {
            existing.worst_frame = Some(existing.worst_frame.map_or(b, |a| a.min(b)));
        }
    }
}
