# bevy_playtest

A playtesting harness for Bevy games. Drive your game headlessly with
scripted inputs or an exploratory bot, check the outcomes or exact
gameplay milestones you declare, and fail `cargo test` with a readable
report. A same-seed rerun is an attempt to reproduce a reported failure,
not a guarantee: bot input is deterministic given the same observed state
and history, but unseeded game RNG, wall clock, OS entropy, async/render
threads, and unordered iteration can still differ (see
[deterministic boot](docs/reference/deterministic-boot.md), including the
opt-in Linux `getrandom` shim caveat). The harness reports what it observed
and what it did not observe, not a playability certificate.

There are two adoption paths, with different requirements and claims:

1. **Basic exploratory path (no game hooks).** Add an optional dependency
   and a cfg-guarded plugin, then run the built-in battery. No game-side
   witness or scenario is required: the bot reads your game's own sources
   and registered types to find out what to press, and built-in oracles
   watch panics, ERROR logs, non-finite transforms, and vacuity. This path
   touches three files and compiles to zero bevy_playtest code in normal
   and release builds.
2. **Journey-contract path (stronger gameplay gate).** Declare a required
   journey whose milestones come from game-owned state: the game exposes a
   reflected numeric witness resource and records input consumption in the
   real system that consumes the command, both under `cfg(feature =
   "playtest")`. Scripted input is then checked against those witnesses,
   with passive / wrong-key / broken-movement controls. This path requires
   a small, explicit contract in game code; see [write a required
   journey](docs/how-to/write-a-journey.md).

```mermaid
flowchart LR
    S["Scenario JSON\n(or built-in battery)"] --> B["Seeded bot\nkeys, clicks, motion"]
    B --> G["Your game\nheadless, in-process"]
    G --> O["Gates + diagnostics\nNaN, panics, logs, invariants,\nrunaway, frozen world"]
    O --> R["PlaytestReport\nviolations, diagnostics,\nevidence (JSON / JUnit XML)"]
```

## Quick start (basic exploratory path)

> **Worktree writes:** battery children run in your current checkout,
> like `cargo run`. Checkout-relative writes (saves, config, logs) persist
> in your worktree and may affect later or parallel runs. Fresh `HOME` and
> XDG directories isolate platform-profile paths, not relative writes.

**1. `Cargo.toml`** — add the harness as an optional dependency. This
picks the latest release, built for Bevy 0.20; on an older Bevy, pick the
matching release with `cargo add bevy_playtest@<version> --optional`:

```
cargo add bevy_playtest --optional
```

`cargo add --optional` may name the generated feature after the
dependency (`bevy_playtest`) rather than the documented `playtest`;
rename or remove that generated feature so the `[features]` entry below
is the one used.

Then add the self-dev-dependency that activates it only for test builds:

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
oracle and diagnostic watched — and no gate fired. When something does, the test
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
for explicit authored input in targeted scenarios and (with the
opt-in `minimize` feature) failure minimization.
Details in the
[report reference](docs/reference/report.md) and
[declare your actions with Leafwing Input
Manager](docs/how-to/declare-actions-leafwing.md).

How much the bot actually explores is measured, not asserted: each
fixture game has committed, falsifiable reach targets, and on the
committed baseline (commit `7d10a75`) the default bot reaches every
required target on 20/20 seeds — the per-target table lives in
[exploration targets](docs/explanation/exploration-targets.md).

What watches a run, split into **gates** (they can fail the run) and
**diagnostics** (reported under `diagnostics`, never gating):

**Gates:**

- **Panics** — captured into the report, status Crash.
- **ERROR logs** — ERROR fails; WARN is informational (escalatable via
  `strict_warnings`); lost or unavailable capture makes a
  log-gated run `Inconclusive`.
- **Non-finite transforms** — any non-finite value in any of the ten
  local `Transform` floats (translation, rotation, scale) fails, checked
  on the settled final frame after every update.
- **Declared milestones and invariants** — authored `resource_check`,
  `component_check`, `nodes_in_bounds`, `stagnant_resource`,
  `pairwise_separation`, `response`, `tracks` and `dangling_entity_ref`
  checks. Bounds gate per axis through a declared `nodes_in_bounds`
  invariant on the selected actor set (`min_x`/`max_x`/`min_y`/`max_y`/
  `min_z`/`max_z`), not through a global heuristic.
