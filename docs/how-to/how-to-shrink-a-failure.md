# How-to: shrink a failure to a minimal reproducer

> **Quarantined, opt-in feature.** The minimizer is behind the
> non-default `minimize` feature and is not part of the battery or
> required CI path. Its signature matching has a known warning/first-
> violation limitation (see the [reference](../reference/minimize.md));
> use it as a diagnostic, not a certification.

A playtest failed and you want the smallest script that still trips
it — small enough to paste into the issue, stable enough to check in
as a regression scenario.

## Steps

1. **Run the scenario and keep the report.** The recorded input log —
   the explorer's delivered actions
   in `report.action_log` — is the minimizer's raw material; keep the
   `Scenario` that produced it too.

    ```rust
    let scen: Scenario = serde_json::from_str(&std::fs::read_to_string(
        "scenario.json",
    )?)?;
    let mut app = game_app();            // YOUR game builder
    let report = bevy_playtest::run_scenario(&mut app, &scen)?;
    assert!(report.status.is_game_failure());
    ```

2. **Minimize.** Give the minimizer a closure that rebuilds your
   game — every probe runs on a freshly built App:

    ```rust
    use bevy_playtest::minimize::minimize_failure;

    let outcome = minimize_failure(game_app, &scen, &report)?;
    ```

   Behind the scenes: the full recorded key stream is replayed to
   confirm it reproduces the failure (the honor check); ddmin then
   removes presses chunk-by-chunk while the failure persists; the
   result passes a 1-minimality sweep — every surviving press is
   load-bearing.

3. **File it.** `outcome.regression_scenario` is a complete
   `Scenario` you can serialize and commit next to the bug ticket:

    ```rust
    std::fs::write(
        "regression.json",
        serde_json::to_string_pretty(&outcome.regression_scenario)?,
    )?;
    println!("minimal inputs ({})", outcome.minimal_inputs.len());
    for kp in &outcome.minimal_inputs {
        println!("  frame {}: {}", kp.frame, kp.key);
    }
    ```

   Then pin it with a `cargo test` that runs it and asserts the
   violation — the same pattern every fixture suite in this repo
   uses.

## Reading refusals honestly

- `NotReproducible`: the failure is NOT a function of the recorded
  input stream. Common causes: wall-clock or process-global state
  dependencies, unseeded RNG in the game, or the failure needing the
  mouse (cursor positions are not recorded — the minimizer counts
  them in `dropped_inputs`). Fix the nondeterminism first; the
  minimizer will not pretend.
- `NoReplayableInputs`: the run was passive or its
  explorer action log contained only actions the scripted schema
  cannot express — nothing to shrink.
- `Scenario(...)`: the replay pipeline itself failed to load
  (harness-side fault, worth a report upstream).

## Choosing a budget

The default is 10_000 replays. Every probe builds your game from
scratch, so cost scales with game construction time. A tight budget
(`minimize_failure_with_budget`) stops early and returns the
best-so-far — still a reproducer (it was verified), possibly not the
true minimum. `replays_run` tells you how many probes were charged;
`regression_scenario` always reproduces the original failure either
way.

See [reference: minimizer](../reference/minimize.md) for the full
contract — hold-duration recovery, signature matching, and budget
semantics.
