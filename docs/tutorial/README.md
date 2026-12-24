# Tutorial: your first playtest in 5 minutes

In this tutorial we'll take a Bevy game from nothing to a green
playtest report. Along the way we'll add the harness to the game's
`Cargo.toml`, wire up a cfg-gated helper and plugin block, write a test
that runs the built-in battery, and watch a bot play the game while
oracles check it. By the end you'll have a repeatable playtest you can extend.

This basic exploratory path touches three files — `Cargo.toml`,
`src/main.rs`, `tests/playtest.rs` — needs no scenario or game-side
witness to start, and compiles to zero bevy_playtest code in normal and
release builds. The stronger journey-contract path, which checks
game-owned gameplay milestones and input consumption, does require a
small cfg-gated contract in game code; see [write a required
journey](../how-to/write-a-journey.md).

## 1. Add the dependency (self-dev-dependency pattern)

We keep `cargo build --release` free of any bevy_playtest code while
letting plain `cargo test` run our playtests. First add the harness as
an optional dependency. This picks the latest release, built for Bevy
0.20; on an older Bevy, pick the matching release with
`cargo add bevy_playtest@<version> --optional`:

```
cargo add bevy_playtest --optional
```

`cargo add --optional` may name the generated feature after the
dependency (`bevy_playtest`) rather than the documented `playtest`;
rename or remove that generated feature so the `[features]` entry below
is the one used.

Then open `Cargo.toml` and add the self-dev-dependency that activates
it only for test builds:

```toml
[dev-dependencies]
# Self-dependency: activates our own `playtest` feature only for
# test builds. Normal & release builds stay clean.
my_game = { path = ".", features = ["playtest"] }

[features]
playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
```

(use your own package name in place of `my_game`)

The whys of this pattern — and the `cargo package` wrinkle where an
unpacked archive loses the auto-activation — are covered in
[why the self-dev-dependency pattern](../explanation/why-the-self-dev-dependency-pattern.md).

## 2. Wire the plugin (a cfg'd helper and plugin block)

Open `src/main.rs`. We don't extract a `build_app()` or touch
`WinitPlugin` — instead we add a cfg-gated helper around our existing
plugin setup. Replace your `DefaultPlugins` wiring with:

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
`DefaultPlugins`, and add the takeover plugin in a cfg-guarded block
before `.run()` (after the group — the runner swap is last-set-wins):

```rust
    #[cfg(feature = "playtest")]
    app.add_plugins((bevy_playtest::PlaytestPlugin,));
```

The asymmetric helper keeps `cargo clippy` clean (a `-> ()` arm trips
`unused_unit`/`unit_arg`).

`PlaytestDefaultPlugins` is a pass-through to `DefaultPlugins` normally,
and swaps to a headless runner when `BEVY_PLAYTEST_SCENARIO` is set.
Without the feature, plain `cargo build` compiles our original plugin
graph unchanged — zero bevy_playtest code ships.

## 3. Write the test

Create a file at `tests/playtest.rs` — commit this file; per-game
assertions live here. The whole file, no scenario needed:

```rust
// tests/playtest.rs
#[test]
fn playtest_battery() {
    bevy_playtest::battery::run_and_expect_clean(
        env!("CARGO_BIN_EXE_my_game"),
        bevy_playtest::battery::BUILTIN_BATTERY,
    );
}
```

(again, replace `my_game` with your package name)

