# Public API narrowing and tooling split — analysis, plan & implementation

> **Historical document.** This records the 0.46-era analysis and
> implementation plan. It is kept for provenance and is not a description of
> the current architecture; see `docs/ARCHITECTURE.md` for the current surface.

Status: **Phase 1 analysis, implemented in Phase 2.** Phase 2 was rebased onto
main after the discovery-shrink change (`f71c68b`) and the `v0.45.0` release. The
scheduled breaking-change wave is therefore **`0.46.0`** (see
`docs/dev/breaking-changes-0.46.md`). The census below records the
pre-discovery-shrink baseline; later differences are called out inline and in
the Phase 2 errata section.

Baseline evidence: historical profiling measurements on v0.42-era main
(2026-12-19). Key anchors used below are historical baselines, not current
measurements:

| Measurement | Baseline |
|---|---|
| `cargo clean && cargo check --locked` (default) | **46.4 s** |
| `cargo clean && cargo check --locked --all-features` | **48.6 s** |
| `cargo clean && cargo check --locked --all-features --all-targets` | **55.5 s** |
| `cargo clean && cargo build --locked --tests` (default) | **122.0 s** |
| Full cold build with codegen (default, `--timings`) | **235 s** (3m55s) |
| Our lib unit (codegen) | **32.5 s** |
| ~20 tooling/demo bins (codegen, test children) | **15–18 s each, ~310 s summed unit-time** |
| CI `ci.yml` `test-build` | **3m 21s** |
| CI `ci.yml` `test (1..3)` | **3m28–4m25s** each |
| CI `ci.yml` `fixtures` | **7m 04s** (single job, gates only its own contract) |
| CI `ci.yml` `lint` | **1m 25s** |
| CI `evaluate.yml` critical path (`thetawave`) | **56m 34s** (matrix aggregate ≈4h30m) |

Standing directive: CI must stay as fast as possible. Every step below has a
per-candidate CI-impact accounting with a **≤0 added minutes** target; no committed
percentage target is invented — targets are deltas against the measured anchors above.

---

### Phase 2 errata (after the discovery-shrink rebase)

- The discovery-shrink change (`f71c68b`) retired `discovery::a11y_tree` and
  `discovery::render_liveness` (modules, tests, report fields, violation rule),
  removed the source-scan chord detector, added `discovery::declared_common`,
  and moved the `render` feature's documented role to `capture_rig.rs`'s
  render-sub-app presence gate. `docs/reference/README.md`, `docs/reference/report.md`,
  `Cargo.toml` feature docs, golden files (31 remaining), and census (76) preserve
  that intent after the Phase 2 rebase.
- Main released `v0.45.0` before this branch landed, so the scheduled breaking
  note lives in `docs/dev/breaking-changes-0.46.md` and targets `0.46.0`.
- Implementation absorbed the new `settle` module from `v0.45.0` under `scenario`
  (`PlaytestSettleReady` remains a root re-export; `Pass`/`ReplayPass` are under
  `scenario`), and removed the published `fuzz` feature.
- The tooling crate holds `benchmark`, `evaluation`, `sweep`, `fuzz`, and the two
  tooling bins; `tests/it/sweep.rs` was deleted, not ported. The moved unit tests
  travel with their source (51 nextest-runnable tests; 54 source `#[test]`
  annotations including cfg/comment occurrences) and run in required CI; the
  tooling crate has a cheap compile-only `cargo check -p bevy_playtest_tooling
  --all-targets --all-features` step in `lint`.
