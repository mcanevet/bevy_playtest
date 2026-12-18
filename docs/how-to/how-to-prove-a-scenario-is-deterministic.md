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
  combined with `verify_replay` or `schedule_shuffle_seed`.
- Seeded bots and simulated time exclude wall-clock and unseeded bot RNG noise;
  single-threaded execution excludes engine thread scheduling. A divergence
  therefore points at observable behavior that depends on unconstrained system
  order (missing `before`/`after`/`.chain()` constraints).
- It only compares runs of the same binary and scenario, using the broadened
  digest surface; state hidden from reflection or outside the digest may be
  invisible.
- The rule is informational initially and never gates; promotion requires
  validation on clean fixtures and planted order-dependency bugs.
- For a single shuffled run without the dual-run comparison, use the
  lower-level `"schedule_shuffle_seed": 1` scenario field. Its report records
  the applied seed in `schedule_shuffle_seed`; absent means canonical order.
