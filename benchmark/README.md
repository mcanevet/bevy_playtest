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
    `resource_changed_times`, `all` conjunction, `ordered` sequence). It must witness the
    actual buggy path, not just an earlier milestone. `null`/omitted
    means the buggy state is reachable from run start. When the buggy
    path cannot be observed in the state trace, use
    `{"unmeasurable": "<reason>"}` honestly rather than a coarse
    milestone (a missed bug with unmeasurable reach is reported as
    `indeterminate`). A missed bug whose reach was never satisfied is
    reported as `exploration_gap`; a missed bug whose reach was
    satisfied is an `oracle_gap`.
- `benchmark/patches/<fixture>/<id>.patch` — the planted-bug diffs.
- `benchmark/scenarios/<fixture>/*.json` — optional authored scenarios
  run alongside the built-in battery (listed in the manifest's
  `scenarios`).
- `crates/bevy_playtest_tooling/src/benchmark.rs` + `crates/bevy_playtest_tooling/src/bin/bevy_playtest_bench.rs` — runner,
  scoring, JSON report and markdown summary.

The clean control is implicit: no patch / no manifest entry, always run
as `<fixture>` variant `clean`.

## Scoring

A **catch** is a **gating** built-in oracle finding that did not already
appear on the matching clean-control scenario and is **consistent**
across the variant's seeds. Built-in oracle rule families are the primary scoreboard;
authored scenario/invariant rules (`dangling_entity_ref`,
`resource_check`, `component_check`, ...) are reported in a separate
column and never counted in oracle recall. Informational findings
(`progress_surface_empty`, `*_advisory`, `log_warn`,
`unconsumed_messages`, ...) are reported in a separate informational
section and never count as catches, recall or gating false alarms.

Finding identity is matched on **rule + normalized target + normalized
detail**, pooled across all seeds of the clean control for the same
scenario. Normalization replaces Bevy-style entity ids (`705v46`,
`entity-3`) with `<entity>` (and collapses entity-id targets to the
`<entity>` target kind) and numeric runs with `<n>` in both targets and
details, so per-run entity ids, frames and coordinates do not make a
pre-existing finding look new. The original unnormalized detail and
target are retained for reporting the earliest catch.

A rule only counts as a catch for a bug variant in a **scenario** where
both configurable thresholds in `src/benchmark.rs` are met. Rates are
evaluated per scenario, never pooled across scenarios: each scenario's
bug seed count is divided by that scenario's evaluated seeds, and compared
with the matching clean-control scenario's per-rule gating rate.

- `MIN_CATCH_SEED_FRACTION = 0.5`: the rule's novel gating finding must
  appear on at least half of the variant's evaluated seeds in that
  scenario, rounded up (10 of the canonical 20 seeds; 1 of the 2 seeds in
  the quick PR run).
- `MIN_CLEAN_RATE_MARGIN = 0.25`: the variant's per-rule novel finding
  rate in that scenario must exceed the matching clean control scenario's
  per-rule gating finding rate by at least 25 percentage points (5 of 20
  seeds). Equal or lower rates, and narrow differences, do not count as
  catches.

A rule qualifies for a bug variant if at least one scenario qualifies;
earliest-catch and median-frame accounting only use findings from
qualifying rule/scenario pairs. This avoids crediting a rule that fires
only sporadically on a seed where an unrelated detail differed, pools
disjoint sporadic hits across scenarios, or fires just as often on the
clean control. Recall, median frames and caught-by-rules all apply the
same qualification; false alarms are still every gating finding on clean
runs or on variants where the rule was not expected.

`combine` requires a usable clean control: it returns an error when the
clean variant is absent, has no non-error runs, or lacks a non-error run
for any scenario present in the other inputs. It never silently assumes a
zero clean rate for a missing or failed clean control.

- **Per oracle rule family**: recall (distinct planted bug variants with
  a qualifying rule/scenario catch), median frame of the first finding
  over seeds that found it, median frames after the run's `reach` frame
  (or run start; omitted for unmeasurable reach), and false alarms.
- **False alarms**: gating findings on clean-control runs, and gating
  findings on bug variants where that rule was not in the variant's
  `expected_rules`.
