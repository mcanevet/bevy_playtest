use super::*;

// Load-time validation (reject, never run)
// ---------------------------------------------------------------------------

mod bots;
mod checks;
mod inputs;
pub use inputs::*;
mod invariants;
use invariants::check_invariants;

use checks::*;
mod progress;
use progress::validate_progress_config;
mod captures;
use captures::validate_captures;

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
    if scenario.tps < 1 {
        errors.push(ScenarioError::Rejected("tps must be >= 1".into()));
    }
    if !scenario.duration_s.is_finite() || scenario.duration_s <= 0.0 {
        errors.push(ScenarioError::Rejected(
            "duration_s must be finite and > 0".into(),
        ));
    }
    // Compute-DoS caps: a hostile scenario with huge tps/duration could
    // otherwise hang the harness or exhaust memory.
    const MAX_TPS: u32 = 1_000;
    const MAX_DURATION_S: f32 = 3_600.0;
    const MAX_TOTAL_TICKS: u64 = 10_000_000;
    if scenario.tps > MAX_TPS {
        errors.push(ScenarioError::Rejected(format!(
            "tps {} exceeds the maximum of {MAX_TPS}",
            scenario.tps
        )));
    }
    // Time<Virtual> clamps incoming deltas to max_delta (250ms default) —
    // a manual frame duration above that silently distorts dt. Reject.
    if scenario.simulated_time && 1.0 / scenario.tps as f64 > 0.250 {
        errors.push(ScenarioError::Rejected(format!(
            "simulated_time frame duration {:.3}s (tps {}) exceeds the \
             Time<Virtual> max_delta clamp (0.250s) — dt would be silently \
             distorted; raise tps above 4",
            1.0 / scenario.tps as f64,
            scenario.tps
        )));
    }
    if scenario.duration_s > MAX_DURATION_S {
        errors.push(ScenarioError::Rejected(format!(
            "duration_s {} exceeds the maximum of {MAX_DURATION_S}",
            scenario.duration_s
        )));
    }
    // Reject NaN/negative liveness timeouts — they silently disable
    // frozen_world detection (timeout_frames 0).
    if !scenario.liveness.timeout_s.is_finite() || scenario.liveness.timeout_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s must be finite and > 0, got {}",
            scenario.liveness.timeout_s
        )));
    }
    // A timeout SMALLER than one frame gives timeout_frames 0 (cast
    // truncates) — frozen_world silently disabled. Reject up front.
    if (scenario.liveness.timeout_s * scenario.tps as f32) as u64 == 0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s {} is shorter than one frame at tps {} \
             (frozen-world detection would be silently disabled)",
            scenario.liveness.timeout_s, scenario.tps
        )));
    }
    // The liveness mode knob is not implemented: "off" must reject
    // loudly instead of silently behaving like real_time.
    if scenario.liveness.mode == LivenessMode::Off {
        errors.push(ScenarioError::NotImplemented(
            "liveness.mode 'off' is not implemented — the liveness oracle \
             always runs; widen timeout_s to accommodate quiet phases"
                .into(),
        ));
    }
    validate_progress_config(&scenario.liveness.progress, scenario, &mut errors);
    validate_captures(scenario, &mut errors);
    // Typed-oracle selection is not implemented. `Some(vec![])` is as
    // much a selection as a populated list (and reads as "none" to a
    // human author) — any non-None value must reject loudly.
    if scenario.oracles.is_some() {
        errors.push(ScenarioError::NotImplemented(
            "oracles selection is not implemented — all registered \
             oracles always run; omit the oracles field"
                .into(),
        ));
    }
    let total_ticks = (scenario.duration_s * scenario.tps as f32).ceil() as u64;
    if total_ticks > MAX_TOTAL_TICKS {
        errors.push(ScenarioError::Rejected(format!(
            "total ticks ({total_ticks}) exceed the maximum of {MAX_TOTAL_TICKS} \
             (duration_s {} x tps {})",
            scenario.duration_s, scenario.tps
        )));
    }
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
    // Bot-set grammar (the multi-bot surface, memo §3.1 rules
    // 1-7). Hoisted BEFORE every per-bot lint: the structural
    // rules are bot-count-independent, and the per-bot loop
    // below must run on the VALIDATED effective set (a both-present
    // scenario would otherwise lint the singular bot while the
    // multi-bot half rode along silently).
    // Rule 2: `bot` XOR `bots`, never both. (Rule 1 — `bot` alone
    // — is the existing battery, byte-identical.)
    if scenario.bot.is_some() && !scenario.bots.is_empty() {
        errors.push(ScenarioError::Rejected(
            "scenario declares both 'bot' and a non-empty 'bots' — \
             they are mutually exclusive; move the bots into 'bots' \
             and drop 'bot' (the singular field is deprecated)"
                .into(),
        ));
    }
    // Rules 4+5: neither present (an EMPTY `bots` counts as
    // absent — OQ-2, generator-friendliness). The typo case (a
    // `bots:` array with nothing in it and no `bot`) lands here
    // with a message naming both fields.
    if scenario.bot.is_none() && scenario.bots.is_empty() {
        errors.push(ScenarioError::Rejected(
            "scenario must declare a bot or a non-empty bots list — \
             neither 'bot' nor 'bots' carries a player"
                .into(),
        ));
    }
    // Rules 6+7: v1 multi-bot restrictions, per-entry and LOUD.
    // A non-synthetic_keyboard entry or a mouse-armed entry would
    // otherwise be a silent single-owner artifact — the scripted
    // mouse systems read ONE owner's list today. Names the entry
    // INDEX so fleet logs and lint mode point at the offender.
    if !scenario.bots.is_empty() {
        for (i, bot) in scenario.bots.iter().enumerate() {
            if bot.bot_type != BotType::SyntheticKeyboard {
                errors.push(ScenarioError::Rejected(format!(
                    "bots entry {i} is a {} bot — multi-bot scenarios \
                     accept synthetic_keyboard entries only in v1 \
                     (one scripted keyboard per player)",
                    bot.bot_type
                )));
            }
            if !bot.mouse_clicks.is_empty()
                || !bot.mouse_motion.is_empty()
                || !bot.mouse_scrolls.is_empty()
                || !bot.gamepad_connects.is_empty()
                || !bot.gamepad_buttons.is_empty()
                || !bot.gamepad_axes.is_empty()
            {
                errors.push(ScenarioError::Rejected(format!(
                    "bots entry {i} declares mouse_clicks, mouse_motion, \
                     mouse_scrolls or gamepad inputs — multi-bot scenarios \
                     drive keyboards only in v1 (remove the mouse/gamepad \
                     inputs or move them to a single-bot scenario)",
                )));
            }
        }
    }
    check_bots(scenario, &mut errors);
    check_inputs(scenario, total_ticks, &mut errors);

    check_invariants(scenario, &mut errors);
    errors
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
