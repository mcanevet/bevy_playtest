//! In-process driver: runs a scenario against an already-built Bevy App.
//!
//! Panic/log hooks, single-threaded executor, scripted keyboard/mouse
//! and explorer bots, frozen-world (soft-lock) diagnostic with an
//! optional UI-liveness watcher (`takeover`). The bounds/NaN
//! final-state oracle checks live in `oracles`; the full rule-name
//! registry in [`crate::rules`].

mod episodes;
mod explorer;
mod mouse;
mod oracles;
mod run;
mod scheduled;
mod scripted;

pub use self::episodes::run_scenario_with_archive;
pub use self::mouse::CursorInputResource;
pub use self::run::{run_scenario, RunState};

use crate::enums::BotType;
use crate::rules::Rule;
use crate::scenario::{Scenario, ScenarioError};
use crate::{rules, sinks};
use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{Schedules, SingleThreadedExecutor};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wall-clock bound on the plugin readiness spin (`PluginsState::Adding`).
pub(crate) const PLUGIN_READINESS_DEADLINE: Duration = Duration::from_secs(30);

/// Finish plugin building exactly like `App::run` would, with a wall-clock
/// deadline on the `Adding` readiness spin.
pub(crate) fn finish_plugins_until(app: &mut App, deadline: Instant) -> Result<(), String> {
    while matches!(app.plugins_state(), bevy_app::PluginsState::Adding) {
        if Instant::now() >= deadline {
            return Err(
                "plugins did not become ready before the setup readiness deadline".to_string(),
            );
        }
        bevy_tasks::tick_global_task_pools_on_main_thread();
    }
    if matches!(app.plugins_state(), bevy_app::PluginsState::Ready) {
        app.finish();
        app.cleanup();
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario resource
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct ScenarioResource(Arc<Scenario>);

/// Wrapper giving core's Bevy-free Violations Resource status in this crate.
/// `.0` carries gating/informational findings; `.1` carries advisory
/// diagnostics (world-scale heuristics) in the same resource so no extra
/// harness resource entity pollutes entity IDs or the progress surface.
#[derive(Resource, Default)]
pub struct RunViolations(pub crate::state::Violations, pub crate::state::Violations);

// ---------------------------------------------------------------------------
// Panic hook (global, one-time install via core's sinks)
// ---------------------------------------------------------------------------

/// Install the crash-capturing panic hook (idempotent). Shared by
/// the driven run (`run_scenario`) and lint mode's warm-up frame so a
/// boot panic produces a report in both modes, never a bare exit-101
/// crash.
pub(crate) fn install_panic_hook() {
    sinks::install_panic_hook();
}

// ---------------------------------------------------------------------------
// Single-threaded executor enforcement
// ---------------------------------------------------------------------------

/// Apply a deterministic shuffle seed to every schedule currently in
/// the App. Must run before schedules are first initialized: Bevy
/// applies `shuffle_seed` while building the schedule graph, and an
/// already-built schedule is rejected loudly rather than silently
/// retaining its canonical order.
fn apply_schedule_shuffle_seed(app: &mut App, seed: u64) -> Result<(), ScenarioError> {
    let Some(mut schedules) = app.world_mut().remove_resource::<Schedules>() else {
        return Err(ScenarioError::Rejected(
            "schedule_shuffle_seed: Schedules not found".into(),
        ));
    };
    let mut error = None;
    for (label, schedule) in schedules.iter_mut() {
        if schedule.systems().is_ok() {
            error = Some(ScenarioError::Rejected(format!(
                "schedule_shuffle_seed {seed} cannot apply to schedule                  {label:?}: it was already initialized before the run                  driver configured shuffle settings"
            )));
            break;
        }
        let mut settings = schedule.get_build_settings();
        settings.shuffle_seed = Some(seed);
        schedule.set_build_settings(settings);
    }
    app.world_mut().insert_resource(schedules);
    if let Some(error) = error {
        return Err(error);
    }
    Ok(())
}

fn force_single_threaded(app: &mut App) -> Result<(), ScenarioError> {
    let Some(mut schedules) = app.world_mut().remove_resource::<Schedules>() else {
        return Err(ScenarioError::Rejected(
            "force_single_threaded: Schedules not found".into(),
        ));
    };
    for (_, sched) in schedules.iter_mut() {
        sched.set_executor(SingleThreadedExecutor::new());
    }
    app.world_mut().insert_resource(schedules);
    Ok(())
}
fn is_scripted_bot(scenario: Option<Res<ScenarioResource>>) -> bool {
    // Fleet-aware: ANY scripted effective bot schedules the keyboard
    // system. In v1 that means the singular bot, or every entry of a
    // bots-list fleet (rule 6 restricts entries to scripted bots).
    scenario.is_some_and(|s| {
        s.0.effective_bots()
            .any(|bot| bot.bot_type == BotType::Scripted)
    })
}

/// Public re-export of the child-side informational classifier for
/// the parent-side sweep gate: the gate must replicate WHICH
/// violations the child treated as gating (contextual: escalated
/// `log_warn` under `strict_warnings`), not just which are
/// fingerprintable. Sharing one function is the no-drift guarantee.
pub fn is_progress_informational_public(
    rule: &str,
    strict_warnings: bool,
    require_surface: bool,
) -> bool {
    is_progress_informational(rule, strict_warnings, require_surface)
}

/// Phase-aware informational classifier shared by verdict, finding summary
/// and report rendering. A prelude-phase `log_error` is informational only
/// when the scenario explicitly sets `prelude_errors_gate: false`.
pub fn is_violation_informational_public(
    rule: &str,
    phase: Option<&str>,
    strict_warnings: bool,
    require_surface: bool,
    prelude_errors_gate: bool,
) -> bool {
    if !prelude_errors_gate && rule == "log_error" && phase == Some("prelude") {
        return true;
    }
    is_progress_informational_public(rule, strict_warnings, require_surface)
}

/// Whether a rule is informational (non-gating). When the scenario sets
/// `strict_warnings`, log warnings escalate to gating failures
/// (strict_warnings is the generic "everything you report, I mean it"
/// knob). World-scale heuristics are diagnostics and never escalate. The demoted progress
/// advisories (`stalled_progress_advisory`, `progress_surface_empty`)
/// are deliberately ABSENT from the escalation list: after the rules
/// audit they are opt-in (emitted only for scenarios that declare what
/// progress means) and warn-only by construction — no knob gates them.
fn is_informational(rule: &str, strict_warnings: bool) -> bool {
    if strict_warnings && rule == "log_warn" {
        return false;
    }
    // Delegate to the registry-derived classification so the two cannot
    // drift (see Rule::is_informational for the member list).
    Rule::from_name(rule).is_some_and(rules::Rule::is_informational)
}

/// Whether a rule stays non-gating when BOTH escalation knobs are
/// considered: `strict_warnings` (generic) and
/// `liveness.progress.require_surface` (progress-specific). Neither
/// escalates the demoted progress rules — they are warn-only by
/// construction (`require_surface` only opts a scenario INTO
/// emission; see `progress::progress_declared`).
fn is_progress_informational(rule: &str, strict_warnings: bool, _require_surface: bool) -> bool {
    is_informational(rule, strict_warnings)
}

/// One informational `input_undelivered` finding per key code whose
/// injected presses never reached `ButtonInput`.
fn undelivered_input_findings(
    input_trace: &[crate::state::InputTraceEntry],
) -> Vec<crate::state::ViolationEntry> {
    let mut out = Vec::new();
    // Delivery-trace findings (B1 cheap tier): undelivered presses →
    // one informational `input_undelivered` finding per CODE
    // (deduped across frames — the disclosure names the blind
    // channel; the trace series carries the per-frame facts).
    for code in input_trace
        .iter()
        .filter(|t| t.status == crate::state::InputDeliveryStatus::Undelivered)
        .map(|t| t.code.clone())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let hits: Vec<u64> = input_trace
            .iter()
            .filter(|t| {
                t.status == crate::state::InputDeliveryStatus::Undelivered && t.code == code
            })
            .map(|t| t.frame)
            .collect();
        out.push(crate::state::ViolationEntry {
            rule: Rule::InputUndelivered.into(),
            target: code.clone(),
            first_frame: *hits.first().unwrap_or(&0),
            last_frame: *hits.last().unwrap_or(&0),
            count: hits.len() as u64,
            detail: format!(
                "{} press(es) of '{}' injected but never registered on \
                 ButtonInput (no just_pressed/pressed after the injection \
                 kind/key per-frame in input_trace). Classic causes: a \
                 missing or doubled InputPlugin, or game code clearing \
                 the channel",
                hits.len(),
                code
            ),
            last_detail: format!("{} undelivered press(es) of '{}'", hits.len(), code),
            meta: None,
            phase: None,
            issue: None,
            suppressed_by: None,
        });
    }
    out
}

/// The run-level vacuity guards: a run that never had a `Transform` or
/// UI entity to check gets `vacuous_run` (unless something else already
/// gates or it crashed), and every declared invariant `vacuous_invariant`.
fn vacuity_findings(
    snap: &mut Vec<crate::state::ViolationEntry>,
    entities_observable: bool,
    crash_detected: bool,
    scenario: &Scenario,
    last_frame: u64,
) {
    // Vacuity guard: if the whole run never had a Transform or UI entity the
    // oracles could check, a Pass proves nothing about the game (bot
    // inputs hitting a void are unobservable activity). Flag loudly.
    // Tracked DURING the run (any-frame observability), not post-hoc:
    // a game whose entities despawn before the end is NOT vacuous.
    // Only on a run with nothing else gating so far: a vacuous run is
    // the reason for a Fail, not one more finding on top of others.
    let gating_so_far = snap
        .iter()
        .any(|v| !is_informational(v.rule.as_str(), scenario.strict_warnings));
    if !crash_detected && !gating_so_far && !entities_observable {
        let remedy = if cfg!(feature = "takeover") {
            "spawn entities with a Transform or UiTransform so oracles have something to check"
        } else {
            "spawn entities with a Transform so oracles have something to check"
        };
        snap.push(crate::state::ViolationEntry {
            rule: Rule::VacuousRun.into(),
            target: "run".to_string(),
            first_frame: 0,
            last_frame,
            count: 1,
            detail: format!("no entities to observe — the run is vacuous; {remedy}"),
            last_detail: "no entities to observe — the run is vacuous".to_string(),
            meta: None,
            phase: None,
            issue: None,
            suppressed_by: None,
        });
    }

    // Per-invariant vacuity guard: an invariant that never had a single
    // entity to check proves nothing. Same any-frame criterion as
    // vacuous_run; reported per invariant name so the offender is named.
    if !entities_observable {
        for inv in &scenario.invariants {
            snap.push(crate::state::ViolationEntry {
                rule: Rule::VacuousInvariant.into(),
                target: inv.name.clone(),
                first_frame: 0,
                last_frame,
                count: 1,
                detail: format!(
                    "invariant '{}' matched zero entities over the whole run; \
                     the check proves nothing until there is something to check",
                    inv.name
                ),
                last_detail: format!("invariant '{}' matched zero entities", inv.name),
                meta: None,
                phase: None,
                issue: None,
                suppressed_by: None,
            });
        }
    }
}
