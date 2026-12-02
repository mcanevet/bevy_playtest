# bevy_playtest

A playtesting harness for Bevy games. A deterministic bot plays your
game while oracles watch for NaN propagation, runaway transforms,
soft-locks, panics and error spam — and fail a plain `cargo test` the
moment any of them fires.

The bot reads your game's own sources and running world to find out
what to press — no test hooks, no contract in game code. Every
verdict is backed by per-frame state fingerprints, so a reported
failure replays bit-exactly.

**Doctrine: zero friction.** The recommended integration touches three
files — `Cargo.toml`, `src/main.rs`, `tests/playtest.rs` — needs no
scenario to start, and compiles to zero bevy_playtest code in normal
and release builds.

**Documentation:** [tutorial](docs/tutorial/) · [how-to guides](docs/how-to/) ·
[reference](docs/reference/) · [explanation](docs/explanation/) ·
[how the harness proves itself](docs/explanation/how-the-harness-proves-itself.md)
(every advertised detection is paired with a test that plants that fault)

## Quick start: a playtest in three files

**1. `Cargo.toml`** — optional dependency plus the self-dev-dependency
that activates it only for test builds:

```toml
[dependencies]
bevy_playtest = { version = "0.24", optional = true }

[dev-dependencies]
# Self-dependency: activates our own `playtest` feature only for
# test builds. Normal & release builds stay clean.
my_game = { path = ".", features = ["playtest"] }

[features]
playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
```

**2. `src/main.rs`** — a cfg'd plugin-picker helper plus a cfg-guarded
call site around your existing plugin setup (use your own package
name in place of `my_game`):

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

then use `.add_plugins(default_plugins().set(...))` where you had
`DefaultPlugins`, and — before `.run()` — a cfg-guarded block for
the takeover plugin:

```rust
    #[cfg(feature = "playtest")]
    app.add_plugins((bevy_playtest::PlaytestPlugin,));
```

The asymmetric helper keeps `cargo clippy` clean (a `-> ()` arm trips
`unused_unit`/`unit_arg`). The one ordering rule: add `PlaytestPlugin`
**after** any plugin group that sets a runner — the runner swap is
last-set-wins, and added early it is silently inert.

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

That `ok` is a verdict, not a formality: for the battery's duration a
seeded bot typed and clicked through your game while every oracle
watched — and nothing fired. When something does, the test prints the
findings (violation, tick, entities involved) instead.

Under [Bazel](docs/how-to/under-bazel.md) instead of cargo, the binary
is located through runfiles, not `CARGO_BIN_EXE`.

## What the battery does

The built-in battery runs the chaos bot in **explore** mode — keys and
mouse clicks at 10 Hz — while the oracles watch: non-finite transforms,
runaway geometry, a frozen world, panics, ERROR logs, and a vacuity
guard that refuses to pass a run nothing was observable in. Same seed →
same inputs → same bot behavior; enable
[replay verification](docs/how-to/how-to-prove-a-scenario-is-deterministic.md)
to prove it per run (the scenario runs twice; fingerprints must match
bit-exactly). Full mechanics in the
[scenario reference](docs/reference/scenario-schema.md); game-side
randomness boundaries in [deterministic boot](docs/reference/deterministic-boot.md).

To target a specific situation, authored scenarios are data files
referenced from the same helper — see the
[scenario reference](docs/reference/scenario-schema.md) and
[script keys instead of chaos](docs/how-to/how-to-script-keys-instead-of-chaos.md).
When a playtest failure turns out to be a real defect, the loop for
fixing it without guessing is
[prove a bug before fixing it](docs/how-to/how-to-prove-then-fix-a-real-bug.md).

Out of the box the bot already aims at your game's real input
surface: a milliseconds source scan replaces the default
WASD+arrows chaos keys with the `KeyCode`s your sources actually
mention, the `ui-surface` feature enumerates clickable widgets as
they appear, and the `lw-reader` feature reads Leafwing Input
Manager `InputMap` bindings by reflection (declared-but-dead
wiring raises a finding). Details in the
[report reference](docs/reference/report.md) and
[declare your actions with Leafwing Input
Manager](docs/how-to/declare-actions-leafwing.md).

## Judgement rules

Beyond engine-level rot (NaNs, soft-locks, panics, runaway
geometry), authored scenarios can check gameplay semantics —
respawns inside the danger zone, bodies stacked on one point,
guests queuing forever, tunneling through rails — declared in a
small JSON grammar, read by reflection over the types your game
already registers. No test hooks. Rules: `component_check`,
`resource_check`, `stagnant_resource`, `growing_since`,
`response`, `stays`, `declared_reset`, `entity_stagnation`,
`pairwise_separation`, `spawn_safety`, `forbidden_region`,
`entity_containment`, `tracks`, `eventually_enters`,
`occupancy_cap`
(warn-only) — full semantics
and honest boundaries in [the invariants
reference](docs/reference/scenario-schema.md#invariants).

Honesty is enforced in both directions: a rule that watched nothing
fails as `vacuous_invariant` instead of passing green, and passing
runs state what they proved (`held_invariants`, `finding_summary`,
`replay_verified`).

The rules are litmus-tested on hand-authored fixtures (`demon_stack`,
`known_answer`) and a real-world game port (`thetawave`); see the
[fixture references](docs/reference/README.md).

## How in-process takeover works

When `BEVY_PLAYTEST_SCENARIO` is set, your binary becomes its own
headless playtest runner (exit codes: 0 Pass, 1 Fail, 2 Crash, 3
config error). Without the env var the plugin is inert, and in the
recommended integration this mode only exists in playtest-enabled
builds — normal and release builds contain zero bevy_playtest code.
`PlaytestDefaultPlugins` drops `WinitPlugin` under the takeover env
vars (see [why disable winit](docs/explanation/why-disable-winit.md)).
Known limitation: rendering is software-only, so visual assertions do
not apply.

## Caveats

- **Release purity**: the feature activates for any test/example/bench
  build. Enforce the clean-bin contract in CI:
  `cargo tree -e normal | grep -q "bevy_playtest v" && echo LEAK`.
  Why the pattern works, its bin-only-game and `cargo package`
  wrinkles: [why the self-dev-dependency
  pattern](docs/explanation/why-the-self-dev-dependency-pattern.md).
- **Log capture** needs `PlaytestPlugin` added before the game's
  `LogPlugin`; if the race is lost the report says so
  (`log_capture_available: false`), never a fake green — see
  [lost log capture](docs/how-to/how-to-handle-lost-log-capture.md).
- One `run_scenario` at a time per process; concurrent calls are
  rejected (`ScenarioError::Rejected`), not queued.
- Panics during the run land in the report; panics before the run
  starts propagate to the caller.
- **Headless CI**: takeover drops `WinitPlugin`, not `RenderPlugin` —
  camera-bearing games still need a GPU adapter:
  [GPU-less CI hosts](docs/how-to/headless-ci-gpu.md).
- Games with known findings can pin them instead of failing:
  [pinning](docs/how-to/how-to-reproduce-a-failure.md).

See the [docs](docs/README.md) for the full guides.
