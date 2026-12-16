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
  &Scenario, &PlaytestReport) -> Result<MinimizeOutcome, MinimizeError>` —
  delta-debugs a failing run's recorded inputs to a minimal
  reproducer and a check-in-ready regression scenario
  ([minimizer reference](minimize.md))
- `bevy_playtest::replay::run_scenario_verified(build: impl Fn() -> App,
  &Scenario) -> Result<PlaytestReport, ScenarioError>` — runs the scenario
  twice on freshly built apps and compares per-frame fingerprints
  (and, when `record_digest: true`, the broadened per-frame state digests).
  Two fields jointly certify determinism: `replay_verified == Some(true)`
  attests only that the two-pass compare EXECUTED; the PASS/FAIL verdict of
  that compare lives in `status`/`violations`. A test asserting determinism
  must assert BOTH (a passing status AND `replay_verified == Some(true)`) —
  asserting only the stamp lets a divergent run pass as "verified".
- `bevy_playtest::junit::reports_to_junit(&[(String, PlaytestReport)],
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
  matching (game fixed, draw stream shifted) fails the run until the
  declaration is updated — expectations cannot silently rot. Scope
  tightly: e.g. a menu-idle `frozen_world` fires at
  onset + liveness-window frames, so a window around that fire-frame
  admits only startup-phase freezes and leaves mid-game wedges red.
  Differences from `run_and_expect_clean`: informational findings
  (warnings, capture notes) do NOT fail the pin when they are
  non-gating under the run's own escalation context — the exemption
  mirrors the driver's status logic exactly (an escalated `log_warn`
  under `strict_warnings` still fails) — and a `crash` status fails
  the run outright
- `run_with_config(&BatteryConfig)` — explicit config:
  `BatteryConfig { binary, scenario, timeout_secs, seed_override }`
  (`seed_override` reproduces a sweep member exactly; see the
  sweep how-to)
- `BatteryError` — infrastructure failures only: `Spawn`, `Timeout`,
  `NoReport` (game exited before reporting), `ReportParse`,
  `ConfigRejected` (the takeover was rejected at config load — exit 3
  with a rejection-skeleton report; the reason is read from the
  artifact, and `Ok(report)` always means "the game ran"),
  `GpuMissing` (bevy_render found no GPU adapter — headless-CI
  hosts without a software rasterizer; see
  [the headless-CI how-to](../how-to/headless-ci-gpu.md)), and
  `Sweep` (sweep/regression-db orchestration failures). The enum is
  `#[non_exhaustive]`: new infrastructure failure modes may be
  added in any release, so match with a catch-all arm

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

`cargo test --features playtest` is quiet on success by design — the
golden-verdict APIs panic only on divergence, and CI reads exit codes.
To see what a run actually DID while iterating locally, set
`BEVY_PLAYTEST_SUMMARY=1` in the **test process** (the parent):

```sh
BEVY_PLAYTEST_SUMMARY=1 cargo test --features playtest -- --nocapture
```

Every battery run then prints a plain-text summary of its report after
the verdict: findings grouped gating-first with each oracle's rule,
target, frames and count (classified informational under the run's own
escalation context); passing-invariant evidence and near-misses; the
explorer coverage block (places reached, candidates seen/tried/
reacted per evidence tier) and place archive when present; mechanism
attestations (replay verification — a
requested-but-not-performed verification prints as an attestation gap,
never as clean — log capture, log bridge, `ensure` echo, OS-randomness
interception); and the issue-gate counts. Sections absent from a
report are omitted, never printed as zeros: absence means "not
applicable", a different statement than "zero of a thing that applies".
Each block ends with the same reproduce one-liner the failure path
prints. Sweep members print per-member summaries — the member's seed
override appears in the header and the reproduce footer
(`BEVY_PLAYTEST_SEED=<seed>`), so a per-member block is attributable
in a sweep scrollback and reproducible from the printed block alone.
The variable is presentation-only: verdicts, panic
messages, exit codes and child-process behavior are identical with and
without it — and with it unset, battery output is byte-identical.

Note on seeing the output: plain `cargo test` captures the stdout of
passing tests, so pair the variable with `-- --nocapture`; with
cargo-nextest, pass `--success-output` (`-S`) for passing runs; under
Bazel, pass `--test_arg=--nocapture` (libtest capture hides the block
otherwise) plus `--test_output=all` so it reaches `test.log`.

## Exit codes

The takeover runner exits the game process with:
`0` Pass, `1` Fail, `2` Crash, `3` config error (bad scenario or env).

On the exit-3 path the takeover writes a **rejection skeleton report**
to the report path (the explicit `BEVY_PLAYTEST_REPORT`, or the derived
`<scenario>.report.json` convention) before exiting: a minimal
`PlaytestReport` with `status: "fail"`, `harness_mode:
"takeover_config"`, and one `config_error` violation entry whose
`detail` carries the rejection reason — the report-always contract
holds on every exit path, so a parent distinguishes a config rejection
from a crash-with-no-report without parsing stderr. When no report
path can be derived at all (no usable scenario value), the skeleton is
skipped and stderr remains the record. A passing run's report never
carries a `config_error` entry.
