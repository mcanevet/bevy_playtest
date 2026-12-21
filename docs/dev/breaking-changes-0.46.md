# Breaking changes: public API narrowing (scheduled 0.46.0 wave)

Status: scheduled breaking-change note for the public-API narrowing and tooling
split. The plan originally targeted `0.45.0`; main released `v0.45.0` before this
implementation landed, so the scheduled breaking wave is `0.46.0`. Repository
`Cargo.toml` versions are untouched by the implementation change; release-plz
schedules the next breaking minor.

The published crate's documented public surface is now:

- `battery` (with the `takeover` feature)
- `scenario`
- `report` (replaces `state`; carries the report/finding vocabulary)
- `plugin` (with the `takeover` feature)
- `discovery` (narrowed to report-facing types)
- `minimize`
- `snapshot` (with the `snapshot` feature)

Root convenience re-exports `run_scenario`, `run_scenario_with_archive`,
`BatteryConfig`, `PlaytestPlugin`, `PlaytestDefaultPlugins`, `exit_code`, and the
settle prelude types are unchanged.

## Migrations

| Removed/renamed | Migration |
|---|---|
| `bevy_playtest::benchmark::*` | Moved to the unpublished workspace crate `bevy_playtest_tooling::benchmark`; run `cargo run -p bevy_playtest_tooling --bin bevy_playtest_bench`. |
| `bevy_playtest::evaluation::*` | Moved to the unpublished workspace crate `bevy_playtest_tooling::evaluation`; run `cargo run -p bevy_playtest_tooling --bin bevy_playtest_eval`. |
| `bevy_playtest::sweep::*` | Moved to the unpublished workspace crate `bevy_playtest_tooling::sweep`; no published-crate replacement. |
| `bevy_playtest::fuzz::*` and the `fuzz` Cargo feature | Removed from the published crate; fuzz support lives in the unpublished tooling crate and the `fuzz/` package. |
| `bevy_playtest::state::*` | Use `bevy_playtest::report::*` (`PlaytestReport`, `Violations`, `ViolationEntry`, `Metrics`, `FindingSummary`, `NearMissRow`, `ReportCapture`, `ArchiveSummary`, `Ensured*`, `Coverage*`, serialized enums, `canonical_target`). |
| `bevy_playtest::enums::*` | Types are re-exported from `bevy_playtest::report::*`; scenario grammar types are also available through `bevy_playtest::scenario::*`. |
| `bevy_playtest::rules::*` | Use `bevy_playtest::report::{Rule, FindingRule}`. |
| `bevy_playtest::junit::*` | Use `bevy_playtest::report::{xml_escape, reports_to_junit}`. |
| `bevy_playtest::issues::*` | Report-facing types and helpers are re-exported from `bevy_playtest::report::*`. |
| `bevy_playtest::params::*` | Use `bevy_playtest::scenario::*` (the scenario loader re-exports the params surface). |
| `bevy_playtest::settle::*` | Use `bevy_playtest::scenario::*` or the existing root re-exports `bevy_playtest::{Pass, PlaytestSettleReady, ReplayPass}`. |
| `bevy_playtest::motion_compile::*` | Use `bevy_playtest::scenario::compile_into_deltas`. |
| `bevy_playtest::driver::*` | Module is private; use root `bevy_playtest::{run_scenario, run_scenario_with_archive}`. |
| `bevy_playtest::held::*`, `digest::*`, `injected::*`, `sinks::*`, `summary::*`, `replay::*` | Modules are private; report-facing data remains under `bevy_playtest::report::*`. |
| `bevy_playtest::ensure::*`, `episode::*`, `invariant_eval::*` | Implementation detail; no public replacement. |
| `bevy_playtest::discovery` internal submodules (`bei`, `lw`, `source_scan`, `capture_rig`, `provenance`, `unconsumed_messages`, `captures`) | Implementation detail; report-facing discovery types remain under `bevy_playtest::discovery` (and report fields under `bevy_playtest::report`). |

## Scheduling

- This is a deliberate semver-breaking release under the project's pre-1.0
  convention (`breaking -> minor`, documented in `release-plz.toml`); do not ship
  it in a patch release.
- Include a `### Breaking changes` section in the release notes/CHANGELOG and
  keep the migration table above accessible to users.
- The unpublished `bevy_playtest_tooling` crate defaults to `full`, which
  enables the published crate's `takeover` feature for benchmark/evaluation/sweep.
  The standalone `fuzz/` package depends on it with `default-features = false`
  (only `in-process` + the internal tooling seam), so fuzzing does not pull the
  full Bevy meta-crate lock graph.
- Moved tooling unit tests stay with their source and run in required CI; the
  published crate's `report::__internal` module is a doc-hidden white-box
  seam only, with public-facade equivalents preferred for user-facing calls.
