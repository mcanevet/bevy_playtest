//! ddmin failure minimizer: shrink a failing run's recorded input
//! stream to the minimal subsequence that still reproduces the SAME
//! failure, and emit it as a ready-to-save regression scenario in
//! the synthetic_keyboard bot format.
//!
//! Adapted to this harness's typed recording substrate: where a
//! string action-log parser must re-derive intent from text, our
//! reports already carry typed [`Choice`] draws — key draws resolve
//! to canonical key names in `label` — so the encoder maps straight
//! to the existing synthetic_keyboard `key_presses` channel; no new
//! bot type is needed.
//!
//! Honesty is the design center:
//! - the FULL input stream must reproduce the failure signature
//!   before any shrinking, else [`MinimizeError::NotReproducible`]
//!   (the failure depends on something outside the recorded
//!   stream: wall clock, process-global state, unseeded RNG) —
//!   never a bogus "minimal" sequence;
//! - a scenario error during probing propagates as
//!   [`MinimizeError::Scenario`], distinct from a clean pass (a
//!   broken candidate tells us nothing about the signature);
//! - exhausting the replay budget returns the best-so-far
//!   minimization together with the number of replays actually
//!   run, never a claim of minimality it didn't achieve;
//! - mouse draws cannot be replayed from the report (resolved
//!   cursor positions index draw-time lists the report does not
//!   contain) and are counted in
//!   [`MinimizeOutcome::dropped_inputs`] — a mouse-dependent
//!   failure therefore surfaces as `NotReproducible` with the drop
//!   disclosed, not a wrong-looking green shrink.
//!
//! The probe loop rebuilds the `App` per replay (the caller supplies
//! the builder), so `run_scenario`'s exclusivity holds naturally and
//! minimization is sequential by design.

// Ported reference: Zeller's ddmin (Zeller & Hildebrandt, 2002).
// Budget discipline matters because a hostile/flaky
// reproduce predicate (alternating booleans) drives worst-case
// O(n²) replays, so every probe call decrements the budget and
// exhaustion freezes the current best.

// Narrow-crate import discipline (the in-process tier deliberately
// avoids the umbrella `bevy` dep — see driver.rs): the minimizer
// rebuilds bare `App`s, never game plugins, so `bevy_app` suffices
// and `--no-default-features --features in-process` stays clean.
use bevy_app::App;

use crate::choice::{Choice, ChoiceKind};
use crate::driver::run_scenario;
use crate::enums::PlaytestStatus;
use crate::input::action::{compile, Action, Op};
use crate::scenario::{
    GamepadAxisInput, GamepadButtonInput, GamepadConnectInput, KeyPressInput, MotionInput,
    MouseClickInput, Scenario, ScenarioError, ScrollInput,
};
use crate::state::{ActionEntry, PlaytestReport};

/// Default replay budget: a generous ceiling for
/// typical logs. Probe cost is dominated by `App` construction plus
/// the scenario duration, so interactive users should pass tighter
/// budgets via [`minimize_failure_with_budget`].
pub const DEFAULT_MAX_REPLAYS: usize = 10_000;

// ---------------------------------------------------------------------------
// Failure signature
// ---------------------------------------------------------------------------

/// What "still failing" means during shrinking. Matching the
/// ORIGINAL failure (not just any failure) prevents slippage to a
/// different bug.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FailureSignature {
    /// The run crashed.
    Crash,
    /// A violation with this rule is present. `target`: `Some` when
    /// the original finding named a target; `None` is a wildcard
    /// (any target for that rule) — an empty target string in the
    /// original report becomes the wildcard, because shrinking
    /// legitimately shifts WHICH entity first trips a rule.
    Violation {
        rule: String,
        target: Option<String>,
    },
}

impl FailureSignature {
    /// The primary failure of a report: `Crash` if it crashed, else
    /// the earliest violation (`violations` is sorted by
    /// `first_frame`).
    pub fn of(report: &PlaytestReport) -> Option<Self> {
        if report.status == PlaytestStatus::Crash {
            return Some(Self::Crash);
        }
        report.violations.first().map(|v| Self::Violation {
            rule: v.rule.name().to_string(),
            target: if v.target.is_empty() {
                None
            } else {
                Some(v.target.clone())
            },
        })
    }

