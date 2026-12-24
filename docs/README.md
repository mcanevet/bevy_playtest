# bevy_playtest docs

A playtesting harness for [Bevy](https://bevyengine.org) games: scenarios drive
a bot through your game while oracles check invariants and produce a
machine-readable report.

## Where to start

| You want to... | Go to |
|---|---|
| Try the harness on a game, step by step | [Tutorial](tutorial/) |
| Solve a specific task | [How-to guides](how-to/) |
| Look up exact APIs and config fields | [Reference](reference/) |
| Understand why it works this way — design rationale, or how the harness tests itself | [Explanation](explanation/) |
| See the surviving modules, facade, and quarantine boundaries | [Architecture](ARCHITECTURE.md) |
| See how the docs held up on held-out external games | [Validation reports](validation/) |

## What it does

- Runs a Bevy game headless and in-process
- Drives it with the seeded explorer bot or a scripted key/mouse schedule
- Gates on: NaN/finite transforms, declared bounds/invariants, panics,
  ERROR logs; reports runaway-geometry and frozen-world heuristics as
  non-gating diagnostics
- Emits JSON and JUnit XML reports; anything it can't genuinely check
  fails at load instead of passing silently (see
  [why never a vacuous pass](explanation/why-never-a-vacuous-pass.md))

## One-minute mental model

```
Scenario (JSON) ──▶ Bot ──▶ your App ──▶ Oracles ──▶ PlaytestReport
                    │                        │
             key events, ticks        invariants, liveness,
                                        panic/log capture
```

The harness never edits your game logic. It swaps two
plugin groups in (`PlaytestDefaultPlugins` + `PlaytestPlugin`);
the app runs headless when `BEVY_PLAYTEST_SCENARIO` or
`BEVY_PLAYTEST_HEADLESS` is set.
