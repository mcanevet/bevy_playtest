# bevy_playtest

A playtesting harness for Bevy games. Drive your game headlessly with
scripted inputs or an exploratory bot, check the game outcomes you
declare, and fail `cargo test` with a readable report. No test hooks,
no contract in game code: the bot reads your game's own sources and
registered types to find out what to press. A reported failure,
re-run with the same seed, is expected to recur — the harness reports
what it observed and what it did not observe, not a playability
certificate.

The integration touches three files, needs no scenario to start, and
compiles to zero bevy_playtest code in normal and release builds.

```mermaid
flowchart LR
    S["Scenario JSON\n(or built-in battery)"] --> B["Seeded bot\nkeys, clicks, motion"]
    B --> G["Your game\nheadless, in-process"]
    G --> O["Oracles\nNaN, bounds, liveness,\npanics, logs, invariants"]
    O --> R["PlaytestReport\nviolations + evidence\n(JSON / JUnit XML)"]
```

## Quick start

**1. `Cargo.toml`** — add the harness as an optional dependency. This
picks the latest release, built for Bevy 0.20; on an older Bevy, pick the
matching release with `cargo add bevy_playtest@<version> --optional`:

```
cargo add bevy_playtest --optional
```

then the self-dev-dependency that activates it only for test builds:

```toml
[dev-dependencies]
# Self-dependency: activates our own `playtest` feature only for
# test builds. Normal & release builds stay clean.
my_game = { path = ".", features = ["playtest"] }

[features]
playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
```

**2. `src/main.rs`** — a cfg'd helper pair plus a cfg-guarded call
site around your existing plugin setup (use your own package name
in place of `my_game`):

```rust
#[cfg(feature = "playtest")]
fn default_plugins() -> bevy_playtest::PlaytestDefaultPlugins {
    bevy_playtest::PlaytestDefaultPlugins
}
#[cfg(not(feature = "playtest"))]
fn default_plugins() -> bevy::DefaultPlugins {
    bevy::DefaultPlugins
}
```

Use `.add_plugins(default_plugins().set(...))` where you had
`DefaultPlugins`, and — before `.run()` — a cfg-guarded block for
the takeover plugin:

```rust
    #[cfg(feature = "playtest")]
    app.add_plugins((bevy_playtest::PlaytestPlugin,));
```

The asymmetric helper keeps `cargo clippy` clean (a `-> ()` arm trips
`unused_unit`/`unit_arg`).

**3. `tests/playtest.rs`** — the whole file, no scenario needed:

```rust
#[test]
fn playtest_battery() {
    bevy_playtest::battery::run_and_expect_clean(
        env!("CARGO_BIN_EXE_my_game"),
        bevy_playtest::battery::BUILTIN_BATTERY,
    );
}
```

Run it:

```
$ cargo test
running 1 test
test playtest_battery ... ok

test result: ok. 1 passed; 0 failed
```

That `ok` is a verdict, not a formality: for the battery's duration
(~20 s of game time) a seeded bot explored your game while every
oracle watched — and nothing fired. When something does, the test
prints the findings (rule, tick, entities involved) instead.

Progress is watched too, but the battery doesn't fail on it — and
since the battery doesn't declare what progress means for your game,
it stays silent about it (a rules audit demoted the old advisory
notes as noise). To make progress watched and stalls fail the test,
pass a scenario file instead of `BUILTIN_BATTERY` that names the
reflected resources holding your game's progress; the
[reference](docs/reference/README.md) explains how.

Under [Bazel](docs/how-to/under-bazel.md) instead of cargo, the
binary is located through runfiles, not `CARGO_BIN_EXE`.

## What watches a run

The built-in battery runs the explorer bot (`bot.type: "explorer"`):
it observes the game's reaction to each action and aims at your game's
real input surface — a milliseconds source scan feeds the keys, chords
and pads your sources mention as its `code` evidence tier, the takeover
enumerates clickable widgets as they appear, the `input-readers`
feature reads Leafwing Input Manager `InputMap` bindings (and enhanced
input bindings) by reflection, and archetypes that react to clicks are
learned as targets. The scripted bot (`bot.type: "scripted"`) remains
for explicit authored input in targeted scenarios and failure minimization.
Details in the
[report reference](docs/reference/report.md) and
[declare your actions with Leafwing Input
Manager](docs/how-to/declare-actions-leafwing.md).

How much the bot actually explores is measured, not asserted: each
fixture game has committed, falsifiable reach targets, and on the
committed baseline the default bot reaches every required target on
20/20 seeds — the per-target table lives in
[exploration targets](docs/explanation/exploration-targets.md).

The oracles watching every run:

- **NaN transforms** — any non-finite `Transform.translation` fails.
- **Runaway geometry** — an entity outside the default ±1000 box on
  x/y/z that keeps moving away for 0.5 s fails; far-but-static level
  geometry is not flagged (declare bounds for strict per-axis
  checks).
- **Frozen world** — no entity movement across the liveness grace
  window (default 2 s) fails; catches soft-locks.
- **Progress heartbeat** — a world that churns without any
  game-verifiable state evolving for 8 s. It fails as
  `stalled_progress` only when the scenario declares what progress
  means (`markers`, `include_paths` or `require_surface` under
  `liveness.progress`); an undeclared scenario is silent. A scenario
  that declares progress but watches an empty surface gets the
  warn-only `progress_surface_empty` note (reported, never gating).
- **Panics** — captured into the report, status Crash.
- **Logs** — ERROR fails; WARN is informational (escalatable via
  `strict_warnings`); lost or unavailable capture makes a
  log-gated run `Inconclusive`.