    /// Does this report exhibit the same failure?
    pub fn matches(&self, report: &PlaytestReport) -> bool {
        match self {
            Self::Crash => report.status == PlaytestStatus::Crash,
            Self::Violation { rule, target } => report.violations.iter().any(|v| {
                v.rule == *rule
                    && match target {
                        Some(t) => v.target == *t,
                        None => true,
                    }
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// ddmin core (pure: no harness coupling)
// ---------------------------------------------------------------------------

/// Minimize an input sequence that reproduces a failure.
/// `reproduce` receives candidate subsequences. Returns the
/// smallest found subsequence (per ddmin granularity refinement plus
/// a final 1-minimality pass) that still reproduces.
pub fn ddmin_minimize<T: Clone>(actions: &[T], reproduce: impl FnMut(&[T]) -> bool) -> Vec<T> {
    ddmin_minimize_with_budget(actions, reproduce, DEFAULT_MAX_REPLAYS)
}

/// Budgeted ddmin: at most `max_replays` calls to `reproduce`.
/// Exhausting the budget returns the best-so-far minimization — the
/// honest answer when a hostile predicate would otherwise drive
/// worst-case O(n²) replays.
pub fn ddmin_minimize_with_budget<T: Clone>(
    actions: &[T],
    mut reproduce: impl FnMut(&[T]) -> bool,
    max_replays: usize,
) -> Vec<T> {
    let mut budget = max_replays;
    let mut call = |c: &[T]| -> bool {
        if budget == 0 {
            // Budget exhausted: treat as non-reproducing, freezing
            // the best-so-far. (Whether the frozen result claims
            // minimality is the CALLER's disclosure job — see
            // MinimizeOutcome.replays_run.)
            return false;
        }
        budget -= 1;
        reproduce(c)
    };

    let mut cur: Vec<T> = actions.to_vec();
    if cur.is_empty() || !call(&cur) {
        return cur; // empty, or not reproducible at full length
    }
    let mut n = 2usize;
    while cur.len() > 1 {
        let chunk = (cur.len() as f64 / n as f64).ceil() as usize;
        let mut removed = false;
        let mut i = 0;
        while i < cur.len() {
            let end = (i + chunk).min(cur.len());
            let candidate: Vec<T> = cur
                .iter()
                .enumerate()
                .filter(|(j, _)| *j < i || *j >= end)
                .map(|(_, a)| a.clone())
                .collect();
            if call(&candidate) {
                cur = candidate;
                removed = true;
                // Removal worked: restart chunking from the shorter
                // sequence with finer granularity.
                break;
            }
            i += chunk;
        }
        if removed {
            n = (n - 1).max(2);
        } else {
            if n >= cur.len() {
                break; // 1-progress: fall to the single-pass below
            }
            n = (n * 2).min(cur.len());
        }
    }
    // Final 1-minimality pass: try removing each single remaining
    // input. ddmin's granularity loop already terminates here, but
    // the pass guarantees minimality wrt single removals.
    loop {
        let mut single_removed = false;
        for i in 0..cur.len() {
            let candidate: Vec<T> = cur
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, a)| a.clone())
                .collect();
            if call(&candidate) {
                cur = candidate;
                single_removed = true;
                break;
            }
        }
        if !single_removed {
            break;
        }
    }
    cur
}

// ---------------------------------------------------------------------------
// Recorded-input encoder (typed choices -> scripted key presses)
// ---------------------------------------------------------------------------

/// Encoded replay inputs: scripted synthetic_keyboard channels with
/// the holds the original run DELIVERED.
#[derive(Clone, Debug, Default)]
pub struct ReplayInputs {
    /// Key presses in frame order, the replay scenario's
    /// `key_presses` payload.
    pub key_presses: Vec<KeyPressInput>,
    /// Scripted mouse clicks (explorer action-log clicks carry their
    /// position, so they are replayable).
    pub mouse_clicks: Vec<MouseClickInput>,
    /// Scripted mouse motion deltas.
    pub mouse_motion: Vec<MotionInput>,
    /// Scripted scroll-wheel events.
    pub mouse_scrolls: Vec<ScrollInput>,
    /// Scripted gamepad connects.
    pub gamepad_connects: Vec<GamepadConnectInput>,
    /// Scripted gamepad button presses.
    pub gamepad_buttons: Vec<GamepadButtonInput>,
    /// Scripted gamepad axis writes.
    pub gamepad_axes: Vec<GamepadAxisInput>,
    /// Inputs that could not be replayed: chaos mouse draws (their
    /// values index draw-time coordinate lists the report does not
    /// contain; mouse draws carry no label), stray hold draws /
    /// unlabeled draws, and explorer action-log entries the scenario
    /// schema cannot express faithfully (hover, drag paths, wait,
    /// text, rejected actions). Disclosed so an input-dependent
    /// failure surfaces as `NotReproducible` with the drop visible,
    /// never a silently wrong green shrink.
    pub dropped_inputs: usize,
}

impl ReplayInputs {
    /// Whether any replayable input is present.
    fn is_empty(&self) -> bool {
        self.key_presses.is_empty()
            && self.mouse_clicks.is_empty()
            && self.mouse_motion.is_empty()
            && self.mouse_scrolls.is_empty()
            && self.gamepad_connects.is_empty()
            && self.gamepad_buttons.is_empty()
            && self.gamepad_axes.is_empty()
    }
}

/// One replayable action in the ddmin sequence: a channel-tagged
/// scripted input. Keeping a unified action list lets ddmin remove
/// any input from any channel while preserving relative frame order.
#[derive(Clone, Debug)]
enum ReplayAction {
    Key(KeyPressInput),
    Click(MouseClickInput),
    Motion(MotionInput),
    Scroll(ScrollInput),
    PadConnect(GamepadConnectInput),
    PadButton(GamepadButtonInput),
    /// One compiled pad-axis action: the value write plus its
    /// return-to-rest write, kept together so ddmin drops both or
    /// neither (an orphaned non-zero write leaves the axis deflected).
    PadAxis(Vec<GamepadAxisInput>),
}

impl ReplayAction {
    fn into_inputs(actions: &[ReplayAction]) -> ReplayInputs {
        let mut out = ReplayInputs::default();
        for action in actions {
            match action {
                ReplayAction::Key(k) => out.key_presses.push(k.clone()),
                ReplayAction::Click(c) => out.mouse_clicks.push(c.clone()),
                ReplayAction::Motion(m) => out.mouse_motion.push(m.clone()),
                ReplayAction::Scroll(s) => out.mouse_scrolls.push(s.clone()),
                ReplayAction::PadConnect(c) => out.gamepad_connects.push(c.clone()),
                ReplayAction::PadButton(b) => out.gamepad_buttons.push(b.clone()),
                ReplayAction::PadAxis(axes) => out.gamepad_axes.extend(axes.iter().cloned()),
            }
        }
        out
    }
}

/// Chaos hold delivery floor: every delivered hold is at least 2
/// frames so `ButtonInput` sees a full `Pressed` frame (the
/// driver's `CHAOS_HOLD_MIN_FRAMES` contract — holds below 2 can
/// cancel same-frame press+release and vanish from the game's
/// view). An absent hold draw encodes AT the floor, never the
/// serde default of 1: chaos never delivered below 2.
const HOLD_FLOOR: u64 = 2;

// ---------------------------------------------------------------------------
// Regression scenario reconstruction
// ---------------------------------------------------------------------------
/// Build a synthetic_keyboard replay scenario from encoded inputs,
/// preserving the original scenario's behavior-bearing fields.
/// Cloning wholesale (then swapping only the bot's actuation fields)
/// is deliberate: field-listing risks dropping a future
/// behavior-bearing addition.
pub fn replay_scenario(scenario: &Scenario, inputs: &[KeyPressInput], duration_s: f32) -> Scenario {
    let encoded = ReplayInputs {
        key_presses: inputs.to_vec(),
        ..ReplayInputs::default()
    };
    replay_scenario_with_inputs(scenario, &encoded, duration_s)
}

/// Build a replay scenario from encoded inputs across every scripted
/// channel (keys, clicks, motion, scroll, gamepad).
pub fn replay_scenario_with_inputs(
    scenario: &Scenario,
    inputs: &ReplayInputs,
    duration_s: f32,
) -> Scenario {
    let mut regression = scenario.clone();
    regression.duration_s = duration_s;
    // R2 (memo §6): single-bot regression reconstruction — the
    // input-minimizer operates on ONE stream of labeled inputs,
    // so the regression replay is the SINGULAR-bot form. A
    // multi-bot scenario reaching here means a caller bypassed
    // the `MultiBotNotSupported` rejection upstream; fail loudly
    // rather than reconstructing a silent single-bot forgery of
    // a co-op script (the ddmin surface REJECTS multi-bot with
    // its own error arm before ever calling here).
    let bot = regression
        .bot
        .as_mut()
        .expect("replay_scenario: multi-bot scenarios were rejected before reaching here (MinimizeError::MultiBotNotSupported)");
    bot.bot_type = crate::enums::BotType::SyntheticKeyboard;
    bot.key_presses = inputs.key_presses.clone();
    bot.mouse_clicks = inputs.mouse_clicks.clone();
    bot.mouse_motion = inputs.mouse_motion.clone();
    bot.mouse_scrolls = inputs.mouse_scrolls.clone();
    bot.gamepad_connects = inputs.gamepad_connects.clone();
    bot.gamepad_buttons = inputs.gamepad_buttons.clone();
    bot.gamepad_axes = inputs.gamepad_axes.clone();
    // A ddmin probe can drop the `pad_connect` entry while keeping a
    // pad button/axis (the original run connected the pad at some
    // earlier frame). The schema rejects pad inputs without an earlier
    // connect, which would abort the whole shrink as a Scenario error
    // — so synthesize the implied connect when absent.
    if bot.gamepad_buttons.is_empty() && bot.gamepad_axes.is_empty() {
        // No pad input needs a connect; leave any authored connects.
    } else {
        let earliest_pad_frame = bot
            .gamepad_buttons
            .iter()
            .map(|b| b.frame)
            .chain(bot.gamepad_axes.iter().map(|a| a.frame))
            .min()
            .unwrap_or(0);
        let has_earlier_connect = bot
            .gamepad_connects
            .iter()
            .any(|c| c.frame < earliest_pad_frame);
        if !has_earlier_connect {
            let connect_frame = earliest_pad_frame.saturating_sub(1);
            bot.gamepad_connects.push(GamepadConnectInput {
                frame: connect_frame,
                name: None,
                vendor_id: None,
                product_id: None,
            });
            bot.gamepad_connects.sort_by_key(|c| c.frame);
        }
    }
    bot.raw_surface = None;
    // Empty candidate: the zero-press minimum. Validation forbids an
    // empty scripted bot WITHOUT the passive opt-in (accidental-typo
    // guard), but an intentionally input-free regression is exactly
    // what "passive" MEANS — the observe-only contract. Marking it
    // keeps ddmin's empty-candidate probe VALID (a scenario error
    // there would abort a legitimate shrink: the input-INdependent
    // failure, whose true minimum is empty) and makes the
    // zero-press regression scenario honest: emits no inputs,
    // reports a first-frame violation.
    bot.passive = inputs.is_empty();
    regression
}

// ---------------------------------------------------------------------------
// Minimize orchestration
// ---------------------------------------------------------------------------

/// Errors from failure minimization.
#[derive(Debug)]
pub enum MinimizeError {
    /// The recording contains no replayable inputs (all mouse
    /// draws, or unlabeled key draws).
    NoReplayableInputs,
    /// `max_replays` was zero: even the honor check cannot run.
    /// Loud rather than returning an unverifiable "outcome".
    BudgetExhaustedBeforeHonorCheck,
    /// Replaying the full input stream does not reproduce the
    /// signature. The failure depends on something outside the
    /// recorded stream (wall clock, process-global state, unseeded
    /// RNG, or dropped mouse inputs).
    NotReproducible { signature: FailureSignature },
    /// The replay scenario itself failed to RUN (load/validation/
    /// setup). Distinct from a clean pass: a broken candidate tells
    /// us nothing about the signature.
    Scenario(ScenarioError),
    /// The scenario being minimized is MULTI-BOT (a `bots` fleet).
    /// v1 minimization operates on ONE labeled input stream; a
    /// co-op script (per-bot streams, possible same-key overlaps
    /// that make labels ambiguous) cannot be honestly collapsed
    /// to a single-bot replay. LOUD by design (R2, memo §6):
    /// never silently collapse a fleet into `bot` — the author
    /// must restate the minimized failure as a single-bot scenario.
    MultiBotNotSupported,
    /// An issue-DB env var (`BEVY_PLAYTEST_ISSUES_FILE` /
    /// `BEVY_PLAYTEST_UPDATE_ISSUES`) is active in this process.
    /// Minimize probes reproduce candidate scenarios and read their
    /// verdicts; under the gate a KNOWN finding's probe run would
    /// report Pass and the shrink predicate could be softened by
    /// author data instead of the failure itself. Today's signature
    /// arms are presence-based (safe by construction); this refusal
    /// exists so a FUTURE arm reading `status` cannot inherit the
    /// blind spot. Loud: the author unsets the vars and retries.
    IssuesGateActive,
}

impl std::fmt::Display for MinimizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReplayableInputs => {
                write!(f, "no replayable inputs in the recording")
            }
            Self::NotReproducible { .. } => write!(
                f,
                "the full input stream does not reproduce the failure — \
                 it depends on something outside the recording (wall \
                 clock, unseeded RNG, process-global state, or dropped \
                 mouse inputs)"
            ),
            Self::Scenario(e) => write!(f, "{e}"),
            Self::MultiBotNotSupported => write!(
                f,
                "multi-bot scenarios ('bots' fleets) are not minimizable in v1 — \
                 restate the minimized failure as a single-bot scenario"
            ),
            Self::IssuesGateActive => write!(
                f,
                "the issue-DB gate is active in this process \
                 (BEVY_PLAYTEST_ISSUES_FILE / BEVY_PLAYTEST_UPDATE_ISSUES); unset it — \
                 minimize probes must judge candidates on the failure alone, not on \
                 author-adjudicated issue data"
            ),
            Self::BudgetExhaustedBeforeHonorCheck => {
                write!(f, "max_replays is zero: even the honor check cannot run")
            }
        }
    }
}
impl std::error::Error for MinimizeError {}

