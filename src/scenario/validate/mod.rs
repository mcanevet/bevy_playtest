use super::*;

// Load-time validation (reject, never run)
// ---------------------------------------------------------------------------

mod bots;
mod checks;
mod ensure;
use ensure::validate_ensure;
mod inputs;
pub use inputs::*;
mod invariants;
use invariants::check_invariants;

use checks::*;
mod progress;
use progress::validate_progress_config;
mod captures;
use captures::{validate_captures, validate_explore_captures};
mod timing;
use bots::check_bot_set_grammar;
mod oracles;
use oracles::check_oracles;
mod settle;
use settle::validate_settle;
pub(crate) use timing::seconds_to_ticks_ceil;
use timing::{check_total_ticks, validate_timing_and_liveness};

/// Errors rejecting a scenario before/at run start. Structured so callers
/// can match on the category instead of parsing strings.
#[derive(Debug, Clone, PartialEq)]
pub enum ScenarioError {
    /// The scenario JSON is structurally invalid (bad field combos).
    Rejected(String),
    /// The scenario references a bot type not implemented in this version.
    NotImplemented(String),
}

impl std::fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(msg) => write!(f, "scenario rejected: {msg}"),
            Self::NotImplemented(msg) => write!(f, "not implemented: {msg}"),
        }
    }
}

impl std::error::Error for ScenarioError {}

pub(super) fn check_scheduled_input_frame(
    label: &str,
    prefix: &str,
    frame: u64,
    total_ticks: u64,
    errors: &mut Vec<ScenarioError>,
) {
    if frame >= total_ticks {
        errors.push(ScenarioError::Rejected(format!(
            "{prefix}{label} at frame {frame}: entry starts at/past the \
             run end ({total_ticks} ticks) — it would fire on no frame \
             (a silent no-op)"
        )));
    }
}

pub(super) fn check_hold_release_arithmetic(
    label: &str,
    prefix: &str,
    frame: u64,
    hold_frames: u64,
    errors: &mut Vec<ScenarioError>,
) {
    let hold = hold_frames.max(1);
    if frame.checked_add(hold).is_none() {
        errors.push(ScenarioError::Rejected(format!(
            "{prefix}{label} at frame {frame}: release frame overflows \
             u64 (frame {frame} + hold_frames {hold}) — release arithmetic \
             must not wrap"
        )));
    }
}

/// the aggregate-all-errors form the lint mode (`BEVY_PLAYTEST_LINT`)
/// needs: one pass shows the author every rejection at once instead of
/// one error per full run.
///
/// Adds NOTHING to the accepted/rejected boundary: it walks exactly
/// the checks of [`validate_scenario`], in the same order — a scenario
/// is accepted by `validate_scenario` iff this list is empty. Lint
/// only front-loads identical findings. Errors are `ScenarioError`s
/// (structured, same taxonomy as a normal run's rejection), each
/// already naming its invariant where the underlying check does.
pub fn lint_scenario(scenario: &Scenario) -> Vec<ScenarioError> {
    let mut errors = Vec::new();
    if scenario.verify_replay {
        errors.push(ScenarioError::Rejected(
            "verify_replay has been withdrawn: two-pass replay certification \
             could report a verified run without comparing inputs or \
             verdicts. See docs/how-to/how-to-prove-a-scenario-is-deterministic.md; \
             record_digest: true remains available as an observation."
                .to_string(),
        ));
    }
    validate_timing_and_liveness(scenario, &mut errors);
    validate_journey_completion(scenario, &mut errors);
    validate_settle(scenario, &mut errors);
    validate_progress_config(&scenario.liveness.progress, scenario, &mut errors);
    validate_captures(scenario, &mut errors);
    validate_explore_captures(scenario, &mut errors);
    validate_ensure(scenario, &mut errors);
    check_oracles(scenario, &mut errors);
    let total_ticks = check_total_ticks(scenario, &mut errors);
    // Path safety: scenario.name may be embedded into report file names.
    // Reject anything outside [A-Za-z0-9_-] so path traversal cannot
    // write outside the report directory.
    if let Some(name) = &scenario.name {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            errors.push(ScenarioError::Rejected(format!(
                "scenario.name '{name}' is invalid: names may only contain \
                 [A-Za-z0-9_-] and must be non-empty",
            )));
        }
    }
    check_bot_set_grammar(scenario, &mut errors);
    check_bots(scenario, total_ticks, &mut errors);
    check_inputs(scenario, total_ticks, &mut errors);

    check_invariants(scenario, &mut errors);
    errors
}

fn validate_journey_completion(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if scenario.end_when_all_witnessed {
        for inv in &scenario.invariants {
            if !matches!(
                inv.rule,
                crate::enums::InvariantRule::ResourceCheck
                    | crate::enums::InvariantRule::ComponentCheck
            ) {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': end_when_all_witnessed supports only \
                     resource_check/component_check invariants ({} cannot be \
                     witnessed for early completion)",
                    inv.name, inv.rule
                )));
            }
        }
    }
    if let Some(window) = scenario.observation_window_s {
        if !window.is_finite() || window < 0.0 {
            errors.push(ScenarioError::Rejected(format!(
                "observation_window_s must be a finite number >= 0 (got {window})"
            )));
        }
        if !scenario.end_when_all_witnessed {
            errors.push(ScenarioError::Rejected(
                "observation_window_s requires end_when_all_witnessed: true".into(),
            ));
        } else if window > scenario.duration_s {
            errors.push(ScenarioError::Rejected(format!(
                "observation_window_s ({window}) exceeds the run duration ({}) — \
                 the window can never elapse",
                scenario.duration_s
            )));
        }
    }
}

/// Validate a scenario. Rejects (never silently degrades) on:
/// - bad tps/duration/liveness values
/// - compute-DoS caps
/// - Time\<Virtual\> max_delta clamp violations
/// - path-traversal in scenario names
/// - unimplemented bot types
/// - duplicate invariant names
/// - inconsistent invariant bounds/time windows
///
/// First-error-only form of [`lint_scenario`]: the FIRST error the
/// walker finds, as a `Result`. Both walk the same checks in the same
/// order, so a normal run's rejection reason and a lint run's first
/// finding are always the same error.
pub fn validate_scenario(scenario: &Scenario) -> Result<(), ScenarioError> {
    match lint_scenario(scenario).into_iter().next() {
        Some(err) => Err(err),
        // Post-lint steering compilation: the lints guarantee the
        // compile preconditions (exactly-one-of, no raw/steering
        // mix, sane sensitivities/geometries), so compiling a
        // scratch COPY here proves the compile succeeds at
        // load-time semantics without mutating the caller's
        // scenario (run_scenario compiles its own clone for
        // driving; the battery's lint/validate surfaces use this
        // copy for the same load-time contract).
        None => {
            let mut scratch = scenario.clone();
            // Steering compilation touches the SINGULAR bot's
            // mouse_motion only (rule 7: multi-bot entries carry
            // no mouse inputs, so the precondition holds trivially
            // for them — nothing to compile).
            if let Some(bot) = scratch.bot.as_mut() {
                crate::motion_compile::compile_into_deltas(&mut bot.mouse_motion)
            } else {
                Ok(())
            }
        }
    }
}