- **Per planted bug**: caught / missed, by which built-in rules, the
  globally earliest gating catch across all seeds (frame, then seed,
  scenario, rule, target tie-break) with exact finding detail, whether
  `reach` was satisfied, and the classification (`caught`, `oracle_gap`,
  `exploration_gap`, `indeterminate` or `error`).

The built-in battery uses the configured `--frames` budget; authored
scenarios listed in a manifest keep their own declared `duration_s`
(they are not stretched to the battery frame budget).

## Baseline

`benchmark/baseline/<fixture>.json` is the committed report from the full
20-seed × 5,000-frame `workflow_dispatch` run. Regenerate it with the
`Oracle benchmark` workflow and commit the updated combined reports when
oracle or exploration behavior changes. Like `eval/baseline`, it records
the run's wall times and is environment-sensitive; compare target by
target rather than byte-for-byte.

The baseline is intentionally **not** regenerated in the PR that adds or
changes planted bugs: new fixtures/variants have no committed baseline
until the full 20-seed workflow dispatch run is done and its combined
reports are committed separately. PR runs use the quick 2-seed path (same
shape as `evaluate.yml`) and upload artifacts only.

The committed baselines were regenerated from workflow_dispatch run
53263575838 (merge commit 2169f3e, 2027-01-02, 20 seeds × 5,000
frames). Measured recall: **7/42** oracle, **2/2** authored registered
scenarios (`demon_stack`), **9/42** combined. The 35 misses (misses of
the generic-oracle battery: two of them, the `demon_stack` targets, are
caught by their authored scenarios — see `caught_by_authored` below)
classify as
8 `oracle_gap`, 3 `exploration_gap`, 23 `indeterminate` and 1 `starved`
(`loading_screen/unload_leaks_level_entities`, hit by the 240 s
wall-clock kill switch on all 20 seeds). Every generic-oracle catch is
of the NaN/panic/system-error class (`finite_transforms`, `panic`,
`system_error`) — every behavioral/logic bug escaped the generic
oracle, and the indeterminate majority is dominated by state-trace
non-exposure (23 of 23 have honest `unmeasurable` reach declarations),
which is the biggest recall lever. The clean control produced zero
gating false alarms across all 8 fixtures × 20 seeds;
informational-only noise (never gating, never scored) is visible in the
reports (`desk_toy`/`game_menu` `app_exit`, thetawave tonemapping
`log_warn`). The `demon_stack` authored scenarios caught both their
targets on all 20 seeds (`response` median first-finding frame 210,
`tracks` frame 0). The historical 14/40 (10/35 excluding the litmus
fixture) recall figure remains attributed to revision 2b29995 and is no
longer the committed baseline.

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
   the workflow itself (2 seeds × 1,500 frames — a cheap smoke/delta run,
   not a baseline comparison). Add the fixture's `clean` control and every
   bug id to the workflow `variant` matrix and the fixture to the `combine`
   matrix. Use **Actions → Oracle benchmark → Run workflow** for the full
   20-seed × 5,000-frame run. Results are uploaded as artifacts, never a
   required check.
   Full-run sizing: ordinary fixtures cost well under 180 min for 20
   seeds (thetawave ~160 s/seed ≈ 53 min). Each seed run has a 240 s
   wall-clock kill switch: a planted bug that slows the game so much
   it cannot simulate the frame budget in time is classified `starved`
   in the combined report (a measurement failure, distinct from
   `error`), and the variant job's 360-minute timeout (GitHub's
   hosted-runner maximum) is sized for checkout, fetch, build and
   upload, not for hung seeds.

To exercise a single variant locally (after building the patched fixture
binary with `--features playtest`):

```bash
cargo run -p bevy_playtest_tooling --bin bevy_playtest_bench -- --manifest benchmark/bugs/mines.json \
  --binary target/debug/fixture_mines --variant nan_board_normalization \
  --seeds 2 --frames 5000 --json-out bench-mines-nan.json
```

Combine per-variant artifacts into the fixture report:

```bash
cargo run -p bevy_playtest_tooling --bin bevy_playtest_bench -- --manifest benchmark/bugs/mines.json --combine \
  --inputs bench-mines-clean.json --inputs bench-mines-nan.json \
  --json-out benchmark-mines.json
```

To apply a patch with the same loud failure check the CI uses:

```bash
bevy_playtest_bench --apply-patch benchmark/patches/mines/nan_board_normalization.patch \
  --fixture-dir fixtures/mines
```
