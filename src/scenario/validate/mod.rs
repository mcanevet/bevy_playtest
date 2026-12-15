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

/// Collect every liveness.progress configuration error, in check
/// order (the aggregate-all form the lint walker needs). Same checks,
/// same order as the previous first-error form — only the
/// aggregation differs, and the default-config / mode-off exemptions
/// behave identically (early `return`).
fn validate_progress_config(
    progress: &ProgressConfig,
    scenario: &Scenario,
    errors: &mut Vec<ScenarioError>,
) {
    if progress.mode == ProgressMode::Off {
        return; // Oracle disabled: nothing further to check.
    }
    if progress.mode == ProgressMode::Markers && progress.markers.is_empty() {
        errors.push(ScenarioError::Rejected(
            "liveness.progress.mode 'markers' requires a non-empty markers \
             list — without markers the oracle would watch nothing and \
             silently pass everything"
                .into(),
        ));
    }
    if !progress.window_s.is_finite() || progress.window_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.window_s must be finite and > 0, got {}",
            progress.window_s
        )));
    }
    if !progress.sample_s.is_finite() || progress.sample_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.sample_s must be finite and > 0, got {}",
            progress.sample_s
        )));
    }
    // Blank entries are typos in intent — indistinguishable from a
    // mistyped name, which fails loudly at resolution. Dropping them
    // silently would hide a broken config behind partial coverage.
    for entry in progress.markers.iter().chain(progress.exclude.iter()) {
        if entry.trim().is_empty() {
            errors.push(ScenarioError::Rejected(
                "liveness.progress.markers/exclude entries must not be \
                 blank — a blank entry is indistinguishable from a \
                 typo, and silently dropping it hides a broken config"
                    .into(),
            ));
        }
    }
    // Timing-coupled validation applies only to AUTHORED timings.
    // Like the whole-config exemption it replaces, this protects the
    // DEFAULT config that rides along every scenario — including short
    // smoke runs where progress is not the point — but keyed on the
    // timing fields alone, so toggling a NON-timing field (e.g.
    // `require_surface`) does not suddenly drag grid validation onto
    // timings the author never wrote. Structural equality is the
    // doctrine: a config whose window_s/sample_s equal the defaults
    // behaves exactly like an untouched one.
    if progress.window_s == default_progress_window()
        && progress.sample_s == default_progress_sample()
    {
        return;
    }
    if progress.window_s >= scenario.duration_s {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.window_s {} must be shorter than the \
             scenario duration_s {} — otherwise fewer than one window \
             ever completes and the oracle can never fire",
            progress.window_s, scenario.duration_s
        )));
    }
    let frame_s = 1.0 / scenario.tps as f32;
    if progress.sample_s < frame_s {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.sample_s {} is shorter than one frame at \
             tps {} ({:.6}s) — sub-frame sampling collapses to repeated \
             identical samples; raise sample_s to at least one frame",
            progress.sample_s, scenario.tps, frame_s
        )));
    }
    if progress.sample_s >= progress.window_s {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.sample_s {} must be shorter than \
             window_s {} — otherwise fewer than two samples fall in a \
             window and the change-detection degenerates",
            progress.sample_s, progress.window_s
        )));
    }
    // Sampling-grid coherence (authored configs only; the default
    // config early-returns above and is re-quantized coherently by the
    // recorder instead). The oracle samples every
    // round(sample_s·tps) frames and tiles windows of a WHOLE number
    // of those intervals; periods off that grid leave windows no
    // sample lands on the boundary of, and verdicts miscover the
    // observed time. Reject at authoring time, with the derived frame
    // numbers named, rather than silently re-rounding.
    let sample_product = progress.sample_s * scenario.tps as f32;
    let sample_frames = sample_product.round();
    if (sample_product - sample_frames).abs() > 1e-3 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.sample_s {} must be exactly a whole \
             number of frames at tps {}: sample_s·tps = {} — pick a \
             sample_s that is a whole frame count ({} frames, i.e. \
             sample_s {} at this tps)",
            progress.sample_s,
            scenario.tps,
            sample_product,
            sample_frames as u64,
            sample_frames as u64 as f32 / scenario.tps as f32
        )));
    }
    let sample_frames = sample_frames.max(1.0) as u64;
    let window_product = progress.window_s * scenario.tps as f32;
    let window_frames = (window_product / sample_frames as f32).round();
    if (window_product / sample_frames as f32 - window_frames).abs() > 1e-3 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.progress.window_s {} must be a whole number of \
             sample intervals at tps {}: got sample_frames {}, authored \
             window_s·tps = {} frames — the nearest coherent window is \
             {} frames ({} intervals), not the authored value — pick a \
             window_s equal to a whole multiple of sample_s",
            progress.window_s,
            scenario.tps,
            sample_frames,
            window_product,
            window_frames as u64 * sample_frames,
            window_frames as u64
        )));
    }
}

