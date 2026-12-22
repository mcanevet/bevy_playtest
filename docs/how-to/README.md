# How-to guides

Task-focused recipes, one per page. Each assumes the
[tutorial](../tutorial/) basics.

- [Write a required journey](write-a-journey.md) — Game-owned numeric witness, quartet template, control validity and the synthetic fixture caveat
- [Diagnose a failing journey](diagnose-a-failing-journey.md) — First ten stderr lines → first_unmet → rerun command → Inconclusive reasons
- [Script keys instead of the explorer](how-to-script-keys.md) — Deterministic key/mouse schedules instead of the explorer
- [Get JUnit XML for CI](how-to-get-junit-xml-for-ci.md) — Emit JUnit XML that CI dashboards ingest
- [Call `run_scenario` directly (in-process, no child)](how-to-run-a-scenario-in-process.md) — Use the PlaytestReport object in your own tests
- [Reproduce a failure](how-to-reproduce-a-failure.md) — Turn a failing run into a local reproducer
- [Shrink a failure to a minimal reproducer](how-to-shrink-a-failure.md) — Delta-debug the recorded inputs down to a check-in-ready regression scenario
- [Handle a rejected scenario](how-to-handle-a-rejected-scenario.md) — Decode load-time rejections and fix them
- [Handle lost log capture](how-to-handle-lost-log-capture.md) — Recover when another tracing subscriber wins the process global
- [Run playtests on a GPU-less CI host](headless-ci-gpu.md) — Fix the `Unable to find a GPU!` panic on headless CI runners
- [Replay certification (withdrawn)](how-to-prove-a-scenario-is-deterministic.md) — What was withdrawn and how to describe schedule shuffling
- [Prove a bug before fixing it](how-to-prove-then-fix-a-real-bug.md) — The RED → fix → flip loop, and how to tell a real bug from a rumor
- [Seed world state before the harness takes over](how-to-seed-world-state.md) — Plant resources/entities/patches via `ensure` and keep the seed honest (the stay-zero discipline)
- [Run the battery under Bazel](under-bazel.md) — Locate the game binary through runfiles instead of `CARGO_BIN_EXE`
- [Declare your actions with Leafwing Input Manager](declare-actions-leafwing.md) — Have the reader enumerate `InputMap` declarations (RON maps included), tap wiring liveness, and alarm on declared-but-dead bindings
- [Add a planted bug to the oracle benchmark](add-a-planted-bug.md) — Author a fixture patch and manifest entry for the oracle benchmark
- [Fuzz bot operations with cargo-fuzz](fuzz-bot-operations.md) — Feed arbitrary bytes through the action decoder and delivery loop
