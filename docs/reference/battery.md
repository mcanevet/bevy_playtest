# API: entry points, battery, plugins

The public API surface for integrators: how runs are launched, the
subprocess battery used by `cargo test`, the two plugins, and the
takeover runner's exit codes.

## Entry points

- `bevy_playtest::run_scenario(&mut App, &Scenario) ->
  Result<PlaytestReport, ScenarioError>` — in-process (the `in-process`
  feature; `takeover` adds the plugins, battery, and subprocess
  takeover)
- `bevy_playtest::minimize::minimize_failure(build: impl Fn() -> App,
  &Scenario, &PlaytestReport) -> Result<MinimizeOutcome, MinimizeError>`
  (quarantined, non-default `minimize` feature) — delta-debugs a failing
  run's recorded inputs to a minimal reproducer and a check-in-ready
  regression scenario ([minimizer reference](minimize.md))
- `bevy_playtest::report::reports_to_junit(&[(String, PlaytestReport)],
  &str) -> String`

## Battery

`bevy_playtest::battery` (feature `takeover`) — subprocess orchestration
for `cargo test` integration:

- `run(binary, scenario) -> Result<PlaytestReport, BatteryError>` —
  returns the report even for failing runs (findings are content, not
  infrastructure errors); wall-clock timeout 300 s
- `run_and_expect_clean(binary, scenario)` — panics with a
  per-violation findings summary if anything gates; `scenario` is a path
  or the literal `BUILTIN_BATTERY` (`"battery"`, the zero-config verdict
  run) — `"smoke"` is the equivalent built-in minimal scenario
- `run_and_expect_findings(binary, scenario, &[(rule, target,
  detail_needle)])` — golden verdict: every expectation (rule,
  target, detail needle) must match an entry the report carries
  (same rule+target, detail containing the needle — matched by
  presence, not one-to-one consumption; two expectations on the
  same rule+target may both match the same entry), and any GATING
  finding the report carries but no expectation covers fails the
  pin; informational entries the run's own
  verdict classified as non-gating are tolerated (an escalated
  `log_warn` under `strict_warnings` is gating — see the scoped
  sibling below for the full contract); returns the report for
  additional pins
- `run_and_expect_scoped_findings(binary, scenario, &[])` — the
  stricter sibling: declares expected findings as scoped
  predicates, not an allowlist. Each `ExpectFinding` (rule, mandatory
  justification, optional target, inclusive first-frame window,
  occurrence count defaulting to 1) must consume exactly one matching
  violation entry whose occurrence `count` equals the declared value:
  any uncovered violation still fails, and an expectation that stops
  matching (game fixed, behavior shifted) fails the run until the
  declaration is updated — expectations cannot silently rot. Scope
  tightly: e.g. a declared `nodes_in_bounds` miss fires at the parse
  frame, so a window around that frame admits only that phase and
  leaves later escapes red. World-scale heuristics (`frozen_world`,
  runaway) are diagnostics, not violation entries.
  Differences from `run_and_expect_clean`: informational findings
  (warnings, capture notes) do NOT fail the pin when they are
  non-gating under the run's own escalation context — the exemption
  mirrors the driver's status logic exactly (an escalated `log_warn`
  under `strict_warnings` still fails) — and a `crash` status fails
  the run outright