/// Validate the authored `captures` list (the walkthrough grammar).
/// Every rejection is a load-time honesty finding — the doctrine
/// throughout the harness: a malformed capture must never
/// silently never-fire and leave a missing PNG the author
/// discovers only in the output directory.
///
/// Checks (ballot-ratified shapes):
/// 1. EXACTLY ONE trigger form per capture (frame, on_event,
///    on_transition) — missing or multiple both reject, naming the
///    tag.
/// 2. Tag discipline: non-blank, path-safe (filename stem), and
///    globally unique within the scenario (PNGs are tag-named —
///    duplicates would clobber each other).
/// 3. Frame-budget discipline (frame triggers only, since event/
///    transition triggers fire whenever the game does the thing):
///    frame + settle_frames must land inside the total tick budget
///    (duration_s * tps, same computation as the run-length caps),
///    or the capture can never fire.
/// 4. Same-frame collision: two frame-triggered captures settling
///    on the SAME effective frame serialize on the one-dispatch-
///    per-frame wire (the upstream duplicate-target drop, quirk A);
///    reject the collision at load, not as a mid-run warning.
fn validate_captures(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if scenario.captures.is_empty() {
        return; // Opt-in grammar: nothing authored, nothing to check.
    }
    // D6a load-rejection: a build without the `screen`
    // feature has no capture engine — authored captures could only
    // parse and never fire, surfacing as missing PNGs long after the
    // fact. Reject LOUDLY at load instead (never silence).
    // The return skips the feature-gated block below; clippy sees it
    // as the last statement only when that block is compiled out.
    #[cfg(not(feature = "screen"))]
    #[allow(clippy::needless_return)]
    {
        errors.push(ScenarioError::Rejected(format!(
            "scenario authors {} capture(s), but this bevy_playtest \
                 build lacks the `screen` feature: the \
                 capture engine is compiled out and the captures \
                 could never fire (they would silently vanish; add \
                 the feature or remove the captures)",
            scenario.captures.len()
        )));
        return;
    }
    #[cfg(feature = "screen")]
    {
        // Total tick budget, mirroring the run-length cap's arithmetic.
        let total_ticks = (scenario.duration_s * scenario.tps as f32).ceil() as u64;
        let mut seen_tags: std::collections::HashSet<&str> = std::collections::HashSet::new();
        // Effective (settled) frame per capture, for collision checks
        // (frame triggers only — event/transition captures fire when
        // they fire; colliding with a frame capture is runtime
        // serialization's business, handled by the one-in-flight
        // discipline, and does not lose a capture).
        let mut settled_frames: std::collections::HashSet<u64> = std::collections::HashSet::new();
        for cap in &scenario.captures {
            // on_event grammar: this layer checks SHAPE only (the
            // exactly-one-trigger rule below). The short-name
            // RESOLUTION runs at run START (the driver, before the
            // first tick): it needs the World (registered channels),
            // and run-start is still "load time" from the author's
            // perspective — the run never ticks, they get the
            // structured rejection naming the typo'd name or the
            // masked-build condition.
            if cap.on_event.is_some() {
                let name = cap.on_event.as_deref().unwrap_or("").trim();
                if name.is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' uses on_event with a blank name — \
                         name the message type by its final path segment",
                        cap.tag
                    )));
                }
            }
            // 1. Exactly-one trigger form.
            let forms = [
                cap.frame.is_some(),
                cap.on_event.is_some(),
                cap.on_transition.is_some(),
            ]
            .iter()
            .filter(|b| **b)
            .count();
            if forms == 0 {
                errors.push(ScenarioError::Rejected(format!(
                    "capture '{}' declares no trigger — exactly one of frame, \
                 on_event, or on_transition is required",
                    cap.tag
                )));
            } else if forms > 1 {
                errors.push(ScenarioError::Rejected(format!(
                    "capture '{}' declares multiple triggers — exactly one of \
                 frame, on_event, or on_transition is required",
                    cap.tag
                )));
            }
            // 2. Tag discipline.
            let tag = cap.tag.trim();
            if tag.is_empty() {
                errors.push(ScenarioError::Rejected(
                    "capture tags must not be blank — a blank tag is a \
                 filename collision waiting to happen and a typo in \
                 intent, indistinguishable from a mistake"
                        .into(),
                ));
            } else if tag.chars().any(|c| {
                c.is_whitespace()
                    || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            }) {
                errors.push(ScenarioError::Rejected(format!(
                    "capture tag '{}' contains filename-unsafe characters \
                 (whitespace, separators, or reserved punctuation) — tags \
                 are PNG filename stems",
                    cap.tag
                )));
            }
            if !seen_tags.insert(cap.tag.as_str()) {
                errors.push(ScenarioError::Rejected(format!(
                    "duplicate capture tag '{}' — tags must be unique within a \
                 scenario; tag-named PNG files would overwrite each other",
                    cap.tag
                )));
            }
            // 3. Frame-budget discipline (frame triggers).
            if let Some(frame) = cap.frame {
                let settle = cap.settle_frames.unwrap_or(0);
                let effective = frame.saturating_add(settle);
                if effective >= total_ticks {
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' settles at frame {} (frame {frame} + \
                     settle {settle}), past the run's total tick budget \
                     {total_ticks} (duration_s {} x tps {}) — it can never \
                     fire; author it earlier or extend duration_s",
                        cap.tag, effective, scenario.duration_s, scenario.tps
                    )));
                } else if !settled_frames.insert(effective) {
                    // 4. Same-frame collision.
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' collides on settled frame {effective} with an \
                     earlier capture — two frame captures landing on the same \
                     frame cannot both dispatch (one screenshot request per \
                     render frame — the upstream duplicate-target drop); use \
                     distinct frames or tags",
                        cap.tag
                    )));
                }
            }
        }
    } // cfg(scenario-captures)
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
