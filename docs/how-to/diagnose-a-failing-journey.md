# Diagnose a failing journey

A journey failure has a fixed reading order: the first ten stderr lines, the
report's `first_unmet`, the exact rerun command, then the status-specific
follow-up. Fix the first unmet expectation, not downstream noise.

## 1. Read the first ten stderr lines

The takeover prints a compact block (normally six lines) before exiting:

```
bevy_playtest: outcome: game_failure
bevy_playtest: first_unmet: resource_check @ entered
bevy_playtest: observed: authored intent missed its 3.0s deadline (~180 frames)
bevy_playtest: tick: 180
bevy_playtest: last_input: key Enter @ frame 90 (delivered)
bevy_playtest: rerun: BEVY_PLAYTEST_SCENARIO='...' ... '/path/to/game'
```

- `outcome` is `pass`, `game_failure`, `crash`, `config_rejected`, or
  `inconclusive`.
- `first_unmet` is the earliest independent gating expectation, formatted
  `rule @ target`. A miss marked `suppressed_by` in the report is a
  dependent miss under the sound same-deadline predicate implication rule
  (for example a stronger threshold missed at the same deadline as a weaker
  missed threshold); do not debug it separately. Cross-deadline misses are
  independent and each remains gating.
- `observed` is the finding detail or outcome reason.
- `tick` is the tick at which the finding became established (or the final
  frame for crash/inconclusive). A missed `eventually_s` deadline is
  established at its deadline frame: the evaluated interval runs from frame 0
  through the deadline, so a 3s deadline at 60 TPS reports `tick: 180`.
- `last_input` names the last delivered input and its frame, or `(none)`.
- `rerun` is one exact command with the scenario, report path, and relevant
  `BEVY_PLAYTEST_*` environment restored. Battery runs build this command in
  the parent from durable inputs: resolved duration variants are persisted
  under `target/bevy_playtest/rerun-*/scenario.json`, the report destination
  is a durable path (missing parent directories are created on write), and
  the command recreates the battery's isolated working directory, `HOME`, and
  XDG data/config/cache directories.

The same fields live in the JSON report (`status`, `violations`,
`input_trace`, `finding_summary`). The report is the full evidence; the stderr
block is the one-screen triage.

## 2. Map the outcome

| Outcome | Exit | Action |
|---|---|---|
| `pass` | 0 | Nothing to fix. |
| `game_failure` | 1 | Start at `first_unmet` and its `first_frame` in `violations` (the failure-established tick, not the start of the evaluated interval); inspect `input_trace` (`frame`, `translated_frame`, `consumed_frame`) to see whether the input was emitted, translated, and consumed by the game witness. |
| `crash` | 2 | Read `status.crash.phase` (`setup`, `prelude`, `run`, `finalize`), message, and location. A setup panic may have stderr diagnostics instead of a report. |
| `config_rejected` | 3 | Fix scenario/environment errors listed in `status.config_rejected.errors`. Run with `BEVY_PLAYTEST_LINT=1` to collect every error at once. See [handle a rejected scenario](how-to-handle-a-rejected-scenario.md). |
| `inconclusive` | 4 | Evidence or readiness is missing; see below. |

## 3. Re-run with the printed command

Copy the `rerun:` command verbatim. It preserves the scenario path, report
path, seed/params/source-scan variables, and the relevant
`BEVY_PLAYTEST_*` battery knobs that were active. A battery rerun changes into
its durable rerun working directory and restores a fresh `HOME` and fresh XDG
data/config/cache directories, plus a read-through mirror of the original
working directory (real directories with symlinks to existing files). New
`./`-relative files and directories anywhere in that tree and `$HOME`/XDG
writes stay in the rerun workspace; overwriting an existing file still reaches
the original checkout through its file symlink, matching the battery child's
write-isolation guarantee. The rerun command does not clear
unrelated `BEVY_PLAYTEST_*` variables inherited from your shell, and the strict
env contract may reject them. For an in-process `run_scenario` failure (no
takeover stderr), run the same scenario through the game binary with
`BEVY_PLAYTEST_SCENARIO=<scenario.json> cargo run --features playtest`, or
inspect the returned `PlaytestReport`.

To test a hypothesis, change one authored thing at a time (scenario invariant,
input frame, or game code) and use the same rerun. Remember that a same-seed
rerun is an attempt, not a guarantee; see
[reproduce a failure](how-to-reproduce-a-failure.md).

## 4. Follow up by finding type

### `game_failure`

- **Missing authored milestone (`resource_check` / `component_check`)**:
  check the witness value in the game (`held_invariants` shows what was met and
  when). For a journey, verify stage 0 → 1 → 2 advances only in the real entry
  and movement systems; see [write a required journey](write-a-journey.md).
- **Controls (`journey_passive`, `journey_wrongkey`, `journey_nomove`)**:
  expected failures must be `GameFailure` whose first unmet is `entered` (or
  `moved` for nomove), with no unrelated gating finding and `capture_lost == 0`.
  An ERROR log, panic, NaN, vacuity, or extra invariant miss fails the control
  test even when the expected miss is present.
- **Input not reaching the game**: compare the trace fields. `delivered` but
  no `consumed_frame` means the game did not record consumption while that
  press was active (or called `consume` after release/expiry, or for a code
  with no active command — consumption attribution is best-effort per code
  and unresolved calls leave the field absent); `undelivered` means the
  channel was wiped or a duplicate `InputPlugin`/translation path fought the
  harness.
- **Gating invariant/bounds**: use the declared per-axis `nodes_in_bounds`
  target and `first_frame`; world-scale `frozen_world` and runaway entries live
  under `diagnostics` and never gate.

### `crash`

`phase` tells you where the panic happened: `setup` (plugin finish/cleanup or
readiness deadline), `prelude` (settle updates), `run` (recorded loop), or
`finalize`. For a child that dies without a report, the battery classifies it
separately (`NoReport`, `Crashed`, `Timeout`, or `GpuMissing`) from the retained
stderr tail. On a GPU-less host see [headless CI GPU hosts](headless-ci-gpu.md).

### `config_rejected`

Use lint mode (`BEVY_PLAYTEST_LINT=1`) to list all rejections at once. Unknown
fields never silently no-op: removed `bot_overrides`, malformed
`BEVY_PLAYTEST_PARAMS`, and unknown `BEVY_PLAYTEST_*` all reject.

### `inconclusive`

Current report reasons are:

- **`missing readiness`** — the scenario sets `settle_assets: true` and the
  game never called `PlaytestSettleReady::mark_ready` (and did not call `fail`)
  before `settle_deadline_s`. Mark readiness after assets/scenes are
  instantiated; a game-side `fail(reason)` produces a gating `settle_failed`
  violation instead. See `docs/reference/scenario-schema.md`.
- **`evidence lost`** — a log/panic-gated run lost or lacked capture:
  `capture_lost > 0` (buffer overflow, lock contention, or suppressed drops),
  `log_capture_available: false` (another subscriber won the global slot, e.g.
  `LogPlugin` added before `PlaytestPlugin`), or `log_bridge_available: false`
  (the `log` crate bridge was taken). Fix capture with
  `PlaytestDefaultPlugins`, or acknowledge deliberate loss with
  `BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE=1`; acknowledgement does not waive
  fail-closed `Inconclusive`. See
  [handle lost log capture](how-to-handle-lost-log-capture.md).

An observed `Crash` outranks evidence loss: the status stays `crash` while
`inconclusive_reason: "evidence lost"` and `capture_lost` remain in the report.
`Inconclusive`, `Crash`, `ConfigRejected`, missing report, or missing readiness
never count as an accepted expected failure in a control test.