/// Outcome of a failure-minimization session.
#[derive(Debug, Clone)]
pub struct MinimizeOutcome {
    /// The signature every probe was held to.
    pub signature: FailureSignature,
    /// Minimal subsequence of scripted key presses still
    /// reproducing the failure. May legitimately be EMPTY: the
    /// failure reproduces with no player input at all.
    pub minimal_inputs: Vec<KeyPressInput>,
    /// Ready-to-save regression scenario replaying the minimal
    /// input stream at the trimmed (or original) duration.
    pub regression_scenario: Scenario,
    /// Replay runs the minimization performed (budget honesty).
    pub replays_run: usize,
    /// Inputs the encoder dropped: chaos mouse draws (cursor
    /// positions index draw-time lists the report does not contain)
    /// and explorer action-log entries the scenario schema cannot
    /// express (hover, drag, wait, text, rejected actions). If the
    /// failure depended on one of them, the result surfaced as
    /// `NotReproducible` rather than a wrong-looking shrink.
    pub dropped_inputs: usize,
}

/// First frame at which the signature's failure occurs.
fn first_failure_frame(report: &PlaytestReport, sig: &FailureSignature) -> u64 {
    match sig {
        FailureSignature::Crash => report.frame_count,
        FailureSignature::Violation { rule, target } => report
            .violations
            .iter()
            .find(|v| {
                v.rule == *rule
                    && match target {
                        Some(t) => v.target == *t,
                        None => true,
                    }
            })
            .map(|v| v.first_frame)
            .unwrap_or(0),
    }
}

