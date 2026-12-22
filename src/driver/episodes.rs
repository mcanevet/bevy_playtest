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
//!   normal `ActionQueue` as it drains. Each settled frame is reduced
//!   with the same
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
    finalize_merged_report, run_scenario_inner, EpisodeCarry, EpisodeConfig, EpisodePhase,
    EpisodeSignal,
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
/// contract as the removed two-pass verifier).
pub fn run_scenario_with_archive(
    build: impl Fn() -> App,
    scenario: &Scenario,
) -> Result<PlaytestReport, ScenarioError> {
    crate::scenario::validate_scenario(scenario)?;
    let total_frames = crate::scenario::seconds_to_ticks_ceil(scenario.duration_s, scenario.tps)
        .ok_or_else(|| {
            ScenarioError::Rejected(format!(
                "duration_s {} cannot be represented as a tick count",
                scenario.duration_s
            ))
        })?;
    let explorer = is_explorer_scenario(scenario);
    let mut archive: Option<Archive> = explorer.then(Archive::default);

    let mut base = 0u64;
    let mut merged_violations = Violations::default();
    let mut merged_diagnostics = Violations::default();
    let mut action_log = Vec::new();
    let mut input_trace = Vec::new();
    let mut input_count = 0u64;
    let mut worst_frame_ms = 0f64;
    let mut last_report: Option<PlaytestReport> = None;
    let mut capture_lost = 0u32;
    let mut pending_replay: Option<(PlaceKey, Vec<Action>)> = None;
    #[cfg(feature = "snapshot")]
    let mut pending_snapshot: Option<crate::snapshot::WorldSnapshot> = None;
    let mut merged_trace: Option<crate::discovery::state_trace::StateTrace> = None;
    let mut merged_digest = Vec::new();
    let mut merged_progress = Vec::new();
    let mut merged_captures = Vec::new();
    let mut merged_held: Vec<crate::held::HeldInvariant> = Vec::new();
    let mut merged_learned: Option<crate::state::LearnedSummary> = None;
    #[cfg(feature = "takeover")]
    let mut merged_ui_surface = None;
    #[cfg(feature = "takeover")]
    let mut merged_entities_on_screen = None;
    let mut crash_seen = false;
    let mut last_episode_crashed = false;
    let mut carry = EpisodeCarry::default();
    let mut episode_epoch = 0u64;
    let mut wall_time_s = 0.0f64;
    #[cfg(feature = "input-readers")]
    let mut merged_lw_declared: Vec<crate::discovery::lw::LwDeclaration> = Vec::new();
    #[cfg(feature = "input-readers")]
    let mut merged_lw_tap_stats: Vec<crate::discovery::lw::LwTapStats> = Vec::new();
    #[cfg(feature = "input-readers")]
    let mut merged_bei_declared: Vec<crate::discovery::bei::BeiDeclaration> = Vec::new();
    #[cfg(feature = "input-readers")]
    let mut merged_bei_run_stats: Vec<crate::discovery::bei::BeiRunStat> = Vec::new();

    while base < total_frames {
        let current_target = pending_replay.as_ref().map(|(target, _)| *target);
        let phase = match pending_replay.take() {
            Some((target, actions)) => {
                if let Some(archive) = archive.as_mut() {
                    archive.mark_replay_attempted(target);
                }
                #[cfg(feature = "snapshot")]
                let snapshot = {
                    let snapshot = pending_snapshot.take();
                    if scenario.snapshot_replay && snapshot.is_none() {
                        if let Some(archive) = archive.as_mut() {
                            archive.note_snapshot_fallback();
                        }
                    }
                    snapshot
                };
                EpisodePhase::Replay {
                    target,
                    actions,
                    #[cfg(feature = "snapshot")]
                    snapshot,
                }
            }
            None => EpisodePhase::Live {
                trigger_stall: true,
            },
        };
        let mut app = build();
        let config = EpisodeConfig {
            frame_base: base,
            end_frame: total_frames,
            epoch: episode_epoch,
            phase,
            finalize: false,
        };
        episode_epoch += 1;
        let (mut report, signal) =
            run_scenario_inner(&mut app, scenario, config, &mut archive, &mut carry)?;
        capture_lost = capture_lost.saturating_add(report.capture_lost);
        let advanced = report.frame_count.saturating_sub(base);
        wall_time_s += report.wall_time_s;
        #[cfg(feature = "input-readers")]
        {
            for row in &report.lw_declared {
                if !merged_lw_declared.contains(row) {
                    merged_lw_declared.push(row.clone());
                }
            }
            merge_lw_stats(&mut merged_lw_tap_stats, &report.lw_tap_stats);
            for row in &report.bei_declared {
                if !merged_bei_declared.contains(row) {
                    merged_bei_declared.push(row.clone());
                }
            }
            merge_bei_stats(&mut merged_bei_run_stats, &report.bei_run_stats);
        }
        merged_violations.merge(&mut Violations {
            entries: report
                .violations
                .drain(..)
                .map(|v| ((v.rule.name().to_string(), v.target.clone()), v))
                .collect(),
        });
        merged_diagnostics.merge(&mut Violations {
            entries: report
                .diagnostics
                .drain(..)
                .map(|v| ((v.rule.name().to_string(), v.target.clone()), v))
                .collect(),
        });
        action_log.append(&mut report.action_log);
        input_trace.append(&mut report.input_trace);
        input_count += report.metrics.input_count;
        worst_frame_ms = worst_frame_ms.max(report.metrics.worst_frame_ms);
        let crash = report.metrics.crash_detected;
        crash_seen |= crash;
        last_episode_crashed = crash;
        if let Some(learned) = report.learned.take() {
            match &mut merged_learned {
                Some(acc) => acc.merge_from(&learned),
                None => merged_learned = Some(learned),
            }
        }
        merge_report_fields(
            &mut report,
            &mut merged_trace,
            &mut merged_digest,
            &mut merged_progress,
            &mut merged_captures,
            &mut merged_held,
            #[cfg(feature = "takeover")]
            &mut merged_ui_surface,
            #[cfg(feature = "takeover")]
            &mut merged_entities_on_screen,
        );
        last_report = Some(report);
        base += advanced;

        if crash {
            break;
        }
        match signal {
            EpisodeSignal::ConfirmFinished { .. } => {}
            EpisodeSignal::Completed => {
                if advanced == 0 {
                    break;
                }
            }
            EpisodeSignal::Stalled => {
                pending_replay = archive.as_ref().and_then(Archive::next_frontier);
                #[cfg(feature = "snapshot")]
                if let Some((target, _)) = &pending_replay {
                    pending_snapshot = if scenario.snapshot_replay {
                        archive
                            .as_mut()
                            .and_then(|archive| archive.take_snapshot(*target))
                    } else {
                        None
                    };
                }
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
                #[cfg(feature = "snapshot")]
                if let Some((target, _)) = &pending_replay {
                    pending_snapshot = if scenario.snapshot_replay {
                        archive
                            .as_mut()
                            .and_then(|archive| archive.take_snapshot(*target))
                    } else {
                        None
                    };
                }
                // No frontier left: `None` means the next iteration runs
                // a fresh live episode.
            }
            #[cfg(feature = "snapshot")]
            EpisodeSignal::SnapshotFallback => {
                // Snapshot restore verification failed after mutating the
                // episode world; retry the SAME target with ordinary input
                // replay in a fresh App, and disclose the fallback.
                if let Some(target) = current_target {
                    if let Some(archive) = archive.as_mut() {
                        let actions = archive.actions_for(target).unwrap_or_default();
                        pending_replay = Some((target, actions));
                    }
                    pending_snapshot = None;
                } else if advanced == 0 {
                    break;
                }
            }
        }
    }

    // Confirm key/chord reaction credits by replaying the action prefix
    // WITHOUT the reacting action in a fresh App: if the NEW target
    // place is reached anyway (a timed transition, not the key), drop
    // that claim's credit. Bounded per run; failures/crashes/non-
    // reconstructed pre-places stay unconfirmed and keep their credit.
    const MAX_CONFIRMATIONS: usize = 8;
    enum ProbeResult {
        Confirmed,
        Rejected,
        Unconfirmed,
    }
    let mut confirmed = 0usize;
    let mut rejected = 0usize;
    let mut unconfirmed = 0usize;
    let mut confirm_wall_time_s = 0.0f64;
    let claims = std::mem::take(&mut carry.reaction_claims);
    // A crashed final episode already published its per-frame partial
    // coverage; never rebuild it from a previous episode's carry.
    let mut coverage_inputs = carry.coverage_inputs.take();
    if last_episode_crashed {
        coverage_inputs = None;
    }
    let final_epoch = coverage_inputs.as_ref().map(|inputs| inputs.epoch);
    // Per-claim rejection, then drop a candidate's credit only when
    // every claim for that candidate in the final episode was rejected
    // (a different genuine reaction of the same key keeps its credit).
    let mut claims_dropped: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut claims_kept: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut attempts = 0usize;
    for claim in claims {
        if Some(claim.epoch) != final_epoch {
            continue;
        }
        let result = if !claim.confirmable || attempts >= MAX_CONFIRMATIONS {
            ProbeResult::Unconfirmed
        } else {
            attempts += 1;
            let started = std::time::Instant::now();
            let probe = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut app = build();
                let mut confirm_archive: Option<crate::input::archive::Archive> = None;
                let mut confirm_carry = EpisodeCarry::default();
                let config = EpisodeConfig {
                    frame_base: 0,
                    end_frame: u64::MAX,
                    epoch: episode_epoch,
                    phase: EpisodePhase::Confirm {
                        target: claim.target,
                        pre: claim.pre_place,
                        actions: claim.prefix.clone(),
                    },
                    finalize: false,
                };
                episode_epoch += 1;
                match run_scenario_inner(
                    &mut app,
                    scenario,
                    config,
                    &mut confirm_archive,
                    &mut confirm_carry,
                ) {
                    Ok((report, signal)) => {
                        if report.metrics.crash_detected {
                            ProbeResult::Unconfirmed
                        } else {
                            match signal {
                                EpisodeSignal::ConfirmFinished {
                                    reached_target: true,
                                    ..
                                } => ProbeResult::Rejected,
                                EpisodeSignal::ConfirmFinished {
                                    reached_target: false,
                                    reached_pre: true,
                                } => ProbeResult::Confirmed,
                                _ => ProbeResult::Unconfirmed,
                            }
                        }
                    }
                    Err(_) => ProbeResult::Unconfirmed,
                }
            }));
            confirm_wall_time_s += started.elapsed().as_secs_f64();
            match probe {
                Ok(result) => result,
                Err(_) => ProbeResult::Unconfirmed,
            }
        };
        let outcome = match result {
            ProbeResult::Rejected => {
                rejected += 1;
                true
            }
            ProbeResult::Confirmed => {
                confirmed += 1;
                false
            }
            ProbeResult::Unconfirmed => {
                unconfirmed += 1;
                false
            }
        };
        if outcome {
            claims_dropped.insert(claim.candidate_key);
        } else {
            claims_kept.insert(claim.candidate_key);
        }
    }
    wall_time_s += confirm_wall_time_s;
    if let Some(inputs) = coverage_inputs {
        let dropped: std::collections::BTreeSet<String> =
            claims_dropped.difference(&claims_kept).cloned().collect();
        let reacted: std::collections::BTreeSet<String> = inputs
            .reacted
            .into_iter()
            .filter(|key| !dropped.contains(key))
            .collect();
        if let Some(report) = last_report.as_mut() {
            report.coverage = Some(super::explorer::explorer_coverage(
                inputs.places,
                &inputs.seen,
                &inputs.tried,
                &reacted,
                &inputs.tried_kinds,
                (confirmed, rejected, unconfirmed),
            ));
        }
    }

    let mut final_report = last_report.ok_or_else(|| {
        ScenarioError::Rejected("run_scenario_with_archive: zero frame budget".to_string())
    })?;
    final_report.capture_lost = capture_lost;
    final_report.violations = merged_violations.snapshot();
    final_report.diagnostics = merged_diagnostics.snapshot();
    final_report.action_log = action_log;
    final_report.input_trace = input_trace;
    final_report.metrics.input_count = input_count;
    final_report.metrics.worst_frame_ms = worst_frame_ms;
    final_report.frame_count = base;
    if final_report.tps > 0 {
        final_report.simulated_duration_s = base as f64 / final_report.tps as f64;
    }
    final_report.metrics.frame_count = base;
    final_report.metrics.crash_detected = crash_seen;
    if crash_seen && final_report.error.is_none() {
        final_report.error = Some("run loop panicked".to_string());
    }
    final_report.state_trace = merged_trace;
    final_report.state_digest = merged_digest;
    merged_progress.sort_by_key(|s| s.frame);
    merged_progress.dedup_by_key(|s| s.frame);
    final_report.progress_samples = merged_progress;
    final_report.captures = merged_captures;
    final_report.wall_time_s = wall_time_s;
    final_report.learned = merged_learned;
    #[cfg(feature = "input-readers")]
    {
        final_report.lw_declared = merged_lw_declared.clone();
        final_report.lw_tap_stats = merged_lw_tap_stats.clone();
        final_report.lw_reconciled =
            if final_report.lw_declared.is_empty() && final_report.lw_tap_stats.is_empty() {
                None
            } else {
                Some(crate::discovery::lw::reconcile_without_liveness(
                    &crate::discovery::lw::LwRunEvidence {
                        declared: final_report.lw_declared.clone(),
                        stats: final_report.lw_tap_stats.clone(),
                    },
                ))
            };
        final_report.bei_declared = merged_bei_declared.clone();
        final_report.bei_run_stats = merged_bei_run_stats.clone();
        final_report.bei_findings =
            if final_report.bei_declared.is_empty() && final_report.bei_run_stats.is_empty() {
                None
            } else {
                Some(crate::discovery::bei::reconcile(
                    &final_report.bei_declared,
                    &final_report.bei_run_stats,
                ))
            };
    }
    // Captures: an authored capture that landed in ANY episode satisfies
    // the requirement; only report unfulfilled for tags that never landed
    // anywhere in the merged run.
    #[cfg(feature = "screen")]
    {
        let landed_tags: std::collections::HashSet<&str> = final_report
            .captures
            .iter()
            .filter(|c| crate::discovery::captures::row_fulfills(c.status.as_deref()))
            .map(|c| c.tag.as_str())
            .collect();
        let failed_tags: std::collections::HashSet<&str> = final_report
            .captures
            .iter()
            .filter(|c| crate::discovery::captures::row_failed(c.status.as_deref()))
            .map(|c| c.tag.as_str())
            .collect();
        final_report.violations.retain(|v| {
            v.rule != "capture_unfulfilled"
                || !landed_tags.contains(v.target.as_str())
                || failed_tags.contains(v.target.as_str())
        });
    }
    // Drop held records for invariants that failed anywhere in the merged
    // run (the standalone collector applies the same failed-invariant
    // filter against its snapshot).
    merged_held.retain(|h| !final_report.violations.iter().any(|v| v.target == h.name));
    final_report.held_invariants = merged_held;
    #[cfg(feature = "takeover")]
    {
        final_report.ui_surface = merged_ui_surface;
        final_report.entities_on_screen = merged_entities_on_screen;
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
    held: &mut Vec<crate::held::HeldInvariant>,
    #[cfg(feature = "takeover")] ui_surface: &mut Option<
        crate::discovery::ui_surface::UiSurfaceResult,
    >,
    #[cfg(feature = "takeover")] entities: &mut Option<
        crate::discovery::entities_on_screen::EntitiesOnScreenDump,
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
                if let Some(coverage) = new_trace.state_coverage {
                    crate::discovery::state_trace::merge_state_coverage(
                        &mut acc.state_coverage,
                        coverage,
                    );
                }
            }
            None => *trace = Some(new_trace),
        }
    }
    digest.append(&mut report.state_digest);
    progress.append(&mut report.progress_samples);
    captures.append(&mut report.captures);
    merge_held(held, &mut report.held_invariants);
    #[cfg(feature = "takeover")]
    {
        if report.ui_surface.is_some() {
            *ui_surface = report.ui_surface.take();
        }
        if report.entities_on_screen.is_some() {
            *entities = report.entities_on_screen.take();
        }
    }
}

