# Oracle benchmark

Measures the built-in oracle rule families on **realistic planted
bugs** (recall and frames-to-finding) and on clean fixture controls
(false alarms). It complements the RED twins: each planted bug is a
small, realistic source patch against a fixture generated from the
pinned Bevy revision (or the pinned thetawave fork).

## Layout

- `benchmark/bugs/<fixture>.json` — the bug manifest:
  `{ fixture, manifest_dir, scenarios?, bugs: [{ id, description,
  patch, expected_rules, reach }] }`.
  - `patch`: path relative to the repo root, under
    `benchmark/patches/<fixture>/<id>.patch`. Patches are plain unified
    diffs against the generated fixture source (`src/main.rs` or a
    sibling module) and are applied **after** fixture generation and the
    playtest cfg transform. A patch that no longer applies fails loudly
    (`git apply --check/--apply`); upstream drift is never silent.
  - `expected_rules`: built-in rule names expected to catch the bug
    (informative — scoring uses the findings that actually appear).
  - `reach`: an `eval/targets`-style `Check` expression over the run's
    state trace (`entered`, `entered_times`, `resource_changed_any`,
    `resource_changed_times`). `null`/omitted means the buggy state is
    reachable from run start. A missed bug whose reach was never
    satisfied is reported as `exploration_gap`; a missed bug whose reach
    was satisfied is an `oracle_gap`.
- `benchmark/patches/<fixture>/<id>.patch` — the planted-bug diffs.
- `benchmark/scenarios/<fixture>/*.json` — optional authored scenarios
  run alongside the built-in battery (listed in the manifest's
  `scenarios`).
- `src/benchmark.rs` + `src/bin/bevy_playtest_bench.rs` — runner,
  scoring, JSON report and markdown summary.

The clean control is implicit: no patch / no manifest entry, always run
as `<fixture>` variant `clean`.

## Scoring

A **finding** is any entry in the report's `violations` (findings) /
rule names. Built-in oracle rule families are the primary scoreboard;
authored scenario/invariant rules (`dangling_entity_ref`,
`resource_check`, `component_check`, ...) are reported in a separate
column and never counted in oracle recall.

- **Per oracle rule family**: recall (distinct planted bug variants with
  at least one finding from the rule), median frame of the first finding
  over seeds that found it, median frames after the run's `reach` frame
  (or run start), and false alarms.
- **False alarms**: gating findings on clean-control runs, and gating
  findings on bug variants where that rule was not in the variant's
  `expected_rules`. Informational rules (`progress_surface_empty`,
  `*_advisory`, ...) are listed separately and never count as gating
  false alarms.
- **Per planted bug**: caught / missed, by which built-in rules, the
  first seed + scenario + exact finding detail that caught it, whether
  `reach` was satisfied, and the classification (`caught`, `oracle_gap`,
  `exploration_gap` or `error`).

No baseline is committed yet; the baseline will be generated from a CI
`workflow_dispatch` run and committed separately.

## Adding a planted bug

1. Generate fixtures locally if needed: `./scripts/fetch_bevy_examples.sh`
   (network required; do not run the game evaluations locally).
2. Copy the clean generated source file, edit it to introduce a
   realistic bug, and produce a unified diff with `a/src/...` and
   `b/src/...` paths, e.g.:
   ```bash
   diff -u --label a/src/main.rs --label b/src/main.rs \
     fixtures/mines/src/main.rs /tmp/patched-main.rs \
     > benchmark/patches/mines/my_bug.patch
   ```
3. Verify it applies cleanly to the generated tree:
   ```bash
   cd fixtures/mines && git apply --check ../../benchmark/patches/mines/my_bug.patch
   ```
4. Add the entry to `benchmark/bugs/mines.json` with `id`,
   `description`, `patch`, `expected_rules` and `reach`.
5. Run the quick CI path: `.github/workflows/benchmark.yml` runs on PRs
   touching source, manifests, patches, scenarios, the fetch script or
   the workflow itself (2 seeds × 5,000 frames). Use
   **Actions → Oracle benchmark → Run workflow** for the full 20-seed
   run. Results are uploaded as artifacts, never a required check.

To exercise a single variant locally (after building the patched fixture
binary with `--features playtest`):

```bash
bevy_playtest_bench --manifest benchmark/bugs/mines.json \
  --binary target/debug/fixture_mines --variant nan_board_normalization \
  --seeds 2 --frames 5000 --json-out bench-mines-nan.json
```

Combine per-variant artifacts into the fixture report:

```bash
bevy_playtest_bench --manifest benchmark/bugs/mines.json --combine \
  --inputs bench-mines-clean.json --inputs bench-mines-nan.json \
  --json-out benchmark-mines.json
```

To apply a patch with the same loud failure check the CI uses:

```bash
bevy_playtest_bench --apply-patch benchmark/patches/mines/nan_board_normalization.patch \
  --fixture-dir fixtures/mines
```
