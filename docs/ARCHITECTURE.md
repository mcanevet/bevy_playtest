# Architecture

One page on the modules that survive public-API narrowing and the boundaries
they must preserve. The goal is diagnosis in five reads or fewer: a failing
journey should be explainable from the report, the scenario, and this path.

## Supported facade vs opt-in surfaces

The documented integration facade is deliberately small:

- `PlaytestPlugin`, `PlaytestDefaultPlugins` (`takeover`);
- `battery::{run, run_and_expect_clean, BatteryConfig}` (`takeover`);
- `scenario::Scenario`, root `run_scenario`, `report::PlaytestReport`, root
  `exit_code`, root `PlaytestSettleReady`.

`Scenario` and `PlaytestReport` are reached through their modules, not crate
root re-exports.

Everything else public is **advanced or opt-in**, kept reachable because a
restored capability or explicit workflow needs it:

- `scenario` re-exports the grammar, validation/lint helpers, key/chord
  normalization, parameters/presets (`params`), motion compilation, and
  settle types.
- `report` carries the report and finding vocabulary, including invariant
  metadata. Report fields whose types live in `crate::discovery::*` are
  reached through `bevy_playtest::discovery`; `report` does not re-export
  discovery types.
- `discovery` carries the report-facing discovery types; `input-readers` adds
  the opt-in Leafwing and bevy_enhanced_input readers.
- `battery` also carries explicit-config, expected-finding, and parameter
  override helpers.
- `minimize` (`minimize`), `ensure` (`ensure`), and captures (`screen` /
  `render`) are quarantined, non-default opt-in features. They never sit in the
  battery or required CI path; required CI compiles and tests only the
  supported core feature set (default `in-process` + `takeover`, plus
  `input-readers` and the internal `tooling` feature). All-features
  compatibility checks and quarantined-feature suites run in non-required
  scheduled CI.
- `report::__internal`, `battery::__tooling`, and the `tooling` feature are
  white-box seams for this repository's tests and unpublished tooling crate,
  not documented consumer API.

## Surviving modules as invariants

| Module | Invariant it owns |
|---|---|
| `plugin` | Takeover contract: `PlaytestPlugin` is inert without `BEVY_PLAYTEST_SCENARIO`; `PlaytestDefaultPlugins` disables winit before build; unknown `BEVY_PLAYTEST_*` and malformed scenario/env are rejected (exit 3) with a report; outcome exit codes are 0 pass, 1 game failure, 2 crash, 3 config rejected, 4 inconclusive. |
| `driver` | Runs an owned `RunCtx` in phases (setup, settle prelude, recorded loop, finalize); injects input in `PreUpdate` before Bevy's `InputSystems`; evaluates final-state oracles after `app.update()`; uses `ManualDuration` and the single-threaded executor by default; catches panics and restores the error handler. |
| `input` | Bots write real Bevy input channels (keys, mouse, scroll, gamepad, wrapped window events) through the adapter; the no-`InputPlugin` fallback translates once and never double-clears; multi-bot fleets keep independent scripted timelines; the scheduler makes no seed-based choices given the same observed state and history. |
| `scenario` | Strict schema (`deny_unknown_fields`) and load-time validation reject unknown, unsupported, or incoherent configurations instead of ignoring them; restored parameters/presets, multi-bot fleets, restored invariant kinds, and settle options validate here. |
| `settle` | `settle_assets` runs an unrecorded zero-delta prelude until the game marks `PlaytestSettleReady` or calls `fail`; a deadline timeout or failure is gating/inconclusive, never a silent pass. |
| `verdict` / `state` / `report` | One pure outcome classifier with precedence `ConfigRejected > Crash > Inconclusive > GameFailure > Pass`; first unmet gating expectation is reported with observed value, tick, last input; dependent misses carry `suppressed_by`; report schema is the machine-readable contract. |
| `sinks` / `system_error` | All-field log/panic capture with phase labels; a lost or unavailable capture increments `capture_lost` / clears availability and fails closed as `Inconclusive` when logs/panics gate; crash outranks evidence loss. |
| `oracle` / `oracles` / `invariant_eval` | Authored invariants gate (including `resource_check`, `component_check`, per-axis `nodes_in_bounds`, `stagnant_resource`, `pairwise_separation`, `tracks`, `response`, `dangling_entity_ref`); NaN checks cover all ten local transform floats on the final frame; world-scale runaway/frozen heuristics are advisory `diagnostics` only. |
| `discovery` | Discovery internals stay crate-private; report-facing types are public; source scan, UI surface, state trace, capability census, and opt-in declared-input readers only observe (never gate, except authored findings derived from their evidence). |
| `params` (re-exported by `scenario`) | Parameter documents, presets, and the external `BEVY_PLAYTEST_PARAMS` layer are explicit, strict, and recorded in `effective_params`; unknown fields (including removed `bot_overrides`) reject. |
| `battery` | Subprocess supervision: one parent deadline, Unix process group kill, bounded stderr tail, fresh cwd/HOME/XDG save dirs plus a read-through mirror (real directories, symlinked existing files) that isolates new paths but not overwrites of existing files, and distinct outcomes for crash, no report, timeout, GPU panic, and config rejection. |
| `minimize` / `ensure` / `discovery::captures` | Quarantined opt-ins with honest limitations documented; not required for the journey gate, not compiled by default or by required CI, and checked only in non-required scheduled CI. |

## Removed subsystems (stay deleted)

Replay certification (`verify_replay`, `run_scenario_verified`, pass B,
`replay_verified`) is withdrawn; `record_digest` is only an observation.
Archive replay episodes, snapshot restore, the learned explorer policy, the
issue DB/mint/flock subsystem, and `bot_overrides` were deleted and are not
restored by the generic-capability restorations.

## Deletion and restoration rule

A **generic capability** may be removed only when there is evidence that it is
broken, misleading, or redundant. "One game did not use it" is not evidence:
the harness serves multiple Bevy games and external callers of the public API.
Keep generic capabilities reachable (feature-gated or advanced) unless they
meet that bar.

Quarantine is the default for uncertain value: keep the code behind a
non-default feature, document the limitation, keep it out of the required path,
and require a promotion gate (reproducible incremental failure or measured
diagnosis win, measured cost within budget, and no new clean-control failures).

Recent restorations followed this rule: generic invariant kinds, opt-in
input-readers, and multi-bot fleets plus parameterization were restored after
over-broad deletion. `bot_overrides`, learned policy, archive replay/snapshot,
and the issue store remain deleted on their own evidence.
