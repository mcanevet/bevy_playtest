# CI baseline (pre-restructure)

Measured on `main` at `8669d5a` (v0.48.0), 2026-12-21.

Purpose: baseline for the required-vs-scheduled CI split and deletion work
(the split compares against these numbers). CI minutes
here mean GitHub Actions wall time per job; they are not billed-minute totals.

## Required CI wall time and commit-to-verdict

Sample: 4 consecutive successful `push` runs on `main`
(`50799439738`, `50816394291`, `50820405593`, `50836828649`).

| Run | Workflow wall | `test-build` | `lint` | `fixtures` (critical path) | Slowest `test` partition |
|---|---|---|---|---|---|
| 50799439738 | 620 s (10.33 m) | 190 s | 74 s | 588 s | 201 s |
| 50816394291 | 575 s (9.58 m) | 180 s | 79 s | 520 s | 234 s |
| 50820405593 | 557 s (9.28 m) | 202 s | 84 s | 539 s | 208 s |
| 50836828649 | 489 s (8.15 m) | 200 s | 87 s | 429 s | 257 s |

- Workflow wall (run `createdAt` to `updatedAt`): median **566 s (~9.4 m)**,
  range 489–620 s.
- Commit-to-verdict is approximately the workflow wall on `main` (CI triggers
  on push) plus dispatch latency not visible in the run record. No separate PR
  sample is included.
- The `fixtures` job is the critical path in every sample: it runs fixture
  generation, builds both workspaces, the flagless breakout UX pin, and the
  full battery tier capped at 2 concurrent games.
- `test-build` (~3.0–3.4 m) is the second-longest parallel job and gates the
  3 `test` partitions.

## Cold build

Not captured in this baseline: CI uses Swatinem/rust-cache seeded from `main`,
so the observed `test-build` and `fixtures` durations are warm-cache numbers.
A cold-build number requires a run with no cache; it is deliberately not
guessed here. Measure with a fresh cache key (or an empty `CARGO_TARGET_DIR`)
before using it to judge the CI split.

## Peak child memory

Not captured: the GitHub Actions run/job API does not expose per-process peak
RSS. The battery spawns game children under a watchdog; measure on a dedicated
run (for example `/usr/bin/time -v` around one fixture battery invocation) and
record the sample count there.

## Notes for the CI split

Pre-split required set: `lint`, `test-build`, `test (1..3)`, `fixtures`, and
the single aggregator `ci`.

Post-split required set (`.github/workflows/ci.yml`):
- `lint` — explicit core feature set (`in-process`, `takeover`,
  `input-readers`, `tooling`); all-features clippy/doc moved to scheduled.
- `test-build` — archive build with that explicit core feature set; test
  jobs now run the required core filter only.
- `test (1..2)` — two partitions of the required core suites (lib unit tests
  except the known lavapipe-crash-prone
  `input::surface::tests::on_screen_sprites_are_hittable_for_clicks_and_drags`
  case; takeover/outcome/verdict; core input probes including
  `input_delivery`, `input_gamepad`, `input_scroll` and `wrapped_keyboard`;
  oracles; validation/lint; battery process contract; core regression
  suites). Representative explorer and UI-surface tests stay in; the remaining
  explorer suites, `entities_on_screen`, captures/GPU suites, tooling
  `benchmark`/`evaluation`/`sweep` unit tests, and that crash-prone surface
  lib test moved out.
- `fixtures` — no longer runs the broad battery tier, flagless breakout UX
  pin, or a third fixture variant. It builds two cached `game_menu`
  variants (`journey_actor`, `journey_actor,journey_nomove`), runs the
  synthetic journey quartet, and keeps the release-purity guard.
- `ci` — unchanged stable required check name; depends only on the required
  jobs above.

Moved to non-required workflows:
- `.github/workflows/scheduled.yml` (nightly + dispatch): filtered non-core
  test suites (full explorer suites, captures/GPU, remaining UI-surface tests,
  `entities_on_screen`, tooling `benchmark`/`evaluation`/`sweep` unit tests,
  `input::surface::tests::on_screen_sprites_are_hittable_for_clicks_and_drags`,
  and explicitly named screen-gated discovery unit tests
  `discovery::capture_rig::tests` and
  `discovery::captures::event_resolution_tests`),
  plus the all-features clippy/rustdoc compatibility job
  and the broad fixture battery, flagless breakout UX pin, and
  unrelated-ERROR regression variant; zero retries; successful-test output
  and nextest logs capture explicit `skipping: ...` messages; uploaded
  artifacts are `target/bevy_playtest/` reports/summaries plus logs.
- `benchmark.yml` and `evaluate.yml` remain non-required with their
  existing quick-PR/dispatch triggers and artifacts.

### How to re-measure

Use the same fields and sample shape as the table above (4 consecutive
successful `main` push runs of the required `ci` workflow):
- workflow wall (`createdAt` to `updatedAt`, median/range);
- per-job wall times for `test-build`, `lint`, `fixtures`, both `test`
  partitions;
- commit-to-verdict (push trigger; note dispatch latency not visible in
  the run record);
- cold build with an empty cache or fresh cache key;
- peak child memory on a dedicated fixture battery run (`/usr/bin/time -v`),
  not guessed from the job API.

Compare those numbers to the baseline table and record the sample count,
revision, and date. Do not infer improved wall time from the workflow
structure alone.

### Measured after split

Sample: 4 consecutive successful `main` push runs after the split and
required-feature alignment: `51389586843`, `51413797335`, `51545330870`,
`51562538554` (2026-12-23/24). These samples predate the scheduled-lane
changes and measure the required `ci` workflow only.

| Run | Workflow wall | `test-build` | `lint` | `fixtures` | Slowest `test` partition |
|---|---|---|---|---|---|
| 51389586843 | 417 s | 199 s | 87 s | 185 s | 192 s |
| 51413797335 | 419 s | 191 s | 73 s | 169 s | 195 s |
| 51545330870 | 421 s | 229 s | 88 s | 150 s | 153 s |
| 51562538554 | 743 s | 216 s | 71 s | 167 s | 332 s |

Workflow wall median **420 s (~7.0 m)**, range 417–743 s; the 743 s sample
is an unexplained outlier. The critical path is no
longer always `fixtures`: `test-build` plus the slowest test partition
dominates these samples.
