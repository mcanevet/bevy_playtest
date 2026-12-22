# Deterministic boot

How to make a game's boot deterministic so playtests reproduce.
The harness does not currently certify determinism (`verify_replay`
was withdrawn); only the game can remove nondeterminism. This page
explains the usual causes and game-side fixes.

## The one-line fix: read your seed from the environment

A deterministic boot needs the game's random state to be identical
across processes. The pattern:

```rust
// One line, somewhere in your plugin setup, before any randomness
// is drawn.
let seed: u64 = std::env::var("MY_GAME_SEED")
    .ok()
    .and_then(|s| s.parse().ok())
    .unwrap_or(0xC0FFEE);
```

The harness does not set this variable for you and does not define a
canonical name — the point is simply that the value comes from the
environment (per-process, inspectable, overridable) rather than from
`from_entropy()`/system entropy sources, which differ across every
process launch and make every run unique.

Concretely, wherever the game creates a PRNG resource at boot:

```rust
use rand::{SeedableRng, rngs::StdRng};

app.insert_resource(MyRng(StdRng::seed_from_u64(seed)));
```

The harness's own bots are deterministic by construction: scripted inputs
are authored at fixed frames and the explorer scheduler is a pure
function of observed state. The scenario's `bot.seed` is the seed the
battery's opt-in deterministic OS-randomness shim applies to the game
process when enabled (and the seed override seed sweeps vary), not a
hidden bot draw stream.

## What unseeded RNG does to your results

Nothing in the harness *fails* on an unseeded game RNG. What happens
is quieter and worse: the run **degrades**.

- Two runs of the same scenario can diverge under unseeded game RNG
  (wall clock, randomness, or unordered iteration). The withdrawn
  `verify_replay` field used to compare two builds and report
  `replay_divergence`; it is rejected now and does not certify
  determinism.

The remediation for unseeded RNG is the seed line above (plus, for the
other canonical causes: a fixed virtual time instead of wall-clock
reads, and avoiding unordered-iteration-dependent state).

## Common causes beyond the message

The harness does not classify nondeterminism beyond reporting what
it observed; these are frequent culprits from experience, not
harness-detected categories:

- **Persisted external state** — a game that reads or writes state
  outside the process (a save file, a cache) boots differently on the
  second run even with identical code and seed. Delete or isolate the
  state between runs (the thetawave fixture keeps its sqlite storage
  plugin off by default for exactly this reason).
- **Network sockets** — anything opening real sockets at boot pulls
  peer identity, latency, and external responses into the boot
  digest. Make network subsystems opt-in at boot so the playtested
  build does not dial out.

## The Linux `getrandom` shim, and what it does not cover

On Linux the deterministic-randomness shim is **opt-in** and off by
default. Set `BEVY_PLAYTEST_DETRNG_ENABLE=1` in the battery parent's
environment to preload the tiny shim (`LD_PRELOAD`) whose
`getrandom()` is seeded from the scenario seed, making the game's
OS-seeded randomness repeatable across runs. Honest boundaries:

- **Coverage** — callers going through libc's `getrandom`: the
  `getrandom` crate 0.3+, hence `rand::rng()` (rand 0.9+) and ahash.
- **Not covered** — `getrandom` 0.2 (raw syscall), `/dev/urandom`
  readers, glibc `arc4random`, and clock-based seeds; those keep
  breaking replay despite the shim.
- **Main thread only** — determinism is guaranteed on the main
  thread (where game systems run under the takeover's
  single-threaded executor); other threads share a seeded stream
  whose order depends on thread timing.
- **Deliberate exclusion** — the shim affects anything else in the
  game process that asks the OS for randomness, networking crypto
  included, so it is test-build-only by construction;
  `BEVY_PLAYTEST_DETRNG_DISABLE=1` opts the battery out.
- **Honest reporting + marker proof** — the battery sets a marker
  path; the shim writes that marker on its first `getrandom()` call.
  The report's `randomness` field says interception happened only when
  the marker exists; otherwise it says why not (default opt-in off,
  platform not supported, disabled, a shim that failed to build, or
  loaded-but-never-called — in-process runs simply leave the field
  absent). A shim build failure (cross builds with a custom target
  linker may fail the plain-`rustc` build) leaves the run proceeding
  without interception.