/// Shrink a failure found by a prior run, default budget.
pub fn minimize_failure(
    app_builder: impl Fn() -> App,
    scenario: &Scenario,
    report: &PlaytestReport,
    signature: Option<FailureSignature>,
) -> Result<MinimizeOutcome, MinimizeError> {
    minimize_failure_with_budget(
        app_builder,
        scenario,
        report,
        signature,
        DEFAULT_MAX_REPLAYS,
    )
}

/// Shrink a failure found by a prior run, explicit replay budget.
///
/// 1. Honor check: the FULL input stream must reproduce the
///    signature, else `Err(NotReproducible)` — never a bogus
///    "minimal" log.
/// 2. ddmin over the encoded key presses at the original duration.
///    A scenario error during probing aborts the whole
///    minimization (latched and propagated as
///    `MinimizeError::Scenario`).
/// 3. Duration trim: failure frame + 1s margin, if it still
///    reproduces; else the original duration (honest fallback).
pub fn minimize_failure_with_budget(
    app_builder: impl Fn() -> App,
    scenario: &Scenario,
    report: &PlaytestReport,
    signature: Option<FailureSignature>,
    max_replays: usize,
) -> Result<MinimizeOutcome, MinimizeError> {
    // R2 (memo §6): multi-bot scenarios are REJECTED loudly — the
    // input-minimizer operates on ONE stream of labeled inputs,
    // and a fleet's per-bot streams (with possible same-key
    // overlaps) cannot be honestly collapsed into a single-bot
    // replay. This is the gate; everything below assumes `bot`.
    if scenario.is_multi_bot() {
        return Err(MinimizeError::MultiBotNotSupported);
    }
    // Issue DB (issue-db memo): minimize probes are VERDICT-SENSITIVE
    // only through the failure signature, which matches on violation
    // PRESENCE (never suppressed by the gate) or Crash (never
    // softened) — so probes are safe by construction. Belt and
    // braces: a caller that exported the issues env vars into this
    // process would give KNOWN findings a softer probe verdict at
    // `sig.matches`... except no signature arm consults `status`.
    // Still refuse to run under the vars: a FUTURE signature arm
    // that reads `status` must not inherit this blind spot, and a
    // crash-probe that mints nothing keeps this cheap. The refusal
    // is loud, not silent (MinimizeError::IssuesGateActive).
    if std::env::var_os(crate::issues::ENV_ISSUES_FILE).is_some()
        || std::env::var_os(crate::issues::ENV_UPDATE_ISSUES).is_some()
    {
        return Err(MinimizeError::IssuesGateActive);
    }
    let sig = signature.or_else(|| FailureSignature::of(report)).ok_or(
        MinimizeError::NotReproducible {
            signature: FailureSignature::Crash,
        },
    )?;

    // Chaos runs record typed draws in `choices`; explorer runs emit
    // no choices and record their delivered actions in `action_log`.
    // The choices path stays first (passive chaos / mouse-only chaos
    // keep their existing encoding and disclosure); when `choices` is
    // empty, fall back to replaying the explorer action log.
    let (actions, dropped_inputs) = if !report.choices.is_empty() {
        let encoded = encode_choices(report.choices.as_slice());
        (actions_from_inputs(encoded.clone()), encoded.dropped_inputs)
    } else {
        encode_action_log(&report.action_log)
    };
    if actions.is_empty() {
        return Err(MinimizeError::NoReplayableInputs);
    }

    let replays = std::cell::Cell::new(0usize);
    // Remaining replay allowance: shared by the honor check, the
    // ddmin loop, AND the duration-trim probe, so `replays_run`
    // bounds EVERY replay the minimizer performs. Charging them
    // from one pool means `max_replays` bounds the whole call,
    // not a per-phase quota. An exhausted budget treats a probe as
    // non-reproducing (keeps best-so-far; never inflates the
    // minimal set) and the trim falls back to the original
    // duration, which the honor check already proved reproduces.
    let budget = std::cell::Cell::new(max_replays);
    // Ok(true) = reproduced, Ok(false) = clean run, Err = the replay
    // scenario itself failed to RUN (load/validation/setup) — a
    // harness/setup fault, not evidence about reproducibility.
    let reproduce = |cand: &[ReplayAction], dur: f32| -> Result<bool, ScenarioError> {
        if budget.get() == 0 {
            return Ok(false);
        }
        budget.set(budget.get() - 1);
        replays.set(replays.get() + 1);
        let mut app = app_builder();
        let encoded = ReplayAction::into_inputs(cand);
        let rs = replay_scenario_with_inputs(scenario, &encoded, dur);
        match run_scenario(&mut app, &rs) {
            Ok(r) => Ok(sig.matches(&r)),
            Err(e) => Err(e),
        }
    };

    // 1. Honor check on the FULL stream. Budget == 0 up front is
    // rejected loudly: with no replays allowed the minimizer can
    // prove NOTHING (not even reproduction), and returning an
    // empty "outcome" would be a lie.
    if max_replays == 0 {
        return Err(MinimizeError::BudgetExhaustedBeforeHonorCheck);
    }
    match reproduce(&actions, scenario.duration_s) {
        Ok(true) => {}
        Ok(false) => return Err(MinimizeError::NotReproducible { signature: sig }),
        Err(e) => return Err(MinimizeError::Scenario(e)),
    }

    // 2. ddmin over the encoded actions.
    let minimal = {
        let mut probe_err: Option<ScenarioError> = None;
        let minimal = ddmin_minimize_with_budget(
            &actions,
            |c| match reproduce(c, scenario.duration_s) {
                Ok(m) => m,
                Err(e) => {
                    if probe_err.is_none() {
                        probe_err = Some(e);
                    }
                    false
                }
            },
            // The honor check already consumed one replay: ddmin
            // gets what REMAINS of the shared budget, so its own
            // cutoff agrees with `replays_run`.
            budget.get(),
        );
        if let Some(e) = probe_err {
            return Err(MinimizeError::Scenario(e));
        }
        minimal
    };

    // 3. Duration trim: failure frame + 1s margin, honest fallback.
    let fail_frame = first_failure_frame(report, &sig);
    let trimmed = ((fail_frame as f32 / scenario.tps as f32) + 1.0).min(scenario.duration_s);
    let duration = match reproduce(&minimal, trimmed) {
        Ok(true) => trimmed,
        Ok(false) => scenario.duration_s,
        Err(e) => return Err(MinimizeError::Scenario(e)),
    };

    let minimal_inputs = ReplayAction::into_inputs(&minimal);
    Ok(MinimizeOutcome {
        signature: sig,
        minimal_inputs: minimal_inputs.key_presses.clone(),
        regression_scenario: replay_scenario_with_inputs(scenario, &minimal_inputs, duration),
        replays_run: replays.get(),
        dropped_inputs,
    })
}

