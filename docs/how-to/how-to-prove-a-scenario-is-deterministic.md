# Prove a scenario is deterministic

The scenario's seed makes a single run reproducible; it does not prove
the *game* is deterministic. `"verify_replay": true` does: it runs the
scenario twice against freshly built apps and compares per-frame
fingerprints (per-frame world state).

```json
{
  "bot": { "type": "explorer", "seed": 42 },
  "duration_s": 10.0,
  "single_threaded": true,
  "verify_replay": true
}
```

One constraint:

- **Requires `single_threaded: true`** (the default) — multithreaded
  system order is not stable enough to fingerprint.

On divergence, the report fails with `replay_divergence` and the first
frame where the two passes disagreed — the signature of hidden
nondeterminism (unseeded game RNG, wall-clock reads, iteration-order
dependencies). The
[deterministic boot reference](../reference/deterministic-boot.md)
explains the usual causes and the game-side fixes.

### Asynchronous startup loads (the settle prelude)

A common replay-divergence class is NOT hidden nondeterminism but an
asynchronous startup: asset loads complete at IO-scheduling speed, so
one pass reaches recorded frame 0 with the world constituted and the
other without it. Page-cache warming hides it on your machine and CI
rediscovers it. The opt-in fix is the settle prelude:
`"settle_assets": true` pauses recording until the game marks
`bevy_playtest::PlaytestSettleReady` (or the wall-clock
`settle_deadline_s` hard-fails the run — never a silent pass):

```json
{
  "bot": { "type": "scripted", "key_presses": [{ "key": "KeyW", "frame": 30 }] },
  "duration_s": 10.0,
  "settle_assets": true,
  "verify_replay": true
}
```

Know what it does and does not guarantee:

- Zero-delta settle updates freeze Bevy `Time` — NOT the number of
  updates, wall clocks (`Instant::now`), or audio-device clocks. The
  readiness hook is the game's assertion that running arbitrarily many
  zero-delta updates on its partially-loaded world is safe and
  idempotent (or that gameplay is gated on its own readiness state).
- Settle is startup-only: mid-run streaming loads still diverge.
- Spawn ORDER is not settled: concurrent loads complete in
  IO-scheduling order, so entity IDs, `Children` order and
  iteration-order-sensitive game logic can still diverge. Games that
  need entity-keyed determinism should load/instantiate in a
  deterministic order or key behavior on stable identifiers.
- A startup hang is caught only by the settle deadline (cooperative:
  checked between settle updates), not by the frame-based liveness
  oracles, which start at recorded frame 0.

Full semantics, hard rejects, and the game-side hook API are in the
[scenario schema's settle section](../reference/scenario-schema.md#settle-prelude-settle_assets-issue-299).

On the takeover/plugin path, pass B re-runs your game binary as a
fresh subprocess — whole-process determinism, the strongest form.
An infrastructure failure is never a silent skip: on the takeover
path the game exits with config-error code 3 (the battery surfaces
that as an infrastructure failure), and in-process
`replay::run_scenario_verified` returns a `ScenarioError`. The
divergence comparison itself produces the usual `replay_divergence`
Fail. Under the battery, enabling `verify_replay` on the scenario is
all it takes.

## Shuffled schedule orders (does system order change behavior?)

Replay verification proves a single schedule order is repeatable; it does not
prove the game is insensitive to Bevy's unconstrained system order. The
lower-level `"schedule_shuffle_seed": 1` scenario field applies
`ScheduleBuildSettings::shuffle_seed` to every schedule for one run:

```json
{
  "bot": { "type": "explorer", "seed": 42 },
  "duration_s": 10.0,
  "single_threaded": true,
  "schedule_shuffle_seed": 1
}
```

Limits and semantics:

- Requires `single_threaded: true` (the executor must respect the shuffled
  topological order); it cannot be combined with `verify_replay`.
- Seeded bots, simulated engine time and single-threaded execution pin bot
  RNG, the harness clock and engine thread scheduling. Game-owned OS
  randomness (`rand::rng()`, `getrandom`) and direct wall-clock/`SystemTime`
  reads are NOT universally intercepted; the battery preloads a deterministic
  OS-randomness shim on Linux, but in-process and plain takeover runs do not.
- Its report records the applied seed in `schedule_shuffle_seed`; absent
  means canonical order.
- Note: Bevy's own schedule-ambiguity detection
  (`ScheduleBuildSettings::ambiguity_detection`) is the engine-native tool for
  auditing unconstrained system order statically.
