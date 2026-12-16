# Reference: failure minimizer (`bevy_playtest::minimize`)

Shrinks a failing run's recorded input stream to a minimal reproducer
using delta debugging (ddmin, per Zeller & Hildebrandt, 2002), and
returns a ready-to-check-in regression scenario.

## Entry points

```rust
use bevy_playtest::minimize::{
    minimize_failure, minimize_failure_with_budget,
    MinimizeOutcome, MinimizeError, FailureSignature,
};

// app_builder: a closure rebuilding a FRESH App for every probe —
// the minimizer never reuses one (deterministic bot state, and
// run_scenario's exclusivity, require it).
let outcome = minimize_failure(app_builder, &scenario, &report)?;
```

- `minimize_failure(build, &scenario, &report)` — budget defaults to
  `DEFAULT_MAX_REPLAYS` (10_000, a generous ceiling for typical
  logs).
- `minimize_failure_with_budget(build, &scenario, &report,
  signature, max_replays)` — explicit signature pin and replay
  budget. `signature: None` derives the signature from the report
  (first violation by first-frame, else the crash).

## Signature

```rust
enum FailureSignature {
    Crash,
    Violation { rule: Option<String>, target: Option<String> },
}
```

- `Crash` matches any run that ends `PlaytestStatus::Crash`.
- `Violation` matches a report containing the same rule; `target:
  None` is a WILDCARD (shrinking may shift which entity trips a
  component_check, so the identity of the tripper is deliberately
  not part of the contract unless the caller pins it).

## What ddmin does

1. **Honor check**: replays the FULL recorded key stream on a fresh
   app. If the signature does not reproduce, returns
   `NotReproducible` — the failure depends on something outside the
   recording (see Honesty, below). This check never lies and never
   proceeds past a non-reproducing stream.
2. **Delta debugging**: granularity-chunked subset search over the
   encoded key presses. Every probe that keeps the failure
   reproducing survives; chunks that drop it are removed. The loop
   ends with a 1-minimality pass: removing ANY single surviving
   press leaves the failure unreproduced — every press in the result
   is load-bearing.
3. **Duration trim**: attempts to shorten the scenario to the
   failure frame + a 1-second margin, VERIFIED by an actual replay;
   if the minimal press set straddles the trim boundary (a press
   lands after it), it honestly falls back to the original duration
   — which the honor check already proved reproduces.

## Input encoding (recovery from the recording)

The minimizer reads two sources from the report:

- **Chaos draws** (`PlaytestReport.choices`), when present. Keys become
  `KeyPressInput`s for a `synthetic_keyboard` replay scenario:
  - **Regular key draws**: the recorded `KeyHoldFrames` draw pairs with
    the key draw at the same frame; delivered hold = `2 +
    recorded_value`. The chaos bot records hold draws REDUCED by the
    delivery floor (`CHAOS_HOLD_MIN_FRAMES = 2`) and adds the floor on
    delivery — the minimizer must recover the same number. A hold
    below 2 frames can be invisible to `ButtonInput<KeyCode>`
    (press+release inside one frame), so the floor is never skipped.
  - **Missing hold draw**: floor (2).
  - **Mouse draws** (`MouseButton`, `MousePosition`): NOT replayable —
    resolved cursor positions are not recorded (the values index
    draw-time lists). They are counted in the outcome's
    `dropped_inputs` for honest disclosure. A mouse-DEPENDENT failure
    therefore surfaces as `NotReproducible`. Unlabeled or malformed key
    draws and legacy `key_combo` draws are counted the same way.
