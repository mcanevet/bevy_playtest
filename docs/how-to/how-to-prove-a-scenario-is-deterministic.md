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


## Order fragility (does system order change behavior?)

Replay verification proves a single schedule order is repeatable; it does not
prove the game is insensitive to Bevy's unconstrained system order. Opt into
the order-fragility check to compare canonical order against deterministic
`ScheduleBuildSettings::shuffle_seed` orders:

```json
{
  "bot": { "type": "explorer", "seed": 42 },
  "duration_s": 10.0,
  "single_threaded": true,
  "simulated_time": true,
  "order_fragility": { "seeds": [1, 2, 3] }
}
```

Each seed runs in a fresh App (in-process, via
`bevy_playtest::order_fragility::run_scenario_order_checked`) or a fresh
subprocess (takeover), and its broadened per-frame state digest is compared
with the canonical pass. A divergence reports an informational
`order_fragility` finding with target `seed:<n>` and the first differing frame
and hashes.

Limits and semantics:

- Requires `single_threaded: true` and `simulated_time: true`; cannot be
  combined with `verify_replay` or `schedule_shuffle_seed`. The takeover path
  enforces the same validation before dispatching.
- Seeded bots, simulated engine time and single-threaded execution pin bot
  RNG, the harness clock and engine thread scheduling. Game-owned OS
  randomness (`rand::rng()`, `getrandom`) and direct wall-clock/`SystemTime`
  reads are NOT universally intercepted; the battery preloads a deterministic
  OS-randomness shim on Linux, but in-process and plain takeover runs do not.
- To guard against false accusations, the check first runs a same-order
  canonical control pass in a fresh App/subprocess. If repeating canonical
  order diverges, hidden nondeterminism is present even without shuffling:
  the report carries an informational `order_fragility_inconclusive`
  disclosure (target `run`) and withholds per-seed `order_fragility`
  findings. Otherwise, divergence points at observable behavior depending on
  unconstrained system order (missing `before`/`after`/`.chain()` constraints).
- A canonical crash is crash-exempt: no shuffled passes run and
  `order_fragility_checked` is `false` (never a false `true` attestation).
- It only compares runs of the same binary and scenario, using the broadened
  digest surface; state hidden from reflection or outside the digest may be
  invisible.
- The rules are informational initially and never gate; promotion requires
  validation on clean fixtures and planted order-dependency bugs.
- For a single shuffled run without the dual-run comparison, use the
  lower-level `"schedule_shuffle_seed": 1` scenario field. Its report records
  the applied seed in `schedule_shuffle_seed`; absent means canonical order.