- `bevy_playtest_tooling` defaults to the `full` feature (which chains the
  published crate's `takeover` feature); the standalone `fuzz/` package depends
  with `default-features = false`, leaving only `in-process` + the internal
  tooling seam enabled. This shrinks `fuzz/Cargo.lock` from ~6.6k to ~1.5k lines.
- `report::__internal` is narrowed to explicit, documented white-box test/tooling
  helpers; tests use the public `discovery::*` types and white-box seams where
  needed. Replay certification was withdrawn, so `run_scenario_verified`,
  `ReplaySeries`, and the public replay comparison re-exports are gone;
  `record_digest` and `report::StateDigest` remain as an observation only.
  `battery::run_with_duration` stays `pub(crate)` behind the
  `battery::__tooling` seam.

### Post-restoration surface (current, after the generic-capability restorations)

The initial Phase 2 narrowing over-deleted generic capabilities. Review found
that removal must be justified by broken/misleading/redundant evidence, not by
one game's non-use. The surface now keeps the plan core while restoring the
generic capabilities that failed that test:

- **Documented supported facade:** `PlaytestPlugin`,
  `PlaytestDefaultPlugins`, `battery::{run, run_and_expect_clean,
  BatteryConfig}` (plus `BUILTIN_BATTERY` used by the documented example),
  `scenario::Scenario`, root `run_scenario`, `report::PlaytestReport`, root
  `exit_code`, and root `PlaytestSettleReady`. `Scenario` and `PlaytestReport`
  are not crate-root re-exports.
- **Restored and reachable as advanced/opt-in:** generic invariant kinds
  (`stagnant_resource`, `response`, `pairwise_separation`, `tracks`,
  `dangling_entity_ref` and their validation/report metadata); opt-in
  `input-readers` Leafwing/bevy_enhanced_input readers; multi-bot fleets
  (`scenario.bots`/`bot` co-op grammar) and scenario parameters/presets
  (`scenario::*` re-exports plus `params_override`).
- **Still deleted:** `bot_overrides`; learned explorer policy; archive replay
  episodes and snapshot restore; issue DB/mint/flock; replay certification.
- **Quarantined (non-default opt-in, never required-path):** `ensure`,
  `minimize`, `screen`/`render` captures.
- **Public modules kept (6 top-level `pub mod`s; 9 `pub mod` declarations
  total including hidden/nested seams):** `battery`, `scenario`, `report`,
  `plugin`, `discovery`, `minimize` (feature-gated), with `scenario` absorbing
  `params` and `motion_compile`. `plugin::exit_code`, `report::__internal`,
  `battery::__tooling`, and the `tooling` feature are the nested/doc-hidden
  seams; only `exit_code` is documented consumer API.

## 1. Historical public surface census (analysis-time `src/lib.rs`, superseded)

At analysis time `src/lib.rs` exposed **28 `pub mod` modules** plus 7 root
re-exports. This is the pre-narrowing historical census; the current surface
is the 6 top-level public modules described in the post-restoration section
above (the pre-restoration snapshot is preserved here for provenance):

```text
pub mod battery;        #[cfg(feature = "takeover")]
pub mod benchmark;
pub mod digest;
pub mod discovery;
pub mod driver;
pub mod ensure;
pub mod enums;
pub mod episode;
pub mod evaluation;     #[cfg(feature = "takeover")]
pub mod fuzz;           #[cfg(feature = "fuzz")]
pub mod held;
pub mod injected;
pub mod input;          #[cfg(feature = "fuzz")] (otherwise private `mod input`)
pub mod invariant_eval;
pub mod junit;
pub mod minimize;
pub mod motion_compile;
pub mod params;
pub mod plugin;         #[cfg(feature = "takeover")]
pub mod replay;
pub mod rules;
pub mod scenario;
pub mod sinks;
pub mod state;
pub mod summary;
pub mod sweep;          #[cfg(feature = "takeover")]

pub use driver::run_scenario;
pub use battery::BatteryConfig;                 #[cfg(feature = "takeover")]
pub use plugin::PlaytestDefaultPlugins;         #[cfg(feature = "takeover")]
pub use plugin::{exit_code, PlaytestPlugin};    #[cfg(feature = "takeover")]
```

**Public module count at analysis time: 28; after the settle feature landed on
main: 29; after Phase 2: 6 top-level public modules (plus the nested
`plugin::exit_code`, hidden `battery::__tooling`, and hidden
`report::__internal` seams, 9 `pub mod` declarations total). Target: ≤10.**

Classification key: **KEEP** = part of the intended public surface
(battery / scenario / report / plugins, plus narrowly retained user workflows);
**NARROW** = implemention stays in the crate but its module/items shrink to a
report- or scenario-facing façade; **INTERNAL** = module becomes private (or moves
to tooling).

### 1.1 Module-by-module census and classification

| Module (feature) | Public items reachable today | Class | Target home |
|---|---|---|---|
| `battery` (`takeover`) | `BUILTIN_BATTERY`, `DEFAULT_TIMEOUT_SECS`, `run`, `run_with_config`, `BatteryConfig`, `BatteryError`, `BatteryOutcome`, `ENV_EXPLORE_CAPTURES`, `ENV_DETRNG_DISABLE`, `ExpectFinding`, `run_and_expect_clean`, `run_and_expect_findings`, `run_and_expect_scoped_findings` | **KEEP** | `battery` |
| `scenario` | `Scenario`, `BotConfig`, `CaptureSpec`, `CaptureTransition`, `EnsureSpec`, `EnsureEntry`, `EnsureOp`, `MouseClickInput`, `MotionInput`, `TurnToProgram`, `AimAtPointProgram`, `ScrollInput`, `GamepadConnectInput`, `default_pad_name`, `GamepadButtonInput`, `GamepadAxisInput`, `LivenessConfig`, `LivenessMode`, `ProgressMode`, `ProgressConfig`, `RawSurface`, `BACKBONE_KEYS`, `KeyPressInput`, `Invariant`; re-exports from `keys`: `KNOWN_KEY_NAMES`, `normalize_key_name`, `CHORD_MODIFIERS`, `is_chord_modifier`, `normalize_chord_members`; from `validate`: `ScenarioError`, `validate_scenario`, `lint_scenario`, `suggest_similar`, `normalize_mouse_button_name`, `scroll_unit_from_authored`, `KNOWN_MOUSE_BUTTONS`, `KNOWN_GAMEPAD_BUTTONS`, `KNOWN_GAMEPAD_AXES`, `normalize_gamepad_button_name`, `normalize_gamepad_axis_name`, `unknown_gamepad_button_error`, `unknown_gamepad_axis_error`, `unknown_mouse_button_error`, `unknown_key_error` | **KEEP** | `scenario` (move `params` and `motion_compile` entry points under it) |
| `state` | `PlaytestReport`, `Violations`, `ViolationEntry`, `Metrics`, `ActionEntry`, `InputDeliveryStatus`, `InputTraceEntry`, `CoverageSummary`, `EvidenceCoverage`, `COVERAGE_NEVER_TRIED_CAP`, `StateCoverage`, `StateTypeCoverage`, `EnsuredBlock`, `EnsuredEntryEcho`, `EnsuredEntityRef`, `EscalationContext`, `FindingSummary`, `NearMissRow`, `ReportCapture`, `ProgressSample` (re-export), `canonical_target`, `HARNESS_MODE_LINT` | **KEEP semantics, NARROW name** | new `report` façade; `state` becomes private implementation |
| `plugin` (`takeover`) | `PlaytestPlugin`, `PlaytestDefaultPlugins`, `Takeover`, `TakeoverConfig`, `exit_code::{PASS,FAIL,CRASH,CONFIG_ERROR}`, `ENV_SCENARIO`, `ENV_REPORT`, `ENV_HEADLESS`, `ENV_SEED`, `ENV_LINT`, `ENV_ALLOW_MISSING_LOG_CAPTURE`, `ENV_DETRNG_SEED`, `ENV_DETRNG_DISABLE`, `SMOKE_LITERAL`, `HARNESS_MODE_LINT`, `BATTERY_LITERAL`, `smoke_scenario`, `battery_scenario`, `battery_scenario_with_params` | **KEEP** | `plugin` (trim `TakeoverConfig` internals if not needed by users; keep env/plugin contract) |
| `discovery` | 13 public submodules at analysis time: `a11y_tree`, `bei`, `capture_rig`, `census`, `entities_on_screen`, `lw`, `provenance`, `render_liveness`, `source_scan`, `state_trace`, `surface`, `ui_surface`, `unconsumed_messages`. After the discovery-shrink: `a11y_tree` and `render_liveness` are retired (tests and report fields removed; `render` is now the `capture_rig` render-sub-app presence gate; source-scan chord detector removed; golden count 31, census 76). Items include: bei `BeiBinding`, `BeiDeclaration`, `BeiTapStats`, `BeiRunStat`, `declared_key_pool`, `pressed_keys_this_frame`, `read_declared`, `tap_manager_pipeline`, `reconcile`, `BeiFinding`; capture `phash_4b`; census `CapabilityKind`, `CapabilityStatus`, `CapabilityRow`, `CapabilityCensus`, `run_capability_census`; entities `MAX_ENTITIES_ON_SCREEN`, `EntityOnScreen`, `EntitiesOnScreenDump`, `dump_entities_on_screen`; lw `LwDeclaration`, `LwTapStats`, `read_declared`, `is_pad_row`, `tap_manager_pipeline`, `pressed_keys_this_frame`, `held_inputs_this_frame`, `LwRunEvidence`, `ReconciledLw`, `aggregate_lw_evidence`, `reconcile`, `reconcile_without_liveness`; provenance `TAP_STAGE_MANAGER_PIPELINE`, `ProvenanceGrade`; source_scan env/consts + `SourceScanHit`, `SourceScanResult`, `SourceScanChord`, `ranked_scan_keys`, `scan_root_from_env`, `scan_disabled`, `scan_from_root`; state_trace `ScheduleRun`, `ResourceChange`, `MAX_CHANGE_FRAMES`, `StateTrace`, `StateTraceRecorder`; surface `BuildProfile`, `ContextWitness`, `Evidence`, `SurfaceEntry`, `DiscoveryFindingKind`, `DiscoveryFinding`, `ViolationMeta`, `PairwiseEpisodeMeta`, `PairwiseRosterEntry`, `TracksEpisodeMeta`, `TracksRosterEntry`; ui_surface `InteractableKind`, `WidgetRole`, `Interactable`, `Rect`, `UiSurfaceResult`, `enumerate_ui`, `ArchetypeKey`, `LearnedArchetypes`, `archetype_key`, `enumerate_ui_with`; unconsumed_messages (no pub items itself; feeds report) | **NARROW** | single `discovery` module flattening report-visible types (`surface::*`, `state_trace::*`, `ui_surface::*`, `entities_on_screen::*`, `census::*`, `provenance::{ProvenanceGrade, TAP_STAGE_MANAGER_PIPELINE}`, plus report-field `lw`/`bei` types); implementation modules (`bei`, `lw`, `source_scan`, `capture_rig`, `provenance`, `unconsumed_messages`, `captures`) private. **After the discovery-shrink: `a11y_tree` and `render_liveness` removed.** |
| `rules` | `FindingRule` enum | **NARROW** | `report::FindingRule`; module private |
| `enums` | `BotType`, `InvariantRule`, `CheckOp`, `PlaytestStatus`, `TargetSelector`, `SpatialFrame` | **NARROW** | grammar enums under `scenario`; result enums (`PlaytestStatus`, `CheckOp`, `TargetSelector`, `SpatialFrame`) under `report` (or shared re-export) |
| `junit` | `xml_escape`, `reports_to_junit` | **NARROW** | `report::{reports_to_junit, xml_escape}` (or `report::junit`) |
| `summary` | `ENV_SUMMARY`, `ARTIFACT_DIR`, `requested`, `emit`, `render_summary`, `render_summary_with` | **INTERNAL** | battery-internal rendering; no public module |
| `params` | `TOKEN_PREFIX`, `TOKEN_SUFFIX`, `ENV_PARAMS`, `ParamSource`, `EffectiveParams`, `Preset`, `builtin_presets`, `register_preset`, `clear_registered_presets`, `find_preset`, `known_presets`, `ScenarioOverrides`, `parse_env_params`, `DocumentParams`, `extract_document_params`, `Prepared`, `prepare`, `scenario_from_document` | **NARROW** | scenario-loader entry points on `scenario`; implementation private |
| `minimize` | `DEFAULT_MAX_REPLAYS`, `FailureSignature`, `ddmin_minimize`, `ddmin_minimize_with_budget`, `ReplayInputs`, `replay_scenario`, `replay_scenario_with_inputs`, `MinimizeError`, `MinimizeOutcome`, `minimize_failure`, `minimize_failure_with_budget` | **KEEP (narrow)** | keep `minimize` public (documented user workflow); hide pure ddmin/ReplayInputs internals not needed by callers |
| `snapshot` (`snapshot`) | `SnapshotError`, `WorldSnapshot`, `capture`, `check_reflect_complete` | **DELETE** | removed with archive replay |
| `replay` | `FrameFingerprint`, `Divergence`, `fingerprint_frame`, `compare`, `run_scenario_verified`, `ReplaySeries`, `fingerprint_system` | **INTERNAL** | replay certification withdrawn; `StateDigest` stays public under `report`, comparison helpers test-only |
| `driver` | re-exports `run_scenario`, `CursorInputResource`, `FrameTimingStats`, `RunState`, plus `RunViolations` (and root `run_scenario*`); internals already private submodules | **NARROW** | module private; root `run_scenario*` stays; result-facing types re-exported via `report` |
| `digest` | `StateDigest`, `StateDigestRecorder`, `DigestSnapshot`, `compute_digest`, `resource_is_excluded`, `build_snapshot`, `record_digest_system` | **INTERNAL** | private; needed by tests via unit-test relocation |
| `ensure` | (public functions only inside private validate module? module exposes no other `pub` items at top level; used via `scenario`/driver) | **INTERNAL** | private |
| `held` | `HeldInvariant`, `EpisodeHeldStats`, `HeldBookkeeping`, `HeldSources` | **INTERNAL** | private; report carries serialized held data |
| `injected` | `HarnessInjected`, `is_injected`, `injected_count`, `archetype_excess` | **INTERNAL** | private |
| `input` (`fuzz`) | `pub mod action` → `Action`; otherwise private input subsystems | **INTERNAL / MOVE** | fuzz-only `Action` and delivery harness move with tooling/fuzz |
| `invariant_eval` | `evaluate_invariants_system`, `ScenarioInvariants`, `WatchedInvariants`, `record_bounds_with_component`; wildcard re-exports of `dangling_ref::{DanglingRefSweep, record_dangling_entity_ref, audit_dangling_entity_ref}`, `pairwise::{PairwiseBookkeeping, record_pairwise_separation, close_pairwise_episodes, audit_pairwise_separation}`, `resource_check::{WatchedResources, record_resource_checks, record_component_checks, audit_component_checks}`, `stagnant_resource::{record_stagnant_resources, audit_resource_checks}`, `temporal::{TemporalBookkeeping, T4Machine, T4Phase, record_temporal_operators, close_temporal_episodes, audit_temporal_operators}`, `tracks::{TracksBookkeeping, record_tracks, close_tracks_episodes, audit_tracks}` | **INTERNAL** | private; report schema islands stay public via `report` |
| `sinks` | `Captured`, `try_acquire_run`, `RunGuard`, `set_current_frame`, `current_frame`, `drain`, `bridge_won`, `subscriber_won`, `ENV_ALLOW_MISSING_LOG_CAPTURE`, `ensure_global_subscriber`, `CaptureLayer`, `install_panic_hook`, `to_violation_entries` | **INTERNAL** | private; `ENV_ALLOW_MISSING_LOG_CAPTURE` stays re-exported via `plugin` |
| `episode` | `WorstDirection`, `PairKey`, `StagKey`, `Observation<K>`, `RosterEntry<K>`, `DEFAULT_ROSTER_CAP`, `WorstObservation<K>`, `ClosedEpisode<K>`, `EpisodeFolder<K>` | **INTERNAL** | private |
| `motion_compile` | `compile_into_deltas` | **INTERNAL** | scenario-load internal |
| `benchmark` (`takeover`) | `BugManifest`, `ScenarioRef`, `PlantedBug`, `RunFinding`, `ReachResult`, `SeedRun`, `VariantResult`, `BugClassification`, `FindingRef`, `BugResult`, `FalseAlarm`, `RuleScore`, `InformationalRuleSummary`, `FixtureReport`, `is_authored_rule`, `apply_patch`, `run_variant`, `MIN_CATCH_SEED_FRACTION`, `MIN_CLEAN_RATE_MARGIN`, `combine`, `is_registered_rule` | **MOVE (tooling)** | `bevy_playtest_tooling` crate; unpublished |
| `evaluation` (`takeover`) | `TargetsFile`, `Target`, `Check`, `TargetResult`, `RunSummary`, `Evaluation`, `run_evaluation` | **MOVE (tooling)** | `bevy_playtest_tooling` crate; unpublished |
| `sweep` (`takeover`) | `DEFAULT_SWEEP_SEEDS`, `MAX_PARALLEL`, `SweepConfig`, `SweepMember`, `SweepFinding`, `SweepVerdict`, `SweepReport`, `run_sweep`, `run_sweep_and_gate` | **MOVE (tooling)** | `bevy_playtest_tooling` crate; unpublished |
| `fuzz` (`fuzz`) | `MAX_ACTIONS`, `MAX_KEYS`, `MAX_PATH_POINTS`, `MAX_STRING_BYTES`, `MAX_FUZZ_FRAMES`, `DecodeError`, `DecodedActions`, `decode_actions`, `decode_actions_lossy`, `encode_actions`, `FuzzSummary`, `fuzz_encoded_ops`, `fuzz_encoded_ops_with` | **MOVE (tooling/fuzz)** | `bevy_playtest_tooling` crate (or `fuzz/` standalone); remove `fuzz` feature from published crate |

Already-private modules (`oracle`, `oracles`, `progress`, `radio_group`, `system_error`,
`verdict`) are not part of the public surface and stay internal.

### 1.2 Proposed target public structure (6 top-level `pub mod`s, 9 `pub mod` declarations total, ≤10)

1. **`battery`** — battery runner, config, expectations (KEEP).
2. **`scenario`** — scenario grammar, validation, params loader surface (KEEP + absorb
   `enums` grammar types, `params` loader, `motion_compile` entry).
3. **`report`** — new façade replacing `state` (and absorbing report-facing `rules`,
   `junit`, `replay`/`driver` result types): `PlaytestReport`, violations,
   metrics, finding summary, `FindingRule`, `PlaytestStatus`, `reports_to_junit`,
   discovery report structures, etc.
4. **`plugin`** — `PlaytestPlugin`, `PlaytestDefaultPlugins`, takeover/env/exit-code
   contract (KEEP).
5. **`discovery`** — narrowed to the report-visible discovery types only; mechanics
   private. Contents reconciled with the merged discovery shrink.
6. **`minimize`** — documented failure-shrinking workflow (narrowed).

Root re-exports `run_scenario`, `BatteryConfig`,
`PlaytestPlugin`, `PlaytestDefaultPlugins`, `exit_code` stay as convenience items.

Everything else becomes private (or moves out). Counting deleted tooling modules
(`benchmark`, `evaluation`, `sweep`, `fuzz`) and folded modules (`state`, `enums`,
`rules`, `junit`, `params`, `digest`, `driver`, `ensure`, `held`,
`injected`, `input`, `invariant_eval`, `sinks`, `episode`, `motion_compile`,
`summary`, `replay`), the public module count drops from **28 at analysis time (29 after settle) → 6 top-level modules**.

---

## 2. Tooling split plan

### 2.1 New workspace crate

Create `crates/bevy_playtest_tooling/` (or `tooling/`; name chosen for clarity) —
package `bevy_playtest_tooling`, `version = "0.0.0"`, `publish = false`,
`edition = "2021"` matching root. Root `Cargo.toml` gains:

```toml
[workspace]
members = [".", "crates/bevy_playtest_tooling"]
exclude = ["fixtures", "fuzz"]
```

(`fixtures/` and `fuzz/` are already standalone/regenerated workspaces; keep them
explicitly excluded. `fixtures/Cargo.lock` only records the path `bevy_playtest`
version, so root version bumps remain the only lockfile sync needed.)

Tooling crate dependency edges:

```text
bevy_playtest_tooling (publish = false)
  ├── bevy_playtest = { path = "../..", features = ["takeover"] }
  ├── serde, serde_json (for manifests/targets/results)
  ├── (dev) fixtures/test-child access via demo binaries or existing root tests
  └── bins:
        bevy_playtest_bench  (from src/bin/bevy_playtest_bench.rs)
        bevy_playtest_eval   (from src/bin/bevy_playtest_eval.rs)
        optional: fuzz-encode helper / sweep CLI if a CLI is useful
```

Root crate loses: `benchmark.rs` (1.2k LOC), `evaluation.rs` (841), `sweep.rs`
(775), `fuzz.rs` (662), the `fuzz` feature, and the two tooling bins. Tooling crate
absorbed source: those modules plus the two bins (total ~3.6k LOC out of the
published lib).

### 2.2 What moves

| Artifact | Move target | Notes |
|---|---|---|
| `src/benchmark.rs` + `src/bin/bevy_playtest_bench.rs` | tooling crate | Benchmark workflows invoke `cargo build -p bevy_playtest_tooling --bin bevy_playtest_bench` (workflow build commands updated in Phase 2) |
| `src/evaluation.rs` + `src/bin/bevy_playtest_eval.rs` | tooling crate | Evaluate workflow builds `-p bevy_playtest_tooling --bin bevy_playtest_eval` |
| `src/sweep.rs` | tooling crate | Public `bevy_playtest::sweep` disappears; `docs/how-to/how-to-sweep-seeds.md` must be rewritten or point at the unpublished tooling crate (or drop from user docs) |
| `src/fuzz.rs`, `fuzz` feature, fuzz action encoding | tooling crate (option A) or standalone `fuzz/` crate (option B) | `fuzz/Cargo.toml` currently depends on `bevy_playtest` with `features = ["fuzz"]`. Option A: tooling crate exposes `fuzz` module, and `fuzz/Cargo.toml` depends on `bevy_playtest_tooling`; root feature `fuzz` removed. Option B: move encoding+harness into a small unpublished `crates/bevy_playtest_fuzz` library shared by tooling and `fuzz/`. Both keep `libfuzzer-sys` out of root. |
| `src/bin/takeover_demo_motion.rs` | tooling crate (or delete) | Not referenced by any `tests/` file (`CARGO_BIN_EXE_takeover_demo_motion` count = 0); it is a demo, not a test fixture |
| Demo/test-child bins (`takeover_demo*`) | **stay in root package for the safe step** | Integration tests rely on `env!("CARGO_BIN_EXE_<name>")`, which Cargo only injects for binaries of the same package as the test. Moving them to another package breaks all `CARGO_BIN_EXE_*` references. See §5.3 for consolidation alternatives. |
| `benchmark/`, `eval/`, `scripts/fetch_bevy_examples.sh`, `fixtures/`, `fuzz/` | remain repo data/scripts | Tooling reads them relative to repo root |

### 2.3 Internal-access seam for tooling

Phase 2 must verify that moved modules only use the narrowed public API. Expected
edge cases:

- `benchmark` / `evaluation` / `sweep` use `battery::{run_with_config, BatteryConfig}`,
  `scenario` and `report` (including state-trace readout). Ensure
  those types are in the `report`/`battery` public façade, or keep a feature-gated
  `#[doc(hidden)]` internal view.
- `sweep` uses `plugin::{ENV_SCENARIO, ENV_SEED}` and `battery::BatteryError` — keep
  these public in `plugin`/`battery` anyway (they are user env contract).
- `fuzz` needs `input::action::Action` and action-delivery internals. Prefer moving
  the encoding/decoding pure part into the tooling crate and exposing only the
  minimal harness entry from a feature-gated internal module, or moving the delivery
  shim into the fuzz crate. Do **not** widen the default public graph just for fuzz.
- Do not leak `tooling`-only modules back into the published package `include` list;
  root `include` already ships `/src/**` only (and excludes `/src/bin/**`), so the new
  crate is excluded from `cargo package` automatically.

### 2.4 Tests/fixtures references to moved code

- `tests/` has **zero** references to `bevy_playtest::benchmark`,
  `bevy_playtest::evaluation`, or `bevy_playtest::fuzz` (grep census).
- `tests/it/sweep.rs` (5 tests) is the only integration file using
  `bevy_playtest::sweep`; it also spawns `takeover_demo_input` and
  `takeover_demo_crash`. Per acceptance it is **deleted, not ported** (see §3).
- Unit test blocks `#[cfg(test)]` inside `benchmark.rs` (62 test-ish lines/asserts),
  `evaluation.rs`, `sweep.rs`, `fuzz.rs` travel with the moved modules; if they are
  screening-only scaffolding they may be dropped in the tooling crate to avoid
  building/linking tests in CI — keep only the pure-logic ones that are cheap.
- `fixtures/` reference only the public consumer API (`bevy_playtest::battery`,
  `PlaytestPlugin`, `PlaytestDefaultPlugins`, `discovery::surface::*` in
  `known_answer` tests). Keep those paths valid or update `known_answer` fixtures
  with the facade in Phase 2.
- Docs referencing moved/public-removed paths to update in Phase 2:
  `docs/how-to/how-to-sweep-seeds.md`, `fuzz-bot-operations.md`,
  `docs/explanation/exploration-targets.md`, `benchmark/README.md`, `fuzz/README.md`,
  `docs/reference/report.md` (`state::` → `report::`), `docs/reference/battery.md`,
  `docs/how-to/how-to-get-junit-xml-for-ci.md`, `docs/how-to/how-to-shrink-a-failure.md`,
  `docs/reference/minimize.md`, `docs/reference/scenario-schema.md`,
  `docs/reference/surface-entry-schema.md`, `README.md`.

### 2.5 Bin count and build effect

Current bins declared in root `Cargo.toml`: **22** (20 `takeover_demo*` + 2
tooling). Of those, **5** (`cwd_check`, `gpu_panic`, `panic_generic`,
`stderr_grandchild`, `stderr_grandchild_exit`) are pure-std protocol children with
no Bevy codegen/link, so their marginal cost is near zero; the remaining Bevy-linked
demo/test children are the profile's 15–18 s-each population.

- Step 2a (move tooling modules + 2 tooling bins): root bin count **22 → 20**;
  tooling crate has 2 bins. Because `cargo nextest archive --lib --tests` does not
  build bins, this removes those bins from `cargo build --tests` / default
  `cargo check` / full codegen builds only if root build previously compiled them
  (they are `required-features = ["takeover"]`, default-on). Expected root lib
  package compile/check shrinks by ~3.6k LOC and 2 codegen units.
- Step 2b (delete/move unused `takeover_demo_motion`): **20 → 19**.
- Step 2c (candidate, measure before commit): consolidate Bevy-linked test-child
  demos. Because tests use `CARGO_BIN_EXE_*`, consolidation requires either (a) a
  multi-personality single binary dispatched by argv[0], with test helper symlinking
  it to legacy names in a temp/out dir, or (b) keeping tiny protocol children and
  merging the 14 Bevy-linked demos into 1–2 binaries. This is the only change that
  materially cuts the ~310 s aggregate codegen unit cost; do it as a separately
  measured Phase 2 step, not bundled with the API rename.

---

## 3. Scaffolding-only test inventory

Definitive scaffolding-only integration tests (should die with the move, **not** be
ported):

| File | Tests | Why it dies |
|---|---|---|
| `tests/it/sweep.rs` (406 LOC) | 5 sweep subprocess `#[test]`s | Exercises only the moved `bevy_playtest::sweep` tooling and its demo children; `sweep` leaves the published crate. Remove `mod sweep;` from `tests/it/main.rs`. |

Unit tests that travel with moved source:
`benchmark::tests`, `evaluation::tests`, `sweep::tests`, `fuzz::tests` (51
nextest-runnable tests; 54 source `#[test]` annotations counting doc-comment
mentions). They were restored into `crates/bevy_playtest_tooling/src/*.rs` and run
in required CI via the workspace archive (`-p bevy_playtest -p
bevy_playtest_tooling --lib --tests`); the fuzz round-trip tests are the ones
promised by the fuzz how-to.

Tests in `tests/it/` that are **not** scaffolding-only but are coupled to modules
becoming private (updated to the new public façade where one exists, or left
after a documented white-box helper behind `report::__internal` — **not** deleted as scaffolding):

- `tests/it/census.rs` (uses `discovery::census::*` — keep public if census stays in
  report-facing discovery, otherwise move in-crate)
- `tests/it/ui_surface.rs`, `tests/it/entities_on_screen.rs`
  (discovery report types; `tests/it/a11y_tree.rs` was retired by the discovery shrink)
- `tests/it/state_digest.rs` (`digest`), `tests/it/driver_smoke.rs` and many
  `driver::*` imports (`driver`), `tests/it/held_invariants.rs` (`held`),
  `tests/it/verification_depth.rs` (`replay`/`enums`/`sinks`),
  `tests/it/golden.rs`/`golden_verdict_informational.rs` (`state`),
  `tests/it/explorer*.rs` (`driver`), `tests/it/report_integrity.rs` (`sinks`),
  `tests/it/minimize.rs` (`minimize` stays public),
  `tests/it/params.rs` (`params` via `scenario` or
  `battery`), `tests/it/motion_compile.rs` (scenario grammar).
- These are white-box integration tests because they live outside `src/`. When a
  module becomes private, the test must either use the new façade or be moved into
  the module's own `#[cfg(test)]` unit tests; do not leave them referencing removed
  paths.

Expected net test suite effect: **−1 integration file / −5 tests** from the single
`tests/it` binary (~406 LOC removed from the 46k-LOC suite). Compile/link delta is
small (single binary), runtime delta is the removed process-spawning sweep tests;
remove `mod sweep;` regardless to keep `tests/it` building.

---

## 4. Breaking-change schedule

These changes are public-API breaking under Rust semver. The project is pre-1.0 and
CHANGELOG practice confirms that removals ship in minor bumps (e.g. `0.40.0`
"remove old exploration bot", `0.43.0`/`0.44.0` oracle pruning under minor releases),
and `release-plz.toml` documents `breaking -> minor` for `v0.x`.

**Scheduled version: `0.46.0`** (pre-1.0 minor after the `0.45.0` release that
landed on main during Phase 2). The original analysis recommended `0.45.0`;
`0.5.0` is numerically *lower* than `0.44.0`/`0.45.0` and cannot be the next
release (post-1.0-style renumbering is not indicated by the changelog). Schedule an explicit breaking-change note in the release PR/CHANGELOG
`[Unreleased]` under `### Breaking changes` (and verify it survives release-plz /
git-cliff; if generated changelog strips manual sections, add a dedicated
`docs/dev/breaking-changes-0.46.md` linked from the PR and release notes). Do not
ship this inside a patch release.

Exact removed/renamed items and one-line migration notes:

### 4.1 Modules moved/removed

| Removed/renamed | Migration |
|---|---|
| `bevy_playtest::benchmark::*` | Moved to unpublished workspace crate `bevy_playtest_tooling::benchmark`; use `cargo run -p bevy_playtest_tooling --bin bevy_playtest_bench`. |
| `bevy_playtest::evaluation::*` | Moved to `bevy_playtest_tooling::evaluation`; use `bevy_playtest_tooling` bin `bevy_playtest_eval`. |
| `bevy_playtest::sweep::*` (`SweepConfig`, `SweepReport`, `SweepVerdict`, `SweepMember`, `SweepFinding`, `DEFAULT_SWEEP_SEEDS`, `MAX_PARALLEL`, `run_sweep`, `run_sweep_and_gate`) | Moved to unpublished tooling crate; the documented sweep how-to no longer compiles from the published crate. |
| `bevy_playtest::fuzz::*` and Cargo feature `fuzz` | Removed from published crate; fuzz support lives in tooling/fuzz workspace and `fuzz/Cargo.toml` stops depending on the `fuzz` feature. |
| `bevy_playtest::state::*` | Use `bevy_playtest::report::*` (`PlaytestReport`, `Violations`, `ViolationEntry`, `Metrics`, `FindingSummary`, `NearMissRow`, `ReportCapture`, `Ensured*`, `Coverage*`, `canonical_target`, serialized enums). |
| `bevy_playtest::enums::*` | Grammar enums (`BotType`, `InvariantRule`, `CheckOp`, `TargetSelector`, `SpatialFrame`) via `scenario`; result/status enums (`PlaytestStatus`, etc.) via `report`. |
| `bevy_playtest::rules::FindingRule` | `bevy_playtest::report::FindingRule`. |
| `bevy_playtest::junit::{xml_escape, reports_to_junit}` | `bevy_playtest::report::{xml_escape, reports_to_junit}`. |
| `bevy_playtest::issues::*` | Removed with the issue DB / mint / flock subsystem. |
| `bevy_playtest::summary::*` | Internal; battery still emits summary automatically (`ENV_SUMMARY` documented in `report`/environment docs). |
| `bevy_playtest::params::*` | Loader helpers re-exported through `bevy_playtest::scenario::*` (e.g. `scenario::{prepare, scenario_from_document, ScenarioOverrides, ENV_PARAMS}`); env token constants also via `scenario::*`. |
| `bevy_playtest::replay::*` | Module internal. Replay certification was withdrawn (`verify_replay` rejected); `StateDigest` remains under `report` for opt-in `record_digest`, and comparison helpers are test-only internals. |
| `bevy_playtest::driver::*` | Module private; root `bevy_playtest::run_scenario` remains; `FrameTimingStats`/`RunState`/`RunViolations`/`CursorInputResource` via `report` if kept in public signatures, otherwise internal. |
| `bevy_playtest::digest::*`, `::ensure::*`, `::held::*`, `::injected::*`, `::invariant_eval::*`, `::sinks::*`, `::episode::*`, `::motion_compile::*` | Implementation detail; no public replacement. Serialized report fields remain under `report`. |
| `bevy_playtest::input::action::Action` (was `fuzz`-gated) | No longer public; fuzz tooling owns its action encoding. |
| `bevy_playtest::discovery::{bei, lw, source_scan, capture_rig, provenance, unconsumed_messages, captures}` | Implementation detail (hidden); report-facing discovery types are exposed under `bevy_playtest::discovery` (report fields are typed through them; `report` does not re-export discovery types). |
| `bevy_playtest::discovery::{surface, state_trace, ui_surface, entities_on_screen, census, lw, bei, provenance}` | Submodule paths flattened into `bevy_playtest::discovery`; `a11y_tree`/`render_liveness` retired by the discovery shrink; public discovery types are re-exported from `bevy_playtest::discovery` (not `report`). |

### 4.2 Narrowed-but-kept modules

- `battery`: keep runner/config/expect helpers; trim any accidental internals.
- `scenario`: keep grammar + validation; absorb params/motion entry points.
- `minimize`: keep `FailureSignature`, `MinimizeError`, `MinimizeOutcome`,
  `minimize_failure*`, `DEFAULT_MAX_REPLAYS`; hide `ddmin_minimize*` and
  `ReplayInputs`/`replay_scenario*` unless a documented caller needs them.
- `plugin`: keep plugin/env/exit-code contract; any `TakeoverConfig` fields not
  needed by plugin users can be hidden in a follow-up, not part of this breaking
  wave unless required.

Root re-exports (`run_scenario`, `BatteryConfig`, `PlaytestPlugin`,
`PlaytestDefaultPlugins`, `exit_code`) are unchanged.

---

## 5. Measured build/CI impact targets

No percentage target is committed ahead of Phase 2 measurement. Predictions below
are arithmetic extrapolations from the profile anchors; each step is verified with
timed commands before the target is recorded.

### 5.1 Predicted deltas per step

All deltas are relative to the measured baseline on the same machine/load; cold
deltas are small because dependencies dominate. Use the **bin/unit-time** numbers as
the meaningful signal and verify wall time under a quiet load pass.

| Step | Change | Predicted default check (46.4 s) | Predicted all-features check (48.6 s) | Predicted all-targets check (55.5 s) | Predicted test-build (122.0 s local / 3m21 CI) | Predicted bin codegen |
|---|---|---|---|---|---|---|
| A. Tooling split (move 4 modules + 2 bins) | −3.6k LOC in lib, −2 root bins, remove `fuzz` feature | **−0.3 to −1.0 s** (lib unit metadata only; 75% is deps) | **−0.4 to −1.2 s** | **−0.8 to −2.0 s** (30→28 root targets) | **−3 to −6 s** CI build (2 Bevy-linked bins removed; tests unchanged; ~30–36 s summed unit at ~6.8× parallelism) | **−30 to −36 s summed**, ~−5 s wall full build |
| B. Delete `tests/it/sweep.rs` | −1 file / 5 tests / 406 LOC | 0 | 0 | ~0 (single test binary) | **−0.2 to −0.5 s compile/link**; runtime removes sweep subprocess tests (measure nextest run delta; expected well under 1 min) | 0 |
| C. Move/delete `takeover_demo_motion` | −1 Bevy-linked bin | ~−0.1 s | ~−0.1 s | ~−0.4 s | **−1 to −3 s** CI test-build (one bin unit) | **−15 to −18 s summed**, ~−2 s wall |
| D. Consolidate 14 Bevy-linked demo bins → 1–2 (candidate) | −12 or −13 bins | ~−1 to −3 s | ~−1 to −3 s | **−4 to −6 s** | **−20 to −35 s** CI test-build (12×~16 s unit ≈192 s summed) | **−180 to −220 s summed**, ~−27 to −32 s wall full build |
| E. Narrow public modules only (no move) | lib visibility/reexports | ~0 ±0.5 s | ~0 ±0.5 s | ~0 | ~0 | 0 |

Caveat on Step A/D: Bevy-linked bins share dependency rlibs; summed unit-time is
the profile's measured metric and wall savings are bounded by critical path and
parallelism (profile's ~6.8× average). Do not claim wall reductions larger than the
measured codegen unit share. Step A/D are the only ones touching bin-heavy codegen;
cold `cargo check` wins are necessarily modest because 49% of summed compile time
is the Bevy/wgpu ecosystem and ~35 s is a dependency floor.

### 5.2 CI accounting (target: ≤0 added minutes)

| Workflow/job | Baseline | Effect of plan | Predicted delta |
|---|---|---|---|
| `ci.yml` `test-build` | 3m21s | Root test-build archive includes `-p bevy_playtest -p bevy_playtest_tooling --lib --tests`, so the restored tooling unit tests are required coverage; tooling lib tests are small and link once; sweep integration tests are gone and root lost 2 tooling bins | **target −0 to −40 s**; added tooling tests run in <1 s total, compile delta tiny |
| `ci.yml` `test (1..3)` | 3m28–4m25s | fewer tests (sweep removed), no new suites | **≤0** (slightly faster) |
| `ci.yml` `lint` | 1m25s | Required clippy is scoped to `-p bevy_playtest --all-targets --all-features`; a compile-only `cargo check -p bevy_playtest_tooling --all-targets --all-features` step covers the tooling crate without codegen/link | **target ≤0 added**; compile-only check replaces previously linted root tooling bins |
| `ci.yml` `fixtures` | **7m04s** | Profile: single job, gates only its own consumer contract, not the harness test suite. Evidence-based simplification proposal: keep the fast contract checks on PRs (release-purity guard + flagless breakout UX pin, or a single representative fixture), move the full 10-fixture battery tier to a nightly/scheduled or manual job; remove full `fixtures` from required `ci` needs only after confirming branch-protection intent | Aggregate billed CI **−~6 to −7 min per PR run** for the moved tier; wall-clock improvement only if the retained test path becomes critical. This workflow simplification is a follow-up; the implementation change only updates existing build commands and adds the minimal tooling compile check. |
| `ci.yml` `ci` aggregate | 3s | unchanged shape | 0 |
| `evaluate.yml` | 56m34s critical path, ≈4h30m aggregate | Tooling crate changes don't shorten runtime, but path filter should include `crates/bevy_playtest_tooling/**` when tooling changes; no new required job | **0 added**; optionally reduce PR quick evaluation matrix if desired (not this item) |
| `benchmark.yml` | matrix of 50 variants | Build command changes to `-p bevy_playtest_tooling --bin bevy_playtest_bench`; cache target dir unchanged | **0 added** (same binary compiled from tooling crate; root no longer builds it for this workflow) |
| `release-plz` / package | root package only | Tooling crate `publish = false`; workspace metadata means root publish still only ships `/src/**` (excludes `/src/bin/**`) | 0, but verify `cargo package --list` has no tooling paths |

### 5.3 CI workflow simplifications (follow-ups; implementation only updates existing jobs)

1. **Stop gating PRs on the full `fixtures` matrix.** The profile shows `fixtures`
   is a 7m04s single unsharded job; the full battery tier is already capped at
   `--test-threads 2` and the consumer-contract hallucination risk is covered by
   tests + the breakout UX/release-purity pins. Split into:
   - PR smoke: release-purity guard + flagless breakout UX pin (keep isolation
     contract, no full 10-game battery), or a single fast fixture.
   - Nightly/manual: full 10-fixture battery tier.
   This is evidence-based and removes ~7 min of per-PR billed CI with no loss of
   harness test coverage.
2. **Keep `lint` scoped to the published crate after workspace expansion** to avoid
   the tooling crate silently adding clippy/codegen minutes; add a cheaper
   `cargo check -p bevy_playtest_tooling --all-targets --all-features` only if
   desired in a non-required job.
3. **Evaluate/benchmark path filters:** when tooling moves, add
   `crates/bevy_playtest_tooling/**` to their path filters and change build
   commands to `-p bevy_playtest_tooling`; they remain non-required workflows.
4. **Delete/skip work that no longer exists:** remove any workflow step that
   assumed root package bins `bevy_playtest_bench`/`bevy_playtest_eval` (only
   `evaluate.yml`/`benchmark.yml` currently reference them; both are non-required).

### 5.4 What this plan does *not* promise

- No arbitrary “API surface reduced by X%” or “check time improved by Y%” headline.
  Cold check is dependency-bound; the honest committed metrics after Phase 2 are the
  measured deltas in the table (especially bin codegen and `test-build`), plus
  **29 → 6 top-level public modules** (28 at analysis time) and **−1 integration test file / −5 tests**.
- It does not split the 81k-LOC lib monolith (separate discovery-shrink/architectural
  work). Module visibility changes don't change the one-unit
  lib compile cost.

---

## 6. Risk register

| Risk | Impact | Mitigation |
|---|---|---|
| Discovery-shrink change overlapped `src/discovery` + docs | Merge conflicts in `src/lib.rs`, discovery façade, docs | Rebased Phase 2 onto the merged discovery shrink, preserving its retired a11y/render-liveness probes, feature docs, golden count (31), and census (76); re-ran the discovery public-item census before finalizing the façade. |
| Tooling crate needs crate-internal APIs (`state_trace`, `input::action`, delivery) | Either leaks surface back into public API or tooling fails to compile | Audit imports first in Phase 2 (`cargo check -p bevy_playtest_tooling`); route report-facing types through `report`; for fuzz use a tooling-owned encoder or a feature-gated `#[doc(hidden)]` internal seam, not default public modules. |
| `CARGO_BIN_EXE_*` breaks if demo bins move | ~10 integration suites fail to compile | Keep demo bins in root package in Step A; consolidate only with an explicit test-helper binary-path indirection (symlink/argv[0]) and verify all 18 `CARGO_BIN_EXE_*` names. |
| Workspace expansion accidentally pulls tooling into CI/package/release | Adds CI minutes; publishes unpublished crate; fixtures lockfile drift | `publish = false`, `exclude = ["fixtures","fuzz"]`, verify `cargo metadata --no-deps` and `cargo package --list`; adjust root `include`; keep tooling out of required lint/nextest archive or measure ≤0 delta. |
| Release-plz changes version/classification or strips manual breaking note | Breaking-change note lost, wrong bump | Run `release-plz` in dry-run/PR flow; inspect `release-plz.toml` `semver_check`; schedule explicit `0.46.0` release PR with manual `### Breaking changes` and a checked-in `docs/dev/breaking-changes-0.46.md` fallback. |
| Feature-combination guards break (`in-process`, `input-readers`, `--all-features`) | CI lint guard fails | After moving `fuzz` feature/modules, run `cargo check --locked --no-default-features --features in-process`, `--no-default-features --features input-readers`, `--all-features`; ensure the `takeover` feature chain is unchanged. |
| Removing `pub mod`s breaks `tests/it` external-crate imports | Compile errors across ~30 test files | Inventory in §3: update tests to new façade or relocate white-box tests into `src` unit tests stepwise; `cargo check --all-targets --all-features` after each module batch. |
| `unnameable_types` / rustdoc warning after narrowing | `cargo doc -D warnings` or clippy fails | Every public field/function type must be reachable through `report`/`scenario`/`discovery`; verify `cargo doc --locked --no-deps --all-features` with `RUSTDOCFLAGS=-D warnings`. |
| Bin consolidation changes test timing/races via argv[0] dispatch | Flaky subprocess tests | Measure candidate separately; prefer unique symlink paths per test, preserve `current_exe` names; fallback is keep bins and accept only tooling-bin savings. |

---

## 7. Step ordering and verification commands

All commands below were run in Phase 2 after the discovery shrink merged; Phase 1
ran only read-only inspection (no test suites). Each step should be a separate commit/PR slice so CI
impact can be measured and rolled back independently.

### Step 0 — Rebase and re-baseline
- Rebase branch on merged main (discovery-shrink change included). Re-run census:
  `grep -nE '^pub mod ' src/lib.rs`
- Verify clean worktree and record baseline commit.
- **Verify:** `git status --porcelain` empty; `grep -c '^pub mod ' src/lib.rs` = 29 (post-settle/discovery-shrink main)
  (or updated count if the discovery shrink changed modules).

### Step 1 — Move tooling crate + bins (behavior-preserving move)
1. Create `crates/bevy_playtest_tooling/Cargo.toml` + `src/lib.rs` re-exporting
   moved modules; move `benchmark.rs`, `evaluation.rs`, `sweep.rs`, `fuzz.rs` into it
   (temporarily keeping imports compiling via root public paths; adjust `fuzz`
   feature/dependency in the same step or a follow-up).
2. Move `src/bin/bevy_playtest_bench.rs`, `src/bin/bevy_playtest_eval.rs` to tooling
   crate; add `[workspace] members = [".", "crates/bevy_playtest_tooling"]` and
   `exclude = ["fixtures", "fuzz"]` to root; remove those `[[bin]]` entries and
   moved `pub mod`s (`benchmark`, `evaluation`, `sweep`, `fuzz`) from root.
3. Update `fuzz/Cargo.toml` dependency path/feature accordingly; keep `libfuzzer-sys`
   outside root.
4. Update `docs` references later unless compile-sensitive.
- **Verify:**
  - `cargo metadata --no-deps --format-version 1 | jq '.workspace_members'`
  - `cargo check --locked --workspace --all-features` (refresh lockfile if needed:
    commit `Cargo.lock` change)
  - `cargo check --manifest-path fuzz/Cargo.toml` (tooling/fuzz path compiles)
  - `grep -c '^\[\[bin\]\]' Cargo.toml` = 20 (2 tooling bins removed)
  - `cargo package --list -p bevy_playtest | grep -v '^src/'` sanity (no tooling)
  - Timed measurement (quiet machine, record load average): `cargo clean && /usr/bin/time -f %e cargo check --locked --all-features --all-targets`
    and `cargo clean && /usr/bin/time -f %e cargo build --locked --tests` —
    compare against 55.5 s / 122.0 s anchors; record the result.

### Step 2 — Delete scaffolding-only sweep test
- Remove `tests/it/sweep.rs` and `mod sweep;` in `tests/it/main.rs`.
- **Verify:** `grep -rn 'bevy_playtest::sweep' tests/` empty;
  `cargo check --locked --all-targets --all-features`; run only targeted battery
  tests later in CI (not Phase 1/this analysis).

### Step 3 — Public façade narrowing (in small batches, starting with `report`)
1. Add `src/report.rs` (or `report/mod.rs`) re-exporting `state` report types,
   `rules::FindingRule`, `junit`, `enums`/`replay`/`driver`
   result types, and selected `discovery` types. Keep internal modules private.
2. Flip root modules to `mod` (private) batch by batch: `state` → `report`; `rules`,
   `junit`, `enums`, `params`, `replay`, `driver`, `digest`, `ensure`,
   `held`, `injected`, `invariant_eval`, `sinks`, `episode`, `motion_compile`,
   `summary` → private; re-export needed entry points on `scenario`/`battery`/
   `report`/`plugin`. Narrow `discovery` per the merged discovery-shrink result and `minimize`
   internals.
3. Update `tests/it` imports to façade-or-internal relocation; update
   `fixtures/known_answer/tests/{measure,mutation}.rs` if `discovery::surface` path
   changes.
- **Verify:**
  - `grep -c '^pub mod ' src/lib.rs` **≤10** (target 7)
  - `cargo check --locked --no-default-features --features in-process`
  - `cargo check --locked --no-default-features --features input-readers`
  - `cargo check --locked --workspace --all-features --all-targets`
  - `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --all-features`
  - `cargo clippy --locked -p bevy_playtest --all-targets --all-features -- -D warnings`
  - `cargo test`/nextest only in Phase 2 validation after targeted compile passes
    (per standing no-overtesting directive, run scoped suites during development;
    full CI validates).

### Step 4 — Bin reduction candidate (only after Step 1 measurement)
- Optionally relocate/delete unused `takeover_demo_motion`; optionally consolidate
  Bevy-linked demo children with argv[0] dispatch + test helper.
- **Verify:** `ls src/bin` inventory matches expected count; every
  `env!("CARGO_BIN_EXE_*")` name resolves (`grep -rho 'CARGO_BIN_EXE_[a-z_0-9]*' tests/ | sort -u`);
  timed `cargo build --locked --tests` delta against Step 1; targeted
  battery/takeover_e2e/lint/params/input_delivery suites pass (Phase 2).
- If measured delta is not clearly positive, stop at Step 1/3 and keep bins.

### Step 5 — CI workflow simplification (separate PR, after code moves land)
- Update `evaluate.yml`/`benchmark.yml` build commands to
  `cargo build -p bevy_playtest_tooling --bin ...` and add tooling paths to filters.
- Split `fixtures` into PR smoke vs nightly full battery (proposal §5.3); keep `ci`
  required aggregate shape intact.
- Scope `lint` package or add non-blocking tooling check; confirm `test-build`
  archive excludes/doesn't add tooling test compile time.
- **Verify:** workflow YAML syntax/lint; `cargo metadata` package list; compare
  `ci.yml` run duration and `test-build` duration before/after; confirm aggregate
  CI minutes ≤0 added (expected reduction from fixtures split).

### Step 6 — Breaking-change note and release
- Add `### Breaking changes` entry to `CHANGELOG.md` `[Unreleased]` (and fallback
  `docs/dev/breaking-changes-0.46.md`), list §4 migrations, schedule `0.46.0`.
- **Verify:** `cargo package --list`; `release-plz` dry-run/PR labels version
  `0.46.0`; docs build; grep no lingering removed paths in README/docs (or
  documented as tooling-only).