That's it — no scenario file, no bevy_playtest code in the game logic.
The harness provides a built-in battery scenario (`BUILTIN_BATTERY`)
that drives the explorer bot (keys, mouse and gamepad actions chosen
from the game's real input surface) while oracles watch.

## 4. Run it

With the wiring in place, run:

```bash
$ cargo test
running 1 test
test playtest_battery ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

That `ok` is a verdict, not a formality: for the battery's duration a
seeded bot pressed keys in your game while NaN checks, declared bounds
checks, panic capture and log capture all watched — and no gate fired.
Had something gone wrong, the test would print the violation list
instead — non-finite transform, declared-bound failure, crash, or ERROR
log, each with the tick and entities involved; advisory diagnostics
(runaway geometry, frozen world) ride a separate `diagnostics` list and
never fail the run.

The battery gates out of the box:
- **Non-finite transforms** — any non-finite value in any of the ten
  local `Transform` floats (translation, rotation, scale) → Fail,
  checked on the settled final frame after every update
- **Declared milestones and invariants** — bounds gate per axis through
  a declared `nodes_in_bounds` invariant on the selected actor set
  (gating, including the final frame)
- **Panic capture** — crash → Crash
- **Log capture** — ERROR → Fail, WARN → informational; lost or
  unavailable capture makes a log/panic-gated run `Inconclusive`
  (Crash outranks)
- **Vacuity guard** — if no entity with a `Transform` (or, under
  takeover, a `UiTransform`) existed at any point during the run, a Pass
  proves nothing; it fails loudly instead (the criterion is any-frame,
  so a game whose entities despawn before the end is not flagged)
- **Progress heartbeat** — a world that keeps churning while none of
  the game's own state evolves → silent in the battery (the battery
  declares no progress expectation, so the demoted progress oracle
  says nothing)

Advisory diagnostics (reported under `diagnostics`, never gating):
- **Runaway geometry** — an entity outside the ±1000 box (widened per
  axis by declared `nodes_in_bounds` boxes) that keeps moving away
- **Frozen world** — no entity movement across the liveness grace
  window
- **Explorer coverage** — explored places, candidates and input kinds

The battery doesn't fail on the progress heartbeat: without knowing
what progress means for our game, it can't tell a dead game from a
quiet stretch, so it stays silent. To
make a stall fail, a scenario file names the reflected resources
holding the game's progress; the [reference](../reference/README.md)
explains how.

## 5. Make it repeat

Same seed → same bot behavior given the same observed state. A same-seed
rerun is an attempt to reproduce a failure, not a guarantee, so when a
failure appears we leave the seed alone and re-run while debugging, but
do not assume the verdict must recur.

Bot input itself is deterministic by construction (authored scripted
timelines or the explorer scheduler), while unseeded game RNG, wall-clock
reads, OS entropy, async/render threads, and unordered iteration are not
controlled by the bot seed. The default scheduler makes no seed-based
choices given the same observed state and history. On Linux the
deterministic `getrandom` shim is opt-in (off by default; enable with
`BEVY_PLAYTEST_DETRNG_ENABLE=1`), and even when enabled determinism is
guaranteed only for the main-thread `getrandom` sequence; other threads
share a seeded stream whose interleaving can vary, so an unchanged game
can still produce a different verdict. The harness does not currently certify
determinism; see
[deterministic boot](../reference/deterministic-boot.md) for causes and
game-side fixes.

Every bot is seeded internally, so declaring nothing is sufficient for
the battery's default bot. When you need a specific seed, declare one in
an authored scenario (see step 6 below).

## 6. Author your own scenario (optional)

When the battery isn't specific enough, author a scenario file. Create
a directory at `playtests/` (or whatever suits your layout) and drop a
JSON file in it (shown here as `playtests/menu.json`):

```json
{
  "name": "menu-smoke",
  "bot": { "type": "explorer", "seed": 42 },
  "duration_s": 10.0,
  "invariants": [
    { "name": "bounds", "rule": "nodes_in_bounds", "max_x": 960.0, "max_y": 540.0 }
  ]
}
```

Every invariant needs a unique `name` and a `rule`. Bounds are per-axis
(`min_x`/`max_x`/`min_y`/`max_y`, plus `min_z`/`max_z` if your game moves
in three dimensions), not a single box. Beyond bounds, two authored-intent
rules check reflected resources — game-wide singletons like scores,
economies and cooldowns: `resource_check` asserts a predicate on a
numeric field (always, or `eventually_s` within a deadline), and
`stagnant_resource` catches livelocks — a watched field that stops
changing for more than `window_s` of a driving clock's advance (think: a
scoreboard frozen at 0-0 while the match clock keeps ticking).

Reference it from the same helper:

```rust
#[test]
fn menu_scenario() {
    bevy_playtest::battery::run_and_expect_clean(
        env!("CARGO_BIN_EXE_my_game"),
        "playtests/menu.json",
    );
}
```

The explorer narrows its surface through `bot.raw_surface`; opting out
of mouse clicks is `"mouse_buttons": []`, and `"keys": []` narrows it to
mouse-only. See the
[scenario reference](../reference/scenario-schema.md) for the full JSON schema,
and [scripted input](../how-to/how-to-script-keys.md)
for scripted input.

## Wrap-up

We now have a playtest that any contributor can run with plain
`cargo test`, with deterministic bot inputs, and that fails loudly the
moment the game misbehaves.

When you're ready for the next step — the exact JSON fields, scripting
input, or the reasoning behind the design — the
[how-to guides](../how-to/), [reference](../reference/) and
[explanation](../explanation/) are the places to go.
