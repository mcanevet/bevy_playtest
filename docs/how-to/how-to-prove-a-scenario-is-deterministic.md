# Replay certification (withdrawn)

`verify_replay: true` is **withdrawn and rejected**. Setting it is a
config rejection: the takeover exits 3 with a report whose status is
`ConfigRejected`, and an in-process `run_scenario` returns a
`ScenarioError::Rejected`.

Why: the two-pass certifier could report a verified run without
comparing anything (`[]` compared with `[]`), and the takeover pass-B
child could lose its verdict while the parent still stamped success.
Those were false greens in the assurance layer, so the feature was
removed rather than patched in place.

What remains:

- `record_digest: true` records a per-frame state digest series on the
  report as an **observation**, not a pass/fail certification.
- For reproducibility, seed the game from the environment and avoid
  wall-clock and unordered-iteration dependence; see the
  [deterministic boot reference](../reference/deterministic-boot.md).
- `settle_assets: true` still provides a pre-frame-0 settle prelude,
  but it is no longer combined with replay comparison.

Replay certification may return only as a diagnostic after a new design
demonstrates: a recorded concrete input stream fed to pass B, fresh
sibling processes with identical args and separate identically
initialised working/save directories, complete non-empty projections
with equal sample counts, comparison of both verdicts and gating
signatures, and realistic nondeterminism plants.

## Shuffled schedule orders (does system order change behavior?)

The lower-level `"schedule_shuffle_seed": 1` scenario field applies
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

- Requires `single_threaded: true` (validated at load; the executor must
  respect the shuffled topological order).
- Seeded bots and single-threaded execution pin bot RNG and engine thread
  scheduling. Game-owned OS randomness (`rand::rng()`, `getrandom`) and
  direct wall-clock/`SystemTime` reads are NOT universally intercepted;
  the battery can preload an opt-in deterministic OS-randomness shim on Linux
  (off by default), but
  in-process and plain takeover runs do not.
- Its report records the applied seed in `schedule_shuffle_seed`; absent
  means canonical order.
- Note: Bevy's own schedule-ambiguity detection
  (`ScheduleBuildSettings::ambiguity_detection`) is the engine-native tool for
  auditing unconstrained system order statically.