#[cfg(feature = "input-readers")]
fn merge_lw_stats(
    acc: &mut Vec<crate::discovery::lw::LwTapStats>,
    episode: &[crate::discovery::lw::LwTapStats],
) {
    for row in episode {
        match acc
            .iter_mut()
            .find(|r| r.action_map == row.action_map && r.action == row.action)
        {
            Some(existing) => {
                existing.pressed_frames += row.pressed_frames;
                existing.fired_frames += row.fired_frames;
                existing.disabled |= row.disabled;
                existing
                    .pressed_inputs
                    .extend(row.pressed_inputs.iter().cloned());
            }
            None => acc.push(row.clone()),
        }
    }
}

#[cfg(feature = "input-readers")]
fn merge_bei_stats(
    acc: &mut Vec<crate::discovery::bei::BeiRunStat>,
    episode: &[crate::discovery::bei::BeiRunStat],
) {
    for row in episode {
        match acc.iter_mut().find(|r| {
            r.epoch == row.epoch
                && r.context_entity == row.context_entity
                && r.action_entity == row.action_entity
        }) {
            Some(existing) => {
                existing.pressed_frames += row.pressed_frames;
                existing.fired_frames += row.fired_frames;
                existing.context_inactive_observed |= row.context_inactive_observed;
                existing.mocked_observed |= row.mocked_observed;
                existing
                    .pressed_inputs
                    .extend(row.pressed_inputs.iter().cloned());
            }
            None => acc.push(row.clone()),
        }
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
        // Peak scope: larger entity count replaces (earlier frame wins
        // ties, matching HeldBookkeeping::observe_component_frame).
        if let Some(b) = entry.peak_entities {
            if existing.peak_entities.is_none_or(|a| b > a) {
                existing.peak_entities = Some(b);
                existing.peak_entities_frame = entry.peak_entities_frame;
            }
        }
        // Nearest margin: smaller is closer to violating.
        if let Some(b) = entry.nearest_margin {
            if existing.nearest_margin.is_none_or(|a| b < a) {
                existing.nearest_margin = Some(b);
                existing.nearest_margin_frame = entry.nearest_margin_frame;
            }
        }
        if let Some(b) = entry.driver_advanced {
            existing.driver_advanced = Some(existing.driver_advanced.unwrap_or(0.0) + b);
        }
        for (a, b) in [
            (&mut existing.entity_judgments, entry.entity_judgments),
            (&mut existing.pair_judgments, entry.pair_judgments),
            (&mut existing.episodes_observed, entry.episodes_observed),
        ] {
            if let Some(b) = b {
                *a = Some(a.unwrap_or(0) + b);
            }
        }
        if let Some(b) = entry.worst_frame {
            let prefer_max = existing
                .predicate
                .as_deref()
                .is_some_and(|p| p.starts_with("lt ") || p.starts_with("le "));
            existing.worst_frame = Some(match (existing.worst_frame, prefer_max) {
                (Some(a), true) => a.max(b),
                (Some(a), false) => a.min(b),
                (None, _) => b,
            });
        }
        // Episode-tier near-miss folds: episodes and spans accumulate
        // across episodes; worst is the largest span (earlier frame wins
        // ties, matching EpisodeHeldStats).
        if let (Some(a), Some(b)) = (existing.worst_episode_span, entry.worst_episode_span) {
            let existing_frame = existing.worst_episode_frame.unwrap_or(u64::MAX);
            let entry_frame = entry.worst_episode_frame.unwrap_or(u64::MAX);
            let entry_wins = b > a || (b == a && entry_frame < existing_frame);
            if entry_wins {
                existing.worst_episode_span = Some(b);
                existing.worst_episode_frame = entry.worst_episode_frame;
            }
        } else if existing.worst_episode_span.is_none() {
            existing.worst_episode_span = entry.worst_episode_span;
            existing.worst_episode_frame = entry.worst_episode_frame;
        }
        // Headroom extremums.
        if let (Some(a), Some(b)) = (existing.closest_approach, entry.closest_approach) {
            if b < a {
                existing.closest_approach = Some(b);
                existing.closest_approach_frame = entry.closest_approach_frame;
            }
        } else if existing.closest_approach.is_none() {
            existing.closest_approach = entry.closest_approach;
            existing.closest_approach_frame = entry.closest_approach_frame;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(name: &str, frames: u64, driver: f64) -> crate::held::HeldInvariant {
        crate::held::HeldInvariant {
            name: name.into(),
            rule: "stays".into(),
            target: "R.x".into(),
            predicate: None,
            frames_matched: frames,
            observed_min: None,
            observed_max: None,
            worst_frame: None,
            met_at_frame: None,
            deadline_frame: None,
            episodes_fired: None,
            driver_advanced: Some(driver),
            driver: None,
            eventually_s: None,
            window_s: None,
            entity_judgments: None,
            peak_entities: None,
            peak_entities_frame: None,
            nearest_margin: None,
            nearest_margin_frame: None,
            episodes_observed: None,
            worst_episode_span: None,
            worst_episode_frame: None,
            pair_judgments: None,
            closest_approach: None,
            closest_approach_frame: None,
        }
    }

    /// End-to-end double-count guard: a temporal invariant judged on 100
    /// frames in episode 0 and 50 in episode 1 reports 150 (not 250)
    /// across the merged run. The carried book contributes only the
    /// new episode's delta because restore resets per-episode counters.
    #[test]
    fn merge_held_sums_episode_deltas_not_carried_cumulative_totals() {
        let mut merged = Vec::new();
        let mut ep0 = vec![held("t", 100, 1.0)];
        merge_held(&mut merged, &mut ep0);
        let mut ep1 = vec![held("t", 50, 0.5)];
        merge_held(&mut merged, &mut ep1);
        assert_eq!(merged[0].frames_matched, 150);
        assert_eq!(merged[0].driver_advanced, Some(1.5));
    }

    #[test]
    fn merge_report_fields_unions_state_coverage_across_episodes() {
        fn report_with(entered: &str, never: &str, note: &str) -> PlaytestReport {
            let mut report = PlaytestReport::crashed_empty();
            report.state_trace = Some(crate::discovery::state_trace::StateTrace {
                state_coverage: Some(crate::state::StateCoverage {
                    by_state: vec![crate::state::StateTypeCoverage {
                        state_type: "game::Phase".into(),
                        declared_variants: vec!["Menu".into(), "Playing".into(), "Secret".into()],
                        entered_variants: vec![entered.into()],
                        never_entered: vec![never.into()],
                    }],
                    notes: vec![note.into()],
                }),
                ..Default::default()
            });
            report
        }
        let mut acc_trace = None;
        let mut digest = Vec::new();
        let mut progress = Vec::new();
        let mut captures = Vec::new();
        let mut held_rows = Vec::new();
        #[cfg(feature = "takeover")]
        let mut ui_surface = None;
        #[cfg(feature = "takeover")]
        let mut entities = None;
        let mut r0 = report_with("Menu", "Playing", "note-a");
        merge_report_fields(
            &mut r0,
            &mut acc_trace,
            &mut digest,
            &mut progress,
            &mut captures,
            &mut held_rows,
            #[cfg(feature = "takeover")]
            &mut ui_surface,
            #[cfg(feature = "takeover")]
            &mut entities,
        );
        let mut r1 = report_with("Playing", "Menu", "note-b");
        merge_report_fields(
            &mut r1,
            &mut acc_trace,
            &mut digest,
            &mut progress,
            &mut captures,
            &mut held_rows,
            #[cfg(feature = "takeover")]
            &mut ui_surface,
            #[cfg(feature = "takeover")]
            &mut entities,
        );
        let coverage = acc_trace
            .expect("trace kept")
            .state_coverage
            .expect("coverage kept");
        let row = &coverage.by_state[0];
        assert_eq!(
            row.declared_variants,
            vec!["Menu", "Playing", "Secret"],
            "{row:?}"
        );
        assert_eq!(row.entered_variants, vec!["Menu", "Playing"], "{row:?}");
        assert_eq!(row.never_entered, vec!["Secret"], "{row:?}");
        assert_eq!(coverage.notes, vec!["note-a", "note-b"]);
    }

    #[test]
    fn finalize_merged_report_preserves_outcome_metadata() {
        let scenario: crate::scenario::Scenario = serde_json::from_str(
            r#"{"bot":{"type":"explorer","seed":42},"duration_s":1.0,"required":true}"#,
        )
        .unwrap();
        let action = crate::state::ActionEntry {
            frame: 7,
            source: "explorer".to_string(),
            action: "key_press".to_string(),
            details: Some("KeyW".to_string()),
        };

        let mut inconclusive = PlaytestReport::crashed_empty();
        inconclusive.action_log.push(action.clone());
        inconclusive.inconclusive_reason = Some("missing readiness".to_string());
        inconclusive.status = crate::enums::PlaytestStatus::Inconclusive {
            reason: "missing readiness".to_string(),
        };
        finalize_merged_report(&mut inconclusive, &scenario, false).unwrap();
        assert!(inconclusive.status.is_inconclusive());
        assert_eq!(
            inconclusive.inconclusive_reason.as_deref(),
            Some("missing readiness")
        );
        assert!(inconclusive.required_journey);

        let mut failure = PlaytestReport::crashed_empty();
        failure.action_log.push(action);
        failure.violations.push(crate::state::ViolationEntry {
            rule: crate::rules::Rule::LogError.into(),
            target: "game".to_string(),
            first_frame: 3,
            last_frame: 3,
            count: 1,
            detail: "boom".to_string(),
            last_detail: "boom".to_string(),
            meta: None,
            phase: None,
            issue: None,
            suppressed_by: None,
        });
        finalize_merged_report(&mut failure, &scenario, false).unwrap();
        match &failure.status {
            crate::enums::PlaytestStatus::GameFailure { last_input, .. } => {
                assert!(
                    last_input
                        .as_deref()
                        .is_some_and(|input| input.contains("key_press")),
                    "merged GameFailure must preserve last_input: {last_input:?}"
                );
            }
            other => panic!("expected GameFailure, got {other:?}"),
        }

        let mut failure_no_logs = PlaytestReport::crashed_empty();
        failure_no_logs.status = crate::enums::PlaytestStatus::GameFailure {
            first_unmet: Some("old @ target".to_string()),
            tick: Some(2),
            observed: Some("old detail".to_string()),
            last_input: Some("scripted key W @ frame 1".to_string()),
        };
        failure_no_logs
            .violations
            .push(crate::state::ViolationEntry {
                rule: crate::rules::Rule::LogError.into(),
                target: "game".to_string(),
                first_frame: 3,
                last_frame: 3,
                count: 1,
                detail: "boom".to_string(),
                last_detail: "boom".to_string(),
                meta: None,
                phase: None,
                issue: None,
                suppressed_by: None,
            });
        finalize_merged_report(&mut failure_no_logs, &scenario, false).unwrap();
        match &failure_no_logs.status {
            crate::enums::PlaytestStatus::GameFailure { last_input, .. } => {
                assert_eq!(
                    last_input.as_deref(),
                    Some("scripted key W @ frame 1"),
                    "merged GameFailure must preserve existing last_input when logs are empty"
                );
            }
            other => panic!("expected GameFailure, got {other:?}"),
        }

        let mut crash = PlaytestReport::crashed_empty();
        crash.status = crate::enums::PlaytestStatus::Crash {
            phase: "prelude".to_string(),
            message: Some("boom".to_string()),
            location: Some("game.rs:10".to_string()),
        };
        finalize_merged_report(&mut crash, &scenario, true).unwrap();
        match &crash.status {
            crate::enums::PlaytestStatus::Crash {
                phase,
                message,
                location,
            } => {
                assert_eq!(phase, "prelude");
                assert_eq!(message.as_deref(), Some("boom"));
                assert_eq!(location.as_deref(), Some("game.rs:10"));
            }
            other => panic!("expected Crash, got {other:?}"),
        }
    }
}