- **Progress heartbeat** — a world that churns without any
  game-verifiable state evolving for 8 s. It fails as
  `stalled_progress` only when the scenario declares what progress
  means (`markers`, `include_paths` or `require_surface` under
  `liveness.progress`); an undeclared scenario is silent. A scenario
  that declares progress but watches an empty surface gets the
  warn-only `progress_surface_empty` note (reported, never gating).
- **Vacuity guard** — a run where nothing observable ever existed
  (no `Transform`- or UI-bearing entity at any point) fails loudly
  instead of passing green: a Pass
  that proved nothing is the worst outcome, never a convenience.

**Diagnostics (advisory only, reported under `diagnostics`):**

- **Runaway heuristic** — an entity outside the ±1000 box (widened per
  axis by any declared `nodes_in_bounds` box) that keeps moving away for
  0.5 s. This is a world-scale heuristic: it is reported for visibility
  and never gates; declare a per-axis `nodes_in_bounds` invariant for
  strict gating.
- **Frozen world** — no entity movement (or visible UI change, under
  `takeover`) across the liveness grace window (default 2 s). Reported
  as a soft-lock diagnostic; it never gates.
- **Explorer coverage** — places, candidates and input kinds explored,
  reported in the summary and report evidence; never gates.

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

The committed [oracle benchmark](benchmark/README.md) baselines were
regenerated from a full `workflow_dispatch` run at merge commit 2169f3e
(2027-01-02): 7/42 oracle, 2/2 authored registered scenarios, 9/42
combined recall; every generic-oracle catch is of the NaN/panic/
system-error class, and every behavioral/logic bug escaped the generic
oracle. The misses of the generic-oracle battery (8 `oracle_gap`, 3
`exploration_gap`, 23 `indeterminate`, 1 `starved` — two of them, the
`demon_stack` targets, are caught by their authored scenarios) and the
recall levers they expose are
detailed in [the oracle benchmark](benchmark/README.md). This recall is
measured on the benchmark fixtures and planted bugs only — not a measure
of sensitivity or false-alarm probability on other games. The historical
14/40 (10/35 excluding the harness's own litmus fixture) recall figure
is attributed to revision 2b29995 and is no longer the committed
baseline. The v0.52 external-game validation evidence measures
clean-control/false alarms only; it is separate from this recall
measurement. See the [oracle benchmark](benchmark/README.md) for the
durable evidence boundaries and missed-bug classifications.

## Going further

- **Target a specific situation** with authored scenarios (data
  files referenced from the same helper): the
  [scenario reference](docs/reference/scenario-schema.md) and
  [script keys](docs/how-to/how-to-script-keys.md).
- **Prove a failure reproduces**, then fix it without guessing:
  [prove a bug before fixing
  it](docs/how-to/how-to-prove-then-fix-a-real-bug.md) — the
  RED → fix → flip loop.
- **Shrink a reproducer to its essentials** (quarantined, opt-in):
  enable the non-default `minimize` feature, then the
  [failure minimizer](docs/how-to/how-to-shrink-a-failure.md)
  delta-debugs the recorded stream down to a minimal, replayable
  key list — or refuses loudly when the failure is not
  input-reproducible. Its signature matching has known limitations;
  see the reference.
- **Seed world state** before the harness takes over (quarantined,
  opt-in): enable the non-default `ensure` feature to plant
  resources, spawn entities, patch `Name`-selected targets with
  [ensure](docs/how-to/how-to-seed-world-state.md); the report
  discloses every planted entry. No required journey uses it.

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
  the same observed state and history. On Linux the deterministic
  `getrandom` shim is **opt-in** (off by default; enable with
  `BEVY_PLAYTEST_DETRNG_ENABLE=1`); when enabled it can vary calls to
  the intercepted `getrandom` symbol, and a marker file verifies the
  shim was actually called.
- **Quarantined features:** `ensure`, `minimize`, and
  `captures`/`screen`/`render` are non-default opt-in features. They
  are never in the battery or required test selection; required CI uses
  the explicit core feature set, while scheduled opt-in jobs compile all
  features as a compatibility guard and run their tests. Captures add a
  cloned camera and GPU-readback machinery, so treat them as separate
  evidence, not part of the core verdict.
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

CI is split into a fast required merge gate (fmt/clippy, core harness tests,
release purity and the synthetic journey quartet) and non-required scheduled
coverage (full explorer suite, captures/GPU content, broad fixtures,
benchmark and evaluation, all-features compatibility); see
[CI workflows](docs/dev/ci.md).
