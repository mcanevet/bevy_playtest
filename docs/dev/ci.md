# CI workflows: required vs scheduled

The harness repository splits CI into a fast **required** workflow
(`.github/workflows/ci.yml`) and non-required coverage. Branch protection
requires the single `ci` aggregator check from `ci.yml`; no required job
waits on any scheduled or exploratory workflow.

## Required: `.github/workflows/ci.yml`

Triggers: `push` to `main`, `pull_request` targeting `main`.
Concurrency cancels stale PR runs. Retries: **zero** (`profile.ci` in
`.config/nextest.toml`). First-attempt failures are the verdict.

Jobs (all must pass for the `ci` aggregator):

- `lint` — `cargo fmt --all --check`, clippy with `-D warnings`, feature
  combination checks, rustdoc `-D warnings`, and the tooling compile check,
  all using the explicit supported core feature set (`in-process` +
  `takeover` defaults, `input-readers`, `tooling`) rather than
  `--all-features`. Quarantined features (`ensure`, `minimize`, `screen`,
  `render`) are never compiled or tested in required CI.
- `test-build` — builds and archives the root workspace test binaries once
  with that same explicit core feature set.
- `test` — two `cargo-nextest` partitions running the required core set:
  lib unit tests (except the known lavapipe-crash-prone
  `input::surface::tests::on_screen_sprites_are_hittable_for_clicks_and_drags`
  case), takeover/outcome/verdict suites, core input probes
  (`input_boundary`, `input_trace`, `input_delivery`, `input_gamepad`,
  `input_scroll`, `cursor_teleport`, `multi_bots`, `wrapped_keyboard`,
  `motion_compile`, `bei_reader`), oracles, validation/lint, battery process
  contract, the required explorer representatives
  (`explorer::explorer_reaches_every_screen_and_reports_it`,
  `explorer_scheduler::explorer_finds_a_game_reacting_only_to_a_negative_axis`,
  `explorer_scheduler::explorer_reaches_the_second_screens_button_and_demotes_the_decoy`),
  the required UI-surface representative
  (`ui_surface::ui_tests::buttons_are_enumerated_with_geometry_and_labels`),
  and the remaining core regression suites. The remaining explorer suites,
  `entities_on_screen`, capture/GPU suites, tooling
  `benchmark`/`evaluation`/`sweep` unit tests, and that crash-prone surface
  lib test are excluded by the nextest filter and run in `scheduled.yml`.
- `fixtures` — generates fixtures from the pinned Bevy revision, builds
  exactly two cached fixture variants (`journey_actor` and
  `journey_actor,journey_nomove`), runs the synthetic `game_menu` journey
  quartet (clean journey, passive, wrong-key, nomove), and runs the
  release-purity `cargo tree` guard on the plain breakout binary.
- `ci` — stable required status check; fails if any dependency job did not
  succeed.

## Scheduled / non-required: `.github/workflows/scheduled.yml`

Triggers: nightly schedule (`03:00 UTC`) and `workflow_dispatch`.
Non-required; reports first-attempt failures and explicit skips, with no
retries (`profile.scheduled`). Successful-test output is printed
(`success-output = "final"`) and the nextest invocations are teed into logs,
so `skipping: ...` messages from GPU/capture tests appear in logs and
artifacts. Artifacts uploaded even on failure: `target/bevy_playtest/`
reports/summaries, scheduled nextest logs, and the flagless breakout log.
Capture pixel dumps/temp files are not uploaded; only reports/summaries and
logs are retained.

- `non-core-tests` — targeted `--all-features` library and integration
  test suites selected by a nextest filter: full explorer suites, capture/GPU
  content, remaining UI-surface tests, `entities_on_screen`, tooling
  `benchmark`/`evaluation`/`sweep` unit tests,
  `input::surface::tests::on_screen_sprites_are_hittable_for_clicks_and_drags`,
  and explicitly named screen-gated discovery unit tests
  (`discovery::capture_rig::tests` and
  `discovery::captures::event_resolution_tests`). This lane is filter-based:
  new non-core test modules must be added explicitly. Some selected suites
  also have dedicated feature-specific runs in `quarantined-features`.
- `feature-compatibility` — `--all-features` clippy, rustdoc and tooling
  compile checks. Keeps quarantined feature combinations warning-clean without
  putting them in the required blocking path.
- `broad-fixtures` — full fixture battery tier (all generated showcase
  fixtures, capped at two concurrent games) excluding the explicitly
  labelled `thetawave_journey` trio, the flagless breakout UX pin, the
  synthetic-journey unrelated-ERROR regression variant, and the dedicated
  **Thetawave real-game journey trio plus nomove control (non-required
  pilot)** step. That
  step runs the reference-game pilot controls on thetawave's real
  entry and movement systems (`PlaytestProgress` numeric witness) plus
  the broken-movement control (`journey_nomove` fixture variant, built
  alongside the stock variant in the fixture cache): the clean journey,
  passive, wrong-key, and the nomove control failing first on `moved`
  with `entered` witnessed, all logged to
  `scheduled-thetawave-trio.log`. It is non-required:
  the owner-game rollout and required owner trio remain deferred.
- `quarantined-features` — builds the default/core configuration to
  confirm it excludes quarantined features, builds the explicit opt-in
  combinations (`ensure`, `minimize`, `takeover,screen`), and runs the
  targeted ensure, minimize, and captures/GPU suites. Non-required and
  scheduled only; never part of `ci`.

The dedicated non-required workflows keep their existing triggers and
artifacts:

- `.github/workflows/evaluate.yml` — exploration evaluation on
  `workflow_dispatch` (full) and path-filtered PRs (quick, non-required);
  JSON artifacts and run summary. Never gates `ci`.
- `.github/workflows/benchmark.yml` — oracle benchmark on
  `workflow_dispatch` (full) and path-filtered PRs (quick, non-required);
  JSON artifacts and run summary. Never gates `ci`.

## Retry and skip expectations

- Required jobs use zero nextest retries and no flake masking.
- Scheduled jobs also report first attempts without retries.
- GPU/capture tests that need an adapter unavailable on a runner skip
  explicitly with a `skipping: ...` message (or move to a hardware job).
  Scheduled runs print and upload that output so skips are observable;
  silent skips are not acceptable.
- The runner setup action installs Mesa's software Vulkan driver for
  headless GPU content; see
  [headless CI GPU hosts](../how-to/headless-ci-gpu.md).

## Budget and measurement

The pre-split baseline and comparison method live in
[`ci-baseline.md`](ci-baseline.md). The post-split measurement section is
filled from actual GitHub Actions run data; no wall-time numbers are
estimated from workflow structure alone.
