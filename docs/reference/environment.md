# Environment variables

All `BEVY_PLAYTEST_*` variables. In a battery run there are two
sides: the **battery parent** (the `cargo test` process) and the
**game child** (under `BEVY_PLAYTEST_SCENARIO`). The Side column
says who reads the variable.

| Variable | Side | Effect |
|---|---|---|
| `BEVY_PLAYTEST_SCENARIO` | child | Scenario path, or the literals `"smoke"` / `"battery"`. Absent: `PlaytestPlugin` inert |
| `BEVY_PLAYTEST_REPORT` | child | Report output path (default `<scenario>.report.json`) |
| `BEVY_PLAYTEST_HEADLESS` | child | Assert headlessness without running a scenario: no window, no display needed when `PlaytestDefaultPlugins` removes winit; `RenderPlugin` still needs a GPU adapter (hardware or lavapipe) |
| `BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE` | child | Silence the lost-log-capture warning/violation (the report fields and fail-closed `Inconclusive` remain) |
| `BEVY_PLAYTEST_SEED` | child | Override the loaded scenario's `bot.seed` (after loading). Pair with `BEVY_PLAYTEST_SCENARIO` (the seed var alone leaves the takeover inert). The default scheduler makes no seed-based choices given the same observed state and history; the opt-in Linux shim (off by default) can vary intercepted `getrandom` calls when enabled |
| `BEVY_PLAYTEST_DETRNG_ENABLE` | parent | Opt in to the Linux deterministic-randomness shim: when set (any value, including empty), the battery preloads it; off by default |
| `BEVY_PLAYTEST_DETRNG_SEED` | child (shim reads it) | Internal: deterministic-randomness shim seed; the battery parent sets it on the child from the scenario seed |
| `BEVY_PLAYTEST_DETRNG_MARKER` | child (shim writes it) | Internal: marker path the shim creates on its first `getrandom()` call; the battery uses it to prove the shim was called before reporting interception |
| `BEVY_PLAYTEST_DETRNG_DISABLE` | parent | Internal/back-compat: the battery parent reads it to skip preloading the shim on Linux; it overrides `BEVY_PLAYTEST_DETRNG_ENABLE` |
| `BEVY_PLAYTEST_SOURCE_ROOT` | parent → child | Point the explorer's source scan (its `code` evidence tier) at a non-standard source root. The explorer scans at runtime in the game child; the battery parent forwards this variable to the child when set. Also accepted when set directly on a takeover process |
| `BEVY_PLAYTEST_SOURCE_SCAN_DISABLE` | parent → child | Set to `1` to disable the explorer's source scan, leaving only the declared/learned/hittable/blind tiers (see [the README](../../README.md#what-watches-a-run)). Forwarded by the battery parent to the child; also accepted directly on a takeover process |
| `BEVY_PLAYTEST_SUMMARY` | parent | Opt-out for the battery parent's compact end-of-run summary artifacts: default ON. Each battery run writes a unique `target/bevy_playtest/run-<pid>-<nanos>-<seq>/{summary.md,report.json}` pair atomically, prints a short `playtest summary: <unique summary path>` line, and includes the compact summary in failing-test panic messages. Set to `0` to suppress both the parent-side summary file/line and the persisted report JSON copy (the returned report, verdict, exit code, and failure-message summary are unchanged; legacy fixed-path artifacts are still cleaned). See [the battery reference](battery.md#human-run-summary). Under plain `cargo test`, passing-test stdout is captured — read the unique summary path, or pair with `-- --nocapture`; under cargo-nextest, read the unique file or pass `--success-output` (`-S`) and/or `--failure-output`; under Bazel, the paths live in the sandbox, or pass `--test_output=all` plus `--test_arg=--nocapture` to surface the short line |
| `BEVY_PLAYTEST_PARAMS` | child (set by parent) | External parameter layer for parameterized scenarios: a strict JSON object `{"preset": ..., "params": {...}, "bot_overrides": {...}}` written by the battery parent's `BatteryConfig::params_override` (or by hand). Malformed values are a config error, never a silently ignored layer (see [Parameterization](scenario-schema.md#parameterization-params-preset-external-layer)) |
| `BEVY_PLAYTEST_EXPLORE_CAPTURES` | parent | Requires the quarantined, non-default, opt-in-only `screen` feature (never in the required path). Enable explorer auto-captures for the battery run without touching any scenario document: `N` (1..=512) screenshots of new places the explorer first reaches, traveling to the child as the external parameter `battery_explore_captures` inside `BEVY_PLAYTEST_PARAMS` (the child's strict env contract gains no new variable). Applies only to the built-in battery literal: set together with any other scenario path (a file, including the duration-variant battery a `duration_s` run materializes) it fails the run as a config error — the key would substitute nowhere (author the `explore_captures` field there). Invalid values, and a `params_override` carrying `battery_explore_captures` alongside the env knob, fail the run as a config error (see [Explorer auto-captures](scenario-schema.md#explorer-auto-captures-explore_captures)) |
| `BEVY_PLAYTEST_ISSUES_FILE` | child | Path of the issues file a single run gates on: findings matching an open or muted issue stop gating, findings matching a resolved issue gate as reopened. Requires a named scenario. Battery children never see it (their environment is stripped) |
| `BEVY_PLAYTEST_UPDATE_ISSUES` | child, or parent for a sweep | Non-empty: record the run's gating findings into the issues file, new ones as open issues. A seed sweep reads it in the `cargo test` process |
| `BEVY_PLAYTEST_FIXTURE` | both | Internal: test-selection var (the acceptance suite picks one fixture); the child inherits it harmlessly |
| `BEVY_PLAYTEST_LINT` | child | Lint the scenario instead of running it: with `BEVY_PLAYTEST_SCENARIO` also set, every config error is collected and reported at once (instead of one per full run), plus a type-registry probe of the booted App (one warm-up frame) catching definite errors like typo'd resource names early; then the process exits. The probe's warm-up frame runs ONLY when the scenario contains something probeable — a probeable rule (`component_check`, `nodes_in_bounds` with a `with_component` selector, `pairwise_separation`, `tracks`, `resource_check`, `stagnant_resource`) OR named progress-surface entries (`liveness.progress.markers`, and exact `include_paths` entries in auto mode) — AND stage 1 found nothing: a guaranteed-empty probe skips the game boot entirely, and a game that panics on boot reports a Crash (exit 2). Clean lint = "config is coherent", never "the game will pass". Alone (no scenario) it is inert |

The battery parent strips every `BEVY_PLAYTEST_*` variable from the
child's environment and then sets the child-side variables explicitly:
`BEVY_PLAYTEST_SCENARIO`, `BEVY_PLAYTEST_REPORT`, the optional seed and
params overrides, the forwarded `BEVY_PLAYTEST_SOURCE_ROOT` /
`BEVY_PLAYTEST_SOURCE_SCAN_DISABLE` knobs, and the determinism-shim
seed and marker when the shim is opted in. It also isolates the child in a fresh throwaway cwd with a fresh
`HOME` and fresh XDG data/config/cache save directory, supervises it
under one parent-owned deadline in its own Unix process group (killing
the group so grandchildren are reaped), and retains only a capped tail
of child stderr for diagnosis.

Unknown `BEVY_PLAYTEST_*` variables abort the game process with exit
code 3 — a typo'd setting must never be mistaken for a configured option.