- `run_with_config(&BatteryConfig)` — explicit config:
  `BatteryConfig { binary, scenario, timeout_secs, seed_override, params_override }`
  (`seed_override` overrides the scenario's `bot.seed`;
  `params_override` supplies the external parameter/preset layer — see
  [Parameterization](scenario-schema.md#parameterization-params-preset-external-layer);
  see the seed caveat in the README)
- `BatteryError` — infrastructure failures only: `Spawn`, `Timeout`,
  `InvalidTimeout` (unrepresentable watchdog timeout — fails closed
  instead of disabling the watchdog),
  `NoReport` (child exited cleanly with no report), `Crashed` (child
  died by nonzero exit or signal before writing a report),
  `ReportParse`, `ConfigRejected` (the takeover was rejected at config
  load — exit 3 with a rejection-skeleton report; the reason is read
  from the artifact, and `Ok(report)` always means the game ran and
  produced a report, including a `Crash`/`Crash{phase:"setup"}` report),
  `ReportExitMismatch` (the child wrote a report whose status
  contradicts its process exit — wrong exit code, exit 3 without a
  `ConfigRejected` status, or a fatal signal/abort after writing the
  report; the parsed report is retained as evidence via
  `BatteryError::report()` and the run is never accepted as clean),
  `GpuMissing` (bevy_render found no GPU adapter — headless-CI
  hosts without a software rasterizer; see
  [the headless-CI how-to](../how-to/headless-ci-gpu.md)), and
  `Sweep` (seed-sweep orchestration failures). The enum is
  `#[non_exhaustive]`: new infrastructure failure modes may be
  added in any release, so match with a catch-all arm

### Child supervision

The battery parent owns the supervision boundary for every child:

- **One parent-owned deadline** bounds both the child run and the
  bounded stderr drain (the child itself has no independent kill timer).
  An unrepresentable `timeout_secs` is rejected as `InvalidTimeout`
  rather than silently disabling the watchdog.
- **Unix process group:** the child is spawned as a process-group
  leader (`setpgid`) and killed with `killpg` on timeout and after the
  direct child exits, so grandchildren (launcher shims, asset
  compilers, crash handlers) are reaped instead of holding pipes open
  or outliving the test. Windows keeps the `taskkill /T` tree kill.
- **Capped captured stderr:** child stderr is forwarded live while
  only a bounded tail (64 KiB) is retained for no-report diagnosis;
  output beyond the cap is counted/truncated rather than retained
  unboundedly.
- **Worktree cwd and fresh user profile:** the child runs in the caller's
  current working directory, like `cargo run`, so existing relative reads
  (`./assets/...`, raw `fs` calls, game-directory-dependent asset roots) keep
  working without copying or mirroring the checkout. Checkout-relative writes
  therefore persist and may affect later or parallel runs; the battery does
  not clean or restore files in your worktree. Each child still gets fresh
  throwaway `HOME` and XDG data/config/cache/state directories so user config,
  saves stored through platform directories, and caches do not touch the
  developer's real profile. This is not general filesystem sandboxing.
- **Durable rerun command:** the printed outcome rerun command is built by
  the battery parent from durable inputs, not from the throwaway run
  directory. It runs in the original working directory and allocates fresh
  temporary `HOME` and XDG data/config/cache/state directories on every
  invocation. A readable file scenario (including a duration-overridden
  variant) is persisted under `target/bevy_playtest/rerun-*/scenario.json`
  so the rerun survives deletion of the caller's temporary scenario; if the
  source cannot be read, the rerun keeps pointing at the original path. The
  report destination is a durable path whose parent is created when the rerun
  runs. Plus
  seed/params/source-scan/determinism-shim variables and the original asset
  and manifest root variables are restored. The command runs in a subshell
  (so it returns to your shell with the child's exit status) and strips
  inherited `BEVY_PLAYTEST_*` variables before setting the rerun's own
  variables. It remains executable after the run's throwaway directory is
  removed.
- **Distinguished outcomes:** a controlled takeover run that crashes
  returns `Ok(report)` with `status: crash` and exit code 2 (including
  `Crash{phase:"setup"}` for panics in plugin `finish`/`cleanup` or
  setup); a clean exit with no report is `NoReport`; a nonzero/signal
  death with no report is `Crashed` (or `GpuMissing` when the retained
  stderr tail matches the GPU-adapter panic); harness/parse failures
  stay `ReportParse`/`Spawn`/`Timeout`/`Sweep`. Panics that happen
  before the takeover owns setup (for example in plugin `build`) cannot
  write a report, so their stderr text is still preserved for diagnosis.
- **Exit-status/report-status consistency matrix:** a completed run is
  accepted only when the child exited normally with the exact exit code
  its report status mandates (`Pass`→0, `GameFailure`→1, `Crash`→2,
  `ConfigRejected`→3, `Inconclusive`→4). `ConfigRejected` is surfaced as
  `BatteryError::ConfigRejected` with the artifact's reason; any other
  mismatch — a reported status paired with another exit code, or a
  fatal signal/abort after a report was written — is
  `BatteryError::ReportExitMismatch`, an infrastructure failure that
  retains the parsed report as evidence (`BatteryError::report()`) and
  can never be accepted by `run_and_expect_clean` or the other
  assertion helpers. Missing-report behavior is unchanged
  (`NoReport`/`Crashed`/`GpuMissing`).

## Plugins

- `PlaytestPlugin` — inert unless `BEVY_PLAYTEST_SCENARIO` is set;
  performs the takeover when it is (feature `takeover`)
- `PlaytestDefaultPlugins` — pass-through of `bevy::DefaultPlugins` that
  swaps winit's runner for a schedule loop under the takeover env vars
  (feature `takeover`)

Plugin order: add `PlaytestPlugin` **after** any plugin group that sets
a runner — the runner swap is last-set-wins, and a wrong order silently
disables the takeover.

## Human run summary

Every battery run renders one compact plain-ASCII aggregate by default
— no env var or `--nocapture` needed to get it:

- **Explored**: states entered of declared reflected state variants
  (with the denominator and bounded never-reached list), candidates
  tried/seen and reacted per evidence tier (bounded never-tried list),
  and screens/places reached.
- **Oracles**: one line per oracle family — held / fired (finding count,
  occurrence count, first frame) / not applicable (and why) — with
  gating and informational findings clearly separated under the run's
  own escalation context.
- **Verdict**: outcome (PASS / GAME_FAILURE / CRASH / CONFIG_REJECTED / INCONCLUSIVE), effective seed(s), frames, wall time, finding
  counts, and the path to the full JSON report.

Each completed battery run writes its summary and full JSON report into
its own unique directory, atomically (temp file + rename):

```
target/bevy_playtest/run-<pid>-<nanos>-<seq>/summary.md
target/bevy_playtest/run-<pid>-<nanos>-<seq>/report.json
```

and prints one short `playtest summary: <that run's summary.md>` line.
Unique per-run directories make parallel `cargo test` processes and
multi-seed sweep loops race-free and keep every run's artifacts instead
of overwriting one shared path. The summary's verdict line names the
matching `report.json` in the same directory; the report JSON carries the
same effective seeds and its own path so failure messages and the
persisted summary agree. On start every battery run removes the legacy
fixed paths `target/bevy_playtest/summary.md` / `report.json` (from older
versions), so a stale PASS artifact can never masquerade as the current
run — early failures write no new summary/report, and
`BEVY_PLAYTEST_SUMMARY=0` suppresses both the summary file/line and the
persisted report JSON copy (the returned report, verdict and exit code
are unchanged; panic messages still include the compact summary).

Because plain `cargo test` captures stdout of passing tests, the printed
unique summary path (and the files it names) is the least-surprising
default place to read a green run. Under cargo-nextest, passing-test
output is hidden by default: read the unique files, or pass
`--success-output` (`-S`) and/or `--failure-output` to show the short
line; under Bazel, read the paths in the sandbox or pass
`--test_arg=--nocapture` plus `--test_output=all` so the short line
reaches `test.log`.

## Exit codes and outcomes

The takeover runner exits the game process with one code per top-level
outcome:

| Outcome | Exit | Meaning |
|---|---|---|
| `Pass` | 0 | all gates accepted, all required evidence present |
| `GameFailure` | 1 | a gate fired or a deadline was missed |
| `Crash` | 2 | panic in setup/prelude/run/finalize or abnormal child death |
| `ConfigRejected` | 3 | scenario/env rejected; report written by the takeover |
| `Inconclusive` | 4 | missing readiness (`settle_assets` deadline missed) or lost/unavailable evidence (`capture_lost > 0`, unavailable log subscriber/bridge) |

Precedence when several signals are present is
`ConfigRejected > Crash > Inconclusive > GameFailure > Pass`. No lower
signal can turn a higher one into a passing run; in particular a crash
outranks an inconclusive signal (the outcome is `Crash` and the lower
signal remains reported). Evidence loss blocks both Pass and
expected-failure acceptance; acknowledgements such as
`BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE` only silence the warning,
not the fail-closed `Inconclusive`.

Scenario-level prelude ERROR gating defaults to **gate**:
`"prelude_errors_gate": true` (the default) makes ERROR logs captured
inside a `settle_assets` prelude fail the run; setting it to `false`
keeps those findings in the report with `phase: "prelude"` while
counting them as informational so the run can pass. Prelude panics
always remain Crash. Captured findings carry
`phase: "setup" | "prelude" | "run" | "finalize"`.

The takeover's first 10 stderr lines carry the outcome, the first unmet
expectation (if any), observed value, tick, last input, and one exact
rerun command where available. This block is emitted on the run,
rejection, lint, and headless-assert exit paths; an unwritable report
error follows the block.

On the exit-3 path the takeover writes a rejection report to the report
path (the explicit `BEVY_PLAYTEST_REPORT`, or the derived
`<scenario>.report.json` convention) before exiting: a minimal
`PlaytestReport` with `status: {"config_rejected": {"errors": [...]}}`,
`harness_mode: "takeover_config"`, and no `violations` — the outcome
carries the rejection reason. A report is written on every exit path
the takeover controls; a child that dies without one is classified by
the parent. When no report path can be derived at all (no usable
scenario value), the skeleton is skipped and stderr remains the record.