- **Explorer action log** (`PlaytestReport.action_log`), when `choices`
  is empty (explorer runs emit no choices). Each delivered action entry
  is encoded into the closest `synthetic_keyboard` scripted input the
  scenario schema can express, with replay frames derived from the
  action language's own compiled timeline: `key_press` → `key_presses`
  (chords become one press per member, pressed at the action's frame),
  `click` / `double_click` → `mouse_clicks` (with position; presses at
  F+1 and, for a double-click, F+1+hold+2), `scroll` → `mouse_scrolls`
  (with the action's cursor position; the wheel fires at F+1),
  `pad_connect` / `pad_button` / `pad_axis` → the gamepad lists
  (`pad_button` / `pad_axis` get an implied `gamepad_connects` entry if
  ddmin dropped the original; a `pad_axis` action emits the value write
  at F and the return-to-0.0 write at F+hold as a pair). Entries with no
  faithful representation (`hover`, `drag` paths, `wait`, `text`, and
  actions the driver logged as rejected) are counted in
  `dropped_inputs` rather than silently skipped.

## Honest refusal (`MinimizeError`)

- `NoReplayableInputs` — the recording has no replayable inputs: no
  key draws (passive run, or mouse-only chaos) and no encodable
  explorer actions. Refused BEFORE any probe: a replay attempt
  would otherwise produce a misleading scenario-validation error.
- `NotReproducible { signature }` — the full stream does not
  reproduce the signature. The failure depends on state outside the
  recording: wall clock, process-global state, unseeded RNG, or
  dropped mouse inputs. Never returns a bogus "minimal" set.
- `Scenario(ScenarioError)` — a replay scenario failed to LOAD or
  VALIDATE (a harness/setup fault). Distinct from a clean pass: a
  broken candidate says nothing about reproducibility. (The
  ddmin-core empty-candidate probe does NOT take this path: an
  empty minimal set constructs a `passive` replay scenario, which
  validates and honestly answers "does the failure survive with no
  inputs?".)
- `BudgetExhaustedBeforeHonorCheck` — `max_replays = 0`: even the
  honor check cannot run. Loud refusal, never a fabricated outcome.
- `MultiBotNotSupported` — the scenario is a multi-bot `bots`
  fleet. v1 minimization operates on ONE labeled input stream; a
  co-op script (per-bot streams, possible same-key overlaps that
  make labels ambiguous) cannot be honestly collapsed into a
  single-bot replay. Refused loudly, by name, at entry — never a
  silent fleet-into-`bot` forgery; restate the minimized failure
  as a single-bot scenario instead (see
  [Multi-bot scenarios](scenario-schema.md#multi-bot-scenarios-bots)).

## Budget honesty

`max_replays` bounds EVERY replay the minimizer performs — the honor
check, all ddmin probes, and the duration-trim probe draw from ONE
pool. When the pool empties:

- Remaining ddmin probes are treated as non-reproducing (keeps the
  best-so-far; never inflates the minimal set).
- The trim falls back to the original duration.

`MinimizeOutcome.replays_run` reports the exact number charged, so a
budgeted call can never silently exceed its allowance. The outcome
never claims minimality beyond what the budget could verify: an
exhausted budget means "best found within N replays", not "minimal".

## Cost note

Every probe constructs a fresh `App` and runs a full scenario loop;
probe cost is dominated by game construction, not by ddmin's search.
For heavy games, budget accordingly (the ml5 worst case is quadratic
in the number of recorded presses; realistic logs shrink in tens of
probes).

## Outcome

```rust
struct MinimizeOutcome {
    signature: FailureSignature,
    minimal_inputs: Vec<KeyPressInput>, // key presses in the minimum (load-bearing)
    regression_scenario: Scenario,      // ready to check in (all channels)
    replays_run: usize,                 // budget honesty
    dropped_inputs: usize,              // unrepresentable inputs, disclosed
}
```

`minimal_inputs` may legitimately be EMPTY when the failure
reproduces with no inputs at all (e.g. an unconditional invariant
violation on startup) — that is a valid, informative minimum, not an
error. The empty regression scenario is marked `passive: true`
(the observe-only contract): validation accepts it, it emits no
inputs, and a startup violation fails it on the first frame.

The regression scenario preserves the original scenario's
behavior-bearing fields (invariants, world, camera, tps...) and
swaps ONLY the bot's actuation: `synthetic_keyboard` with the
minimal scripted inputs (key presses, and any encoded clicks,
motion, scroll or gamepad actions; an empty set additionally marks
`passive: true`).