- **Vacuity guard** — a run where nothing observable ever existed
  (no `Transform`- or UI-bearing entity at any point) fails loudly
  instead of passing green: a Pass
  that proved nothing is the worst outcome, never a convenience.

Authored scenarios can add gameplay-semantic rules — respawns
inside the danger zone, bodies stacked on one point, guests queuing
forever, combos wiped at the buzzer — declared in a small JSON
grammar, read by reflection over the types your game already
registers: `component_check`, `resource_check`,
`stagnant_resource`, `response`, `nodes_in_bounds`,
`pairwise_separation`, `tracks`, and `dangling_entity_ref`. Any
component-selecting side can take a union:
`with_component_any` names several marker components and judges
the combined set — including `cross_population_only` for
pairwise rider-vs-props worlds. Full semantics — and each
rule's honest boundaries — in
[the invariants reference](docs/reference/scenario-schema.md#invariants).
For the union grammar see
[union selectors](docs/reference/scenario-schema.md#union-selectors-with_component_any).

Honesty is enforced in both directions: a rule that watched nothing
fails as `vacuous_invariant` instead of passing green, and passing
runs state what they proved (`held_invariants`, `finding_summary`). Every advertised detection is paired with a CI
test that plants that fault — see [how the harness proves
itself](docs/explanation/how-the-harness-proves-itself.md) — and
every strict JSON example in the reference docs is parsed and
validated against the current grammar in CI, so those examples
cannot rot silently.

The committed [oracle benchmark](benchmark/README.md) is historical:
revision 2b29995, archived fixtures. 14/40 planted mutations produced
a qualifying gating finding; 10/35 excluding the harness's own litmus
fixture. Not a measure of current sensitivity or of false-alarm
probability on other games. Missed bugs are classified
(`exploration_gap`, `oracle_gap`, `indeterminate`, `error`) rather
than hidden.

## Going further

- **Target a specific situation** with authored scenarios (data
  files referenced from the same helper): the
  [scenario reference](docs/reference/scenario-schema.md) and
  [script keys](docs/how-to/how-to-script-keys.md).
- **Prove a failure reproduces**, then fix it without guessing:
  [prove a bug before fixing
  it](docs/how-to/how-to-prove-then-fix-a-real-bug.md) — the
  RED → fix → flip loop.
- **Shrink a reproducer to its essentials** when a fat failure log
  buries the actual inputs: the
  [failure minimizer](docs/how-to/how-to-shrink-a-failure.md)
  delta-debugs the recorded stream down to a minimal, replayable
  key list — or refuses loudly when the failure is not
  input-reproducible.
- **Seed world state** before the harness takes over — plant
  resources, spawn entities, patch `Name`-selected targets with
  [ensure](docs/how-to/how-to-seed-world-state.md); the report
  discloses every planted entry.

## How in-process takeover works

When `BEVY_PLAYTEST_SCENARIO` is set, your binary becomes its own
headless playtest runner (exit codes: 0 Pass, 1 GameFailure, 2 Crash,
3 ConfigRejected, 4 Inconclusive). Rejected scenarios exit 3 with a
`ConfigRejected` report. A report is written on every exit path the
takeover controls; a child that dies without one is classified by the
parent. Without the env var the plugin is inert — in the
recommended integration this mode only exists in playtest-enabled
builds, so normal and release builds contain zero bevy_playtest
code.

One ordering rule, and it is the only silent failure in the setup:
add `PlaytestPlugin` **after** any plugin group that sets a runner
(the runner swap is last-set-wins; added early it is inert without
a word). Similarly, if `bevy::DefaultPlugins`' `LogPlugin` is added
before `PlaytestPlugin`, its tracing subscriber claims the
process-global slot first and log capture is off for the run — the
harness warns and the report says `log_capture_available: false`
rather than pretending it listened — remedies in
[lost log capture](docs/how-to/how-to-handle-lost-log-capture.md).
Using `PlaytestDefaultPlugins`
(as above) avoids both by construction. Known limitation: rendering
is kept alive (headless ≠ GPU-less; see
[GPU-less CI hosts](docs/how-to/headless-ci-gpu.md)), so visual
assertions are not among the oracles.

## Caveats

- **Seeds:** the default scheduler makes no seed-based choices given
  the same observed state and history. The Linux shim (currently on by
  default in battery runs) can vary calls to the intercepted
  `getrandom` symbol.
- **Time:** simulation time is stepped by 1/tps per update (the first
  update of a fresh clock may observe zero delta); OS wall clock,
  async tasks and the render thread are not controlled.
- **Release purity**: the feature activates for any test build.
  Enforce the clean-bin contract in CI:
  `cargo tree -e normal | grep -q "bevy_playtest v" && echo LEAK`.
  Why the pattern works: [the self-dev-dependency
  pattern](docs/explanation/why-the-self-dev-dependency-pattern.md).
- One `run_scenario` at a time per process; concurrent calls are
  rejected, not queued (see [call `run_scenario`
  directly](docs/how-to/how-to-run-a-scenario-in-process.md)).
- Panics during the run land in the report; panics before the run
  starts propagate to the caller.
- Games with known findings can pin them instead of failing:
  [reproduce a failure](docs/how-to/how-to-reproduce-a-failure.md).

Full documentation: [tutorial](docs/tutorial/) (step by step) ·
[how-to guides](docs/how-to/) · [reference](docs/reference/) ·
[explanation](docs/explanation/) (design rationale).