/// Convert an encoded channel bundle into the unified ddmin action
/// stream, preserving frame order within each channel (keys first —
/// the original key_presses ordering contract — then the scripted
/// channels in a stable order).
fn actions_from_inputs(inputs: ReplayInputs) -> Vec<ReplayAction> {
    let mut actions = Vec::new();
    actions.extend(inputs.key_presses.into_iter().map(ReplayAction::Key));
    actions.extend(inputs.mouse_clicks.into_iter().map(ReplayAction::Click));
    actions.extend(inputs.mouse_motion.into_iter().map(ReplayAction::Motion));
    actions.extend(inputs.mouse_scrolls.into_iter().map(ReplayAction::Scroll));
    actions.extend(
        inputs
            .gamepad_connects
            .into_iter()
            .map(ReplayAction::PadConnect),
    );
    actions.extend(
        inputs
            .gamepad_buttons
            .into_iter()
            .map(ReplayAction::PadButton),
    );
    actions.extend(
        inputs
            .gamepad_axes
            .into_iter()
            .map(|a| ReplayAction::PadAxis(vec![a])),
    );
    actions
}

/// Encode the recorded chaos choice stream as synthetic_keyboard inputs.
fn encode_choices(choices: &[Choice]) -> ReplayInputs {
    let mut key_presses = Vec::new();
    let mut dropped_inputs = 0usize;
    let mut iter = choices.iter().peekable();
    while let Some(c) = iter.next() {
        match c.kind {
            ChoiceKind::Key => {
                let Some(label) = c.label.as_deref() else {
                    dropped_inputs += 1;
                    continue;
                };
                let hold = match iter.peek().copied() {
                    Some(next)
                        if next.kind == ChoiceKind::KeyHoldFrames && next.frame == c.frame =>
                    {
                        let paired = iter.next().expect("peeked");
                        // Delivered hold = FLOOR + the recorded draw
                        // (chaos draws record the value REDUCED by the
                        // floor — driver adds it back on delivery).
                        HOLD_FLOOR + paired.value
                    }
                    _ => HOLD_FLOOR,
                };
                key_presses.push(KeyPressInput {
                    frame: c.frame,
                    key: label.to_string(),
                    hold_frames: hold,
                });
            }
            ChoiceKind::MousePosition | ChoiceKind::MouseButton | ChoiceKind::KeyCombo => {
                dropped_inputs += 1;
            }
            // A bare KeyHoldFrames with no preceding key draw reached
            // here only by iteration order anomaly; count it honestly
            // rather than silently skipping.
            ChoiceKind::KeyHoldFrames => {
                dropped_inputs += 1;
            }
        }
    }
    ReplayInputs {
        key_presses,
        dropped_inputs,
        ..ReplayInputs::default()
    }
}

/// Encode an explorer report's `action_log` into replayable scripted
/// inputs. Entries are rendered by `explorer_action_entries` as
/// small text shapes (`KeyA hold=1`, `Left at (x,y) count=1 hold=1`,
/// `dx=.. dy=..`, etc.); parse them back into the closest
/// `synthetic_keyboard` input, counting anything the scenario schema
/// cannot express faithfully as a dropped input.
fn encode_action_log(entries: &[ActionEntry]) -> (Vec<ReplayAction>, usize) {
    let mut actions = Vec::new();
    let mut dropped_inputs = 0usize;
    for entry in entries {
        let details = entry.details.as_deref().unwrap_or("");
        // A rejected action was logged but never ran (the driver
        // skipped it), so it is not part of the delivered input
        // stream: drop it honestly.
        if details.contains(" (rejected: ") {
            dropped_inputs += 1;
            continue;
        }
        let consumed: Option<()> = match entry.action.as_str() {
            "key_press" => parse_key_press(entry.frame, details).map(|presses| {
                actions.extend(presses.into_iter().map(ReplayAction::Key));
            }),
            "click" => parse_click(entry.frame, details, 1).map(|clicks| {
                actions.extend(clicks.into_iter().map(ReplayAction::Click));
            }),
            "double_click" => parse_click(entry.frame, details, 2).map(|clicks| {
                actions.extend(clicks.into_iter().map(ReplayAction::Click));
            }),
            "scroll" => parse_scroll(entry.frame, details).map(|scroll| {
                actions.push(ReplayAction::Scroll(scroll));
            }),
            "pad_connect" => {
                actions.push(ReplayAction::PadConnect(GamepadConnectInput {
                    frame: entry.frame,
                    name: None,
                    vendor_id: None,
                    product_id: None,
                }));
                Some(())
            }
            "pad_button" => parse_pad_button(entry.frame, details).map(|button| {
                actions.push(ReplayAction::PadButton(button));
            }),
            "pad_axis" => parse_pad_axis(entry.frame, details).map(|axes| {
                actions.push(ReplayAction::PadAxis(axes));
            }),
            // Drag paths, hover, wait, text and any other logs have no
            // faithful scripted-input representation — dropped
            // honestly, like a chaos mouse draw.
            _ => None,
        };
        if consumed.is_none() {
            dropped_inputs += 1;
        }
    }
    (actions, dropped_inputs)
}

