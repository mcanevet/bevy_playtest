# Sweep your game across seeds (and keep CI memory)

A single-seed battery verdict is luck-dependent: the stock `mines`
example famously passes its default battery run on seed 42 and fails
on 3 of 5 sampled seeds — its static menu escapes only through a
phase-precise click that most seeds never happen to land. A verdict
that flips on the seed is not a verdict.

The seed sweep fixes this in two layers:

1. **Sweep**: run the same scenario across several seeds in a bounded
   worker pool, and aggregate the findings by fingerprint (rule,
   canonical target and scenario name — frames, counts and details
   are deliberately left out, so the same bug on two seeds is one
   finding, not two).
2. **Issues file**: the same `bevy_playtest.issues.json` a single run
   can gate on. The gate fails only on new findings and on findings
   that match a *resolved* issue (a regression). Findings that match
   an *open* or *muted* issue pass (you adjudicated them), and an
   open issue that stops reproducing is reported as *healed* — mark
   it resolved so a comeback of the same bug gates again.

## Run the sweep

> The sweep lives in the repository's unpublished, workspace-local
> `bevy_playtest_tooling` crate; it is not published to crates.io and is not
> available to external consumers of the published `bevy_playtest` crate.

```rust
// In your game's playtest test:
use bevy_playtest_tooling::sweep::{run_sweep_and_gate, SweepConfig};

#[test]
fn seed_sweep_stays_within_known_findings() {
    run_sweep_and_gate(
        &SweepConfig::new(env!("CARGO_BIN_EXE_my_game"))
            .issues("tests/bevy_playtest.issues.json"),
    );
}
```

`SweepConfig::new` uses the built-in battery scenario, the default
seed set (`42, 43, 99, 1234, 2718`), and 4 parallel workers. Chain
`.scenario(...)`, `.seeds(...)`, `.parallel(...)`, and
`.issues(...)` to customize. The fingerprints include the scenario's
name, so a custom scenario needs a `"name"` to use an issues file.
The sweep reads the file itself; its game children never see it, and
`BEVY_PLAYTEST_ISSUES_FILE` plays no part.

## The first failure: recording a finding

The first sweep on any imperfect game fails with a summary listing
each new finding:

```text
finding [frozen_world:world] on seeds [42, 43]
  ...
gate: NEW OR REOPENED findings
to record new findings as open issues, re-run with BEVY_PLAYTEST_UPDATE_ISSUES=1 (writes tests/bevy_playtest.issues.json)
```

Adjudicate the finding (is it a real bug? a pre-existing limitation
you're willing to declare?), then record it by re-running the test
with `BEVY_PLAYTEST_UPDATE_ISSUES=1` (or `.update_issues(true)` on the
config). That run still fails, and writes each new finding as an open
issue with a `BP-<n>` id:

```json
{
  "schema_version": 1,
  "issues": [
    {
      "id": "BP-001",
      "fingerprint": "…",
      "scenario_key": "battery",
      "rule": "frozen_world",
      "target": "world",
      "status": "open",
      "summary": "…",
      "first_seen_frame": 912,
      "mint_seen_count": 1
    }
  ]
}
```

Commit the file. The next sweep passes: `gate: all findings known
(non-blocking)`. Edit `status` to `muted` (with a `muted_reason`) to
keep a finding known without it counting as open, or to `resolved`
once fixed. Don't edit `rule`, `target` or `scenario_key`: they must
hash to `fingerprint`, and an entry that doesn't is dropped loudly
(its finding gates as new).

Every sweep member is an ordinary battery run with a seed override,
so you reproduce one exactly with a single battery run: the same
binary and scenario with `seed_override: Some(43)`. The battery then
applies the same seed override and deterministic OS randomness the same
way.

For a quick look by hand, the override also travels to the game via
`BEVY_PLAYTEST_SEED`. This is only an approximation: it runs with real
OS randomness, so a finding that depends on it may not show up. The seed var needs its
scenario alongside (on its own it leaves `PlaytestPlugin` inert):

```console
$ BEVY_PLAYTEST_SCENARIO=battery BEVY_PLAYTEST_SEED=43 cargo run --features playtest --bin my_game
```

The override applies after scenario loading, so it composes with
scenario variants. A non-`u64`
value aborts with the config-error exit code (3) — a typo'd seed
that silently ran the declared seed instead would be the worst
failure mode for a repro knob.

Panics are never recorded: every panic is reported against the target
`world`, so one recorded issue would mute every later, different
panic. A member that panics always gates. Log findings are keyed on
their message with the digits normalized, so a recorded `log_error`
covers that message, not every error from the module.

## Healing

When a fix lands and an open issue no longer reproduces on any swept
seed, the sweep prints a healed note. Set that issue's `status` to
`resolved` — leaving it open means a regression of the same bug
would arrive as a known (passing) finding instead of gating as
reopened.

**Healed over your seed set is weak evidence.** A flaky finding can
miss a handful of seeds by luck. Before resolving on a sweep-wide
heal, re-sweep with a wider seed set (or the game's full battery
duration) and confirm the fix story.

## Notes

- Only findings that gate under the scenario's own settings are
  recorded, so `log_warn` is recordable under `strict_warnings` and
  not otherwise. Vacuity findings (`vacuous_run`,
  `vacuous_invariant`) and authoring errors are never recordable: a
  member that fails on one always blocks the gate, and the fix is on
  the game or scenario side. Crashed members always block — a crashed
  run certifies nothing, and a sweep with a crashed member records
  nothing.
- Infrastructure failures (spawn errors, timeouts, a child that dies
  without writing a report) fail the sweep outright; they say nothing
  about the game and never become issues.
- One `#[test]` per game, one issues file per game. The gate
  composes with `run_and_expect_scoped_findings` — use the scoped
  expectations for per-scenario adjudication and the sweep as the
  fleet-level memory layer on top.
