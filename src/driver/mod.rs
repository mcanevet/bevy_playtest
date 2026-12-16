//! In-process driver: runs a scenario against an already-built Bevy App.
//!
//! Panic/log hooks, single-threaded executor, chaos + synthetic
//! keyboard/mouse bots, frame-timing oracle, frozen-world (soft-lock)
//! oracle with an optional UI-liveness watcher (`takeover`). The
//! bounds/NaN transform oracles live in `oracles`; the full
//! rule-name registry in [`crate::rules`].

mod chaos_keyboard;
mod chaos_mouse;
mod episodes;
mod explorer;
mod oracles;
mod run;
mod scheduled;
mod scripted;

pub use self::chaos_mouse::CursorInputResource;
pub use self::episodes::run_scenario_with_archive;
pub use self::run::{run_scenario, FrameTimingStats, RunState};

use crate::enums::BotType;
use crate::rules::Rule;
use crate::scenario::{Scenario, ScenarioError};
use crate::{rules, sinks};
use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{Schedules, SingleThreadedExecutor};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Scenario resource
// ---------------------------------------------------------------------------

#[derive(Resource)]
struct ScenarioResource(Arc<Scenario>);

impl ScenarioResource {
    /// The SINGULAR bot, for the single-owner systems (chaos,
    /// scripted mouse, scripted motion). Validation guarantees a
    /// scenario reaching the driver has at least one effective bot
    /// (lint rule 4), and every chaos/mouse-armed bot is singular
    /// in v1 (lint rules 6/7 reject multi-bot chaos and multi-bot
    /// mouse inputs) — so the `expect` is unreachable-unless-buggy,
    /// and a loud panic is the honest failure mode over silently
    /// doing nothing. The multi-bot keyboard system does NOT use
    /// this: it iterates [`Scenario::effective_bots`].
    fn single_bot(&self) -> &crate::scenario::BotConfig {
        self.0.single_bot()
    }
}

/// Wrapper giving core's Bevy-free Violations Resource status in this crate.
#[derive(Resource, Default)]
pub struct RunViolations(pub crate::state::Violations);

/// Wrapper giving core's Bevy-free ChoiceStream Resource status.
#[derive(Resource)]
pub struct RunChoices(pub(crate) crate::choice::ChoiceStream);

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
fn is_chaos_bot(scenario: Option<Res<ScenarioResource>>) -> bool {
    // Fleet-aware (memo §3.2): the run condition answers for ANY
    // effective bot — though in v1 a chaos bot can only be the
    // singular one (lint rule 6), so the singular read is
    // equivalent; the fleet form is the forward-honest one.
    scenario.is_some_and(|s| {
        s.0.effective_bots()
            .any(|bot| bot.bot_type == BotType::Chaos)
    })
}

fn is_synthetic_keyboard_bot(scenario: Option<Res<ScenarioResource>>) -> bool {
    // Fleet-aware: ANY synthetic_keyboard effective bot schedules
    // the keyboard system. In v1 that means the singular bot, or
    // every entry of a bots-list fleet (rule 6 restricts entries
    // to synthetic_keyboard).
    scenario.is_some_and(|s| {
        s.0.effective_bots()
            .any(|bot| bot.bot_type == BotType::SyntheticKeyboard)
    })
}

/// Public re-export of the child-side informational classifier for
/// the parent-side sweep gate: the gate must replicate WHICH
/// violations the child treated as gating (contextual: escalated
/// `log_warn`/`progress_surface_empty`), not just which are
/// fingerprintable. Sharing one function is the no-drift guarantee.
pub fn is_progress_informational_public(
    rule: &str,
    strict_warnings: bool,
    require_surface: bool,
) -> bool {
    is_progress_informational(rule, strict_warnings, require_surface)
}

/// Whether a rule is informational (non-gating). When the scenario sets
/// `strict_warnings`, log warnings, progress_surface_empty and
/// stalled_progress_advisory escalate to gating failures
/// (strict_warnings is the generic "everything you report, I mean it"
/// knob).
fn is_informational(rule: &str, strict_warnings: bool) -> bool {
    if strict_warnings
        && (rule == "log_warn"
            || rule == "progress_surface_empty"
            || rule == "stalled_progress_advisory"
            || rule == "frozen_world_idle")
    {
        return false;
    }
    // Delegate to the registry-derived classification so the two cannot
    // drift (see Rule::is_informational for the member list).
    Rule::from_name(rule).is_some_and(rules::Rule::is_informational)
}

/// Whether a rule stays non-gating when BOTH escalation knobs are
/// considered: `strict_warnings` (generic) and
/// `liveness.progress.require_surface` (progress-specific — set when
/// the scenario's purpose requires a verifiable progress surface).
fn is_progress_informational(rule: &str, strict_warnings: bool, require_surface: bool) -> bool {
    if require_surface && rule == "progress_surface_empty" {
        return false;
    }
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
                 ButtonInput (no just_pressed/pressed the frame after; \
                 kind/key per-frame in input_trace). Classic causes: a \
                 missing or doubled InputPlugin, or game code clearing \
                 the channel",
                hits.len(),
                code
            ),
            last_detail: format!("{} undelivered press(es) of '{}'", hits.len(), code),
            meta: None,
            issue: None,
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
            issue: None,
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
                issue: None,
            });
        }
    }
}