/// Compile an action recorded at queue frame `base` to its absolute
/// op frames: `(base + offset, op)` in delivery order. Replay frames
/// are derived from the action language's own compiled timeline so the
/// encoder cannot drift from delivery timing (e.g. a click's press at
/// F+1, a scroll's wheel at F+1).
fn compiled_ops(base: u64, action: &Action) -> Option<Vec<(u64, Op)>> {
    let timeline = compile(action).ok()?;
    Some(
        timeline
            .ops
            .into_iter()
            .map(|(offset, op)| (base.saturating_add(offset as u64), op))
            .collect(),
    )
}

/// Parse `KeyA hold=1` or `ControlLeft+KeyS hold=3`. A chord becomes
/// one key press per member on the same frame with the same hold.
fn parse_key_press(frame: u64, details: &str) -> Option<Vec<KeyPressInput>> {
    let (keys_part, hold_part) = details.split_once(" hold=")?;
    let hold = hold_part.trim().parse::<u32>().ok()?;
    let mut keys = Vec::new();
    for key in keys_part.split('+') {
        let key = key.trim();
        let canonical = crate::scenario::normalize_key_name(key)?;
        keys.push(canonical.to_string());
    }
    if keys.is_empty() {
        return None;
    }
    let action = Action::Keys { keys, hold };
    let ops = compiled_ops(frame, &action)?;
    // Press frame from the compiled timeline (Keys presses at offset 0).
    let press_frame = ops
        .iter()
        .find_map(|(f, op)| matches!(op, Op::Key(_, true)).then_some(*f))?;
    let hold_frames = u64::from(hold.max(1));
    let presses = keys_part
        .split('+')
        .map(|key| KeyPressInput {
            frame: press_frame,
            key: crate::scenario::normalize_key_name(key.trim())
                .expect("validated above")
                .to_string(),
            hold_frames,
        })
        .collect();
    Some(presses)
}

/// Parse `Left at (10,20) count=1 hold=1`. `expected_count` is 1 for
/// `click`, 2 for `double_click`; press frames come from the compiled
/// click timeline (cursor move at F, presses at F+1 and, for a
/// double-click, F+1+hold+DOUBLE_CLICK_GAP).
fn parse_click(frame: u64, details: &str, expected_count: u32) -> Option<Vec<MouseClickInput>> {
    let (button, rest) = details.split_once(" at (")?;
    let (coords, rest) = rest.split_once(')')?;
    let (x_part, y_part) = coords.split_once(',')?;
    let x = x_part.trim().parse::<f32>().ok()?;
    let y = y_part.trim().parse::<f32>().ok()?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let rest = rest.trim();
    let rest = rest.strip_prefix("count=")?;
    let (count_part, rest) = rest.split_once(" hold=")?;
    let count = count_part.trim().parse::<u32>().ok()?;
    let hold = rest.trim().parse::<u32>().ok()?;
    if count != expected_count {
        return None;
    }
    let button = crate::scenario::normalize_mouse_button_name(button.trim())?;
    // Author the canonical lowercase spelling the scripted schema
    // documents (`left`, `right`, ...); validation is case-insensitive.
    let button = button.to_ascii_lowercase();
    let action = Action::Click {
        button: button.clone(),
        at: [x, y],
        count: count as u8,
        hold,
    };
    let ops = compiled_ops(frame, &action)?;
    let press_frames: Vec<u64> = ops
        .iter()
        .filter_map(|(f, op)| matches!(op, Op::Button(_, true)).then_some(*f))
        .collect();
    if press_frames.len() != expected_count as usize {
        return None;
    }
    let hold_frames = u64::from(hold.max(1));
    Some(
        press_frames
            .into_iter()
            .map(|press_frame| MouseClickInput {
                frame: press_frame,
                x: Some(x),
                y: Some(y),
                button: button.clone(),
                hold_frames,
            })
            .collect(),
    )
}

/// Parse `at (10,20) dx=.. dy=..` (the current log shape) or the
/// legacy position-less `dx=.. dy=..`.
fn parse_scroll(frame: u64, details: &str) -> Option<ScrollInput> {
    let (position, deltas) = match details.strip_prefix("at (") {
        Some(rest) => {
            let (coords, rest) = rest.split_once(')')?;
            let (x_part, y_part) = coords.split_once(',')?;
            let x = x_part.trim().parse::<f32>().ok()?;
            let y = y_part.trim().parse::<f32>().ok()?;
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            (Some((x, y)), rest.trim())
        }
        None => (None, details),
    };
    let (dx_part, dy_part) = deltas.split_once(" dy=")?;
    let dx = dx_part.strip_prefix("dx=")?.trim().parse::<f32>().ok()?;
    let dy = dy_part.trim().parse::<f32>().ok()?;
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    let (at, x, y) = match position {
        Some((x, y)) => ([x, y], Some(x), Some(y)),
        None => ([0.0, 0.0], None, None),
    };
    // Compile to get the wheel frame: Action::Scroll moves the cursor
    // at F and fires the wheel at F+1.
    let action = Action::Scroll { at, dx, dy };
    let ops = compiled_ops(frame, &action)?;
    let wheel_frame = ops
        .iter()
        .find_map(|(f, op)| matches!(op, Op::Wheel(_, _)).then_some(*f))?;
    Some(ScrollInput {
        frame: wheel_frame,
        x,
        y,
        dx,
        dy,
        unit: "line".to_string(),
    })
}

