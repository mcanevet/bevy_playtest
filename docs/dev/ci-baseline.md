# CI baseline (pre-restructure)

Measured on `main` at `8669d5a` (v0.48.0), 2026-12-21.

Purpose: baseline for the required-vs-scheduled CI split and deletion work in
the joint improvement plan (PR 8 compares against these numbers). CI minutes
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
before using it to judge the PR 8 split.

## Peak child memory

Not captured: the GitHub Actions run/job API does not expose per-process peak
RSS. The battery spawns game children under a watchdog; measure on a dedicated
run (for example `/usr/bin/time -v` around one fixture battery invocation) and
record the sample count there.

## Notes for PR 8

- The required set is `lint`, `test-build`, `test (1..3)`, `fixtures`, and the
  single aggregator `ci`.
- After the split, `fixtures` should shrink to the journey/quartet work; the
  full battery tier moves to the scheduled workflow. Re-measure the same
  fields and compare with the table above.
