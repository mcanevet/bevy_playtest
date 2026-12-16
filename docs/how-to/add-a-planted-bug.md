# Add a planted bug to the oracle benchmark

The oracle benchmark measures built-in oracle recall, time-to-finding
and false alarms on realistic planted bugs. See
[`benchmark/README.md`](../../benchmark/README.md) for the full
manifest/report reference.

1. Generate fixtures (network required, no evaluation):
   `./scripts/fetch_bevy_examples.sh`.
2. Edit a copy of the generated fixture source and write a plain
   unified diff against the generated tree into
   `benchmark/patches/<fixture>/<id>.patch` (`a/src/...` / `b/src/...`).
3. Confirm it applies with
   `cd fixtures/<fixture> && git apply --check ../../benchmark/patches/<fixture>/<id>.patch`.
4. Add the manifest entry in `benchmark/bugs/<fixture>.json`:
   `{ id, description, patch, expected_rules, reach }`, where `reach`
   uses the same `Check` grammar as `eval/targets/*.json` (`entered`,
   `entered_times`, `resource_changed_any`, `resource_changed_times`,
   `all` conjunction, `ordered` sequence). Use an honest `{"unmeasurable": "<reason>"}`
   when the buggy path cannot be witnessed in the state trace.
5. Let the `Oracle benchmark` workflow run (PR: 2 seeds; manual
   dispatch: 20 seeds × 5,000 frames). Artifacts are informational and
   never a required check.

`expected_rules` is informative; recall is scored from the actual
findings. Authored scenario/invariant rules are reported separately and
never counted in oracle recall. Missed bugs are classified as
`exploration_gap` (the manifest's `reach` was never satisfied) or
`oracle_gap` (reached, but no oracle found it).