/// Parse `south hold=1`.
fn parse_pad_button(frame: u64, details: &str) -> Option<GamepadButtonInput> {
    let (button, hold_part) = details.split_once(" hold=")?;
    let hold = hold_part.trim().parse::<u32>().ok()?;
    let button = crate::scenario::normalize_gamepad_button_name(button.trim())?;
    let action = Action::PadButton {
        button: button.to_string(),
        hold,
    };
    let ops = compiled_ops(frame, &action)?;
    // PadButton compiles press (1.0) at F, release (0.0) at F+hold;
    // the scripted input has its own hold_frames, so anchor on the
    // press op's frame.
    let press_frame = ops
        .iter()
        .find_map(|(f, op)| matches!(op, Op::PadButton(_, v) if *v > 0.0).then_some(*f))?;
    Some(GamepadButtonInput {
        frame: press_frame,
        button: button.to_string(),
        hold_frames: u64::from(hold.max(1)),
    })
}

/// Parse `left_stick_x=1 hold=1`. Action::PadAxis writes the value at
/// F and returns the axis to 0.0 at F+hold; the scripted schema needs
/// one write per frame, so emit both writes together (kept in one
/// ReplayAction so ddmin drops them as a pair).
fn parse_pad_axis(frame: u64, details: &str) -> Option<Vec<GamepadAxisInput>> {
    let (axis_value, hold_part) = details.split_once(" hold=")?;
    let hold = hold_part.trim().parse::<u32>().ok()?;
    let (axis, value_part) = axis_value.split_once('=')?;
    let value = value_part.trim().parse::<f32>().ok()?;
    if !value.is_finite() || !(-1.0..=1.0).contains(&value) {
        return None;
    }
    let axis = crate::scenario::normalize_gamepad_axis_name(axis.trim())?;
    let action = Action::PadAxis {
        axis: axis.to_string(),
        value,
        hold,
    };
    let ops = compiled_ops(frame, &action)?;
    let writes: Vec<GamepadAxisInput> = ops
        .iter()
        .filter_map(|(f, op)| match op {
            Op::PadAxis(_, v) => Some(GamepadAxisInput {
                frame: *f,
                axis: axis.to_string(),
                value: *v,
            }),
            _ => None,
        })
        .collect();
    if writes.is_empty() {
        return None;
    }
    Some(writes)
}

