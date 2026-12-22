# Reproduce a failure

A failing playtest is usually reproducible by re-running the same scenario,
but a same-seed rerun is an attempt, not a guarantee.

1. **Re-run the same scenario verbatim.** The bot seed lives in the scenario
   file. Scripted inputs replay identically; the explorer scheduler makes no
   seed-based choices given the same observed state and history. The failure
   may not recur if it depends on unseeded state (wall clock, unseeded game
   RNG, unordered iteration) or if the game observes a different state first.
2. **Run locally** rather than in CI to iterate quickly:
   `BEVY_PLAYTEST_SCENARIO=<scenario.json> cargo run --features playtest`
   inside the game crate, or run the failing test directly. The
   report lands next to the scenario at `<scenario>.report.json`.
3. **Read the report before the code.** Each violation names its rule
   (`finite_transforms`, `nodes_in_bounds`, `log_error`…), a target
   (whose meaning depends on the rule — the invariant `name` or the
   entity id; see the [report reference](../reference/report.md)), and
   the first/last frame it was observed — start the debugger at
   `first_frame`, not at the end. World-scale heuristics (runaway
   geometry, frozen world) are advisories under `diagnostics` and do not
   fail the run by themselves.
4. **If the failure does not reproduce with the same seed** — the cause may
   be unseeded state or different observations between runs; it is not yet
   established whether the game or something else differed. Turn on
   `record_digest: true` to record per-frame state digests (observation only)
   and compare the runs.
5. **Pin it once understood.** If the finding is a known issue you're
   tracking (rather than fixing right away), pin it with plain assertions
   instead of letting the test fail forever. Get the report with
   `battery::run(...)`, then:
   `assert_eq!(report.violation_rules(), ["finite_transforms"])` for
   rule-only, or `assert_eq!(report.violation_pairs(),
   [("nodes_in_bounds", "bounds")])` to pin both rule and target. The test passes while the known finding is
   present and fails when it changes (fixed → empty set, regression → a new
   rule/target appears).

See [handle a rejected scenario](how-to-handle-a-rejected-scenario.md) if the failure
is at scenario load instead.