// ---------------------------------------------------------------------------
// Unit tests (pure core; the harness-shaped battery lives in
// tests/it/minimize.rs)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests_ml5 {
    use super::*;

    /// ml5: budget exhausts and returns the best-so-far
    /// minimization instead of driving worst-case O(n²) probes on
    /// an adversarial predicate.
    #[test]
    fn ddmin_budget_stops_adversarial_loop() {
        // Reproduces ONLY at full length: the honor check passes,
        // then every ddmin probe (always a strict subset) fails —
        // hundreds of calls across the halving schedule on 500
        // actions. The budget must cap it EXACTLY (each probe
        // consumes one unit; a decrement-less budget mutates the
        // count upward and this equality is the flip) and return
        // the best-so-far (the full sequence: nothing ever
        // reproduced).
        let actions: Vec<u32> = (0..500).collect();
        let calls = std::cell::RefCell::new(0usize);
        let result = ddmin_minimize_with_budget(
            &actions,
            |c| {
                *calls.borrow_mut() += 1;
                c.len() == 500
            },
            50,
        );
        assert_eq!(
            *calls.borrow(),
            50,
            "only-the-full-set predicate drives the FULL ddmin schedule; \
             only the budget stops it, so the cap must be hit exactly"
        );
        assert_eq!(result.len(), 500, "best-so-far (nothing removed) returned");
    }

    /// A budget high enough behaves like the unbudgeted variant.
    #[test]
    fn ddmin_budget_large_behaves_same() {
        let actions = vec![1u32, 2, 3, 4, 5];
        let a = ddmin_minimize(&actions, |c| c.contains(&5) && c.len() >= 2);
        let b = ddmin_minimize_with_budget(&actions, |c| c.contains(&5) && c.len() >= 2, 10_000);
        assert_eq!(a, b);
    }

    /// An unreachable predicate returns the input unchanged
    /// (not-reproducible passthrough for the pure core).
    #[test]
    fn ddmin_unreachable_passthrough() {
        let actions = vec![7u32, 8, 9];
        let out = ddmin_minimize(&actions, |_| false);
        assert_eq!(out, actions);
    }

    #[test]
    fn explorer_action_log_encodes_into_replay_inputs() {
        // An explorer report carries empty `choices` and its actions
        // in `action_log`. Key presses, clicks, scrolls and gamepad
        // actions must encode into replayable scripted inputs; hover,
        // wait, text and rejected entries are dropped and disclosed.
        let entries = vec![
            crate::state::ActionEntry {
                frame: 5,
                source: "bot".into(),
                action: "key_press".into(),
                details: Some("KeyA hold=2".into()),
            },
            crate::state::ActionEntry {
                frame: 10,
                source: "bot".into(),
                action: "click".into(),
                details: Some("left at (100,200) count=1 hold=1".into()),
            },
            crate::state::ActionEntry {
                frame: 15,
                source: "bot".into(),
                action: "pad_connect".into(),
                details: Some(String::new()),
            },
            crate::state::ActionEntry {
                frame: 20,
                source: "bot".into(),
                action: "pad_button".into(),
                details: Some("south hold=2".into()),
            },
            crate::state::ActionEntry {
                frame: 25,
                source: "bot".into(),
                action: "pad_axis".into(),
                details: Some("left_stick_x=0.5 hold=1".into()),
            },
            crate::state::ActionEntry {
                frame: 30,
                source: "bot".into(),
                action: "scroll".into(),
                details: Some("at (640,360) dx=0 dy=1".into()),
            },
            crate::state::ActionEntry {
                frame: 35,
                source: "bot".into(),
                action: "hover".into(),
                details: Some(String::new()),
            },
            crate::state::ActionEntry {
                frame: 40,
                source: "bot".into(),
                action: "key_press".into(),
                details: Some("KeyB hold=1 (rejected: unknown key 'KeyB')".into()),
            },
        ];
        let (actions, dropped) = encode_action_log(&entries);
        assert_eq!(dropped, 2, "hover + rejected key are disclosed drops");
        let inputs = ReplayAction::into_inputs(&actions);
        assert_eq!(inputs.key_presses.len(), 1);
        assert_eq!(inputs.key_presses[0].frame, 5);
        assert_eq!(inputs.key_presses[0].key, "KeyA");
        assert_eq!(inputs.key_presses[0].hold_frames, 2);
        assert_eq!(inputs.mouse_clicks.len(), 1);
        // Click press lands at F+1 (the action's cursor move is F).
        assert_eq!(inputs.mouse_clicks[0].frame, 11);
        assert_eq!(inputs.mouse_clicks[0].x, Some(100.0));
        assert_eq!(inputs.mouse_clicks[0].y, Some(200.0));
        assert_eq!(inputs.mouse_clicks[0].button, "left");
        assert_eq!(inputs.gamepad_connects.len(), 1);
        assert_eq!(inputs.gamepad_buttons.len(), 1);
        assert_eq!(inputs.gamepad_buttons[0].button, "south");
        assert_eq!(inputs.gamepad_buttons[0].frame, 20);
        // PadAxis writes value at F and returns 0.0 at F+hold.
        assert_eq!(inputs.gamepad_axes.len(), 2);
        assert_eq!(inputs.gamepad_axes[0].axis, "left_stick_x");
        assert_eq!(inputs.gamepad_axes[0].value, 0.5);
        assert_eq!(inputs.gamepad_axes[0].frame, 25);
        assert_eq!(inputs.gamepad_axes[1].axis, "left_stick_x");
        assert_eq!(inputs.gamepad_axes[1].value, 0.0);
        assert_eq!(inputs.gamepad_axes[1].frame, 26);
        assert_eq!(inputs.mouse_scrolls.len(), 1);
        assert_eq!(inputs.mouse_scrolls[0].dy, 1.0);
        // Wheel fires at F+1 (cursor move at F); the cursor position
        // rides along so picking sees the pointer over the target.
        assert_eq!(inputs.mouse_scrolls[0].frame, 31);
        assert_eq!(inputs.mouse_scrolls[0].x, Some(640.0));
        assert_eq!(inputs.mouse_scrolls[0].y, Some(360.0));
    }

    #[test]
    fn click_press_frames_follow_compiled_timeline() {
        // Single click at F: press at F+1.
        let (actions, _) = encode_action_log(&[crate::state::ActionEntry {
            frame: 10,
            source: "bot".into(),
            action: "click".into(),
            details: Some("left at (5,6) count=1 hold=1".into()),
        }]);
        let inputs = ReplayAction::into_inputs(&actions);
        assert_eq!(inputs.mouse_clicks.len(), 1);
        assert_eq!(inputs.mouse_clicks[0].frame, 11);

        // Double click at F, hold=1: presses at F+1 and F+1+hold+2.
        let (actions, _) = encode_action_log(&[crate::state::ActionEntry {
            frame: 10,
            source: "bot".into(),
            action: "double_click".into(),
            details: Some("left at (5,6) count=2 hold=1".into()),
        }]);
        let inputs = ReplayAction::into_inputs(&actions);
        assert_eq!(inputs.mouse_clicks.len(), 2);
        assert_eq!(inputs.mouse_clicks[0].frame, 11);
        assert_eq!(inputs.mouse_clicks[1].frame, 14);
    }

    #[test]
    fn scroll_replay_positions_cursor_and_wheels_at_f_plus_one() {
        let (actions, dropped) = encode_action_log(&[crate::state::ActionEntry {
            frame: 30,
            source: "bot".into(),
            action: "scroll".into(),
            details: Some("at (640,360) dx=0 dy=2".into()),
        }]);
        assert_eq!(dropped, 0);
        let inputs = ReplayAction::into_inputs(&actions);
        assert_eq!(inputs.mouse_scrolls.len(), 1);
        let scroll = &inputs.mouse_scrolls[0];
        assert_eq!(scroll.frame, 31);
        assert_eq!(scroll.x, Some(640.0));
        assert_eq!(scroll.y, Some(360.0));
        assert_eq!(scroll.dx, 0.0);
        assert_eq!(scroll.dy, 2.0);
    }

    #[test]
    fn pad_axis_replay_writes_value_and_returns_to_zero_at_f_plus_hold() {
        let (actions, dropped) = encode_action_log(&[crate::state::ActionEntry {
            frame: 40,
            source: "bot".into(),
            action: "pad_axis".into(),
            details: Some("left_stick_x=1 hold=3".into()),
        }]);
        assert_eq!(dropped, 0);
        let inputs = ReplayAction::into_inputs(&actions);
        assert_eq!(inputs.gamepad_axes.len(), 2);
        assert_eq!(inputs.gamepad_axes[0].frame, 40);
        assert_eq!(inputs.gamepad_axes[0].value, 1.0);
        assert_eq!(inputs.gamepad_axes[1].frame, 43);
        assert_eq!(inputs.gamepad_axes[1].value, 0.0);
    }

    #[test]
    fn explorer_key_only_action_log_is_not_no_replayable_inputs() {
        // End-to-end through the minimizer path: an explorer report
        // with empty choices and key presses in action_log must not
        // fail early with NoReplayableInputs (the pre-fix error).
        let report_json = r#"{
            "schema_version": 1,
            "status": "pass",
            "violations": [],
            "metrics": {"input_count": 2, "frame_count": 60, "worst_frame_ms": 0.0, "crash_detected": false},
            "frame_count": 60,
            "tps": 60,
            "simulated_duration_s": 1.0,
            "wall_time_s": 0.0,
            "error": null,
            "action_log": [
                {"frame": 5, "source": "bot", "action": "key_press", "details": "KeyA hold=2"}
            ],
            "choices": [],
            "harness_mode": "in_process"
        }"#;
        let report: PlaytestReport = serde_json::from_str(report_json).unwrap();
        let (actions, dropped) = encode_action_log(&report.action_log);
        assert_eq!(dropped, 0);
        assert_eq!(actions.len(), 1);
        // Encode_choices produces nothing (empty choices) — the
        // action_log fallback is what makes the stream replayable.
        assert!(encode_choices(&report.choices).is_empty());
    }
}
