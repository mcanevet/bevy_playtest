# Architecture decision: capability boundaries inside one crate

Status: accepted, incremental.

## Context

`bevy_playtest` is a testing harness whose public contract is a small facade:
takeover/battery entry points, `Scenario`, `run_scenario`, `PlaytestReport`
and exit codes. Behind that facade the runtime coordinates a scenario, an
in-process driver around a Bevy `App`, optional observation capabilities,
process supervision and report serialization. The crate is large, and several
capabilities are compiled behind additive Cargo features.

This decision chooses the internal organizing principle for future refactors.
It does not authorize a rewrite, a public-API expansion, or a move to a
generic plugin framework.

## Problems observed in the current tree

1. **Optional capabilities leak into the core run loop as feature-gated
   branches.** There are 257 `#[cfg(feature = ...)]` sites in `src/`
   (`takeover` 105, `input-readers` 71, `screen` 38, `ensure` 33, `tooling` 7).
   Most of the optional glue is concentrated in `src/driver/run.rs` (3144
   lines): `RunCtx` carries dozens of optional fields and `setup`, `observe`
   and `finalize` repeatedly destructure cfg-gated members. Because Cargo
   features are additive and unified, this is not real build isolation; it is
   conditional source complexity inside the central loop.

2. **The central orchestration modules own too many responsibilities.**
   `RunCtx::finalize` (`src/driver/run.rs:2309`) is roughly 400 lines covering
   evidence, captures, invariant audits, delivery accounting, discovery
   reconciliation, verdict classification and report construction. `setup`
   and `observe` are similarly broad. `src/battery.rs` (2082 lines) combines
   subprocess supervision, filesystem preparation, reruns, expectation helpers
   and artifact writing. `src/plugin.rs` (2003 lines) combines takeover,
   environment validation, lint mode, headless checks and report output.
   Small changes to one concern require reading unrelated concerns in the same
   module.

3. **Adding or changing an invariant rule is not a localized change.** The rule
   vocabulary is spread across `src/enums.rs` (`InvariantRule`), the flat
   `Invariant` DTO in `src/scenario/mod.rs`, the shared field ownership table
   in `src/scenario/fields.rs`, per-rule validation in
   `src/scenario/validate/invariants/`, evaluation in `src/invariant_eval/`,
   recorder/audit registration in `src/oracle.rs` and `src/driver/oracles.rs`,
   and evidence collection in `src/held.rs`. A single rule such as
   `nodes_in_bounds` is referenced in 14 source files. The flat struct with
   optional fields for every rule also requires separate runtime validation to
   reject irrelevant combinations.

4. **Report and run vocabulary are intertwined with optional discovery
   surfaces.** `src/state.rs` contains the 1364-line serialized report model
   and `src/report.rs` exposes a broad re-export surface plus doc-hidden
   tooling seams. Report fields for optional readers/captures are cfg-gated in
   the state model, so the public report schema and capability modules change
   together. The documented facade is small, but internal ownership of the
   report contract is diffuse.

5. **Existing boundaries that already work should be kept.** The
   `Oracle` trait (`src/oracle.rs`) has multiple real implementations (the
   invariant families and always-on observers), so it is justified rather than
   decorative. `crates/bevy_playtest_tooling` is a real crate boundary for
   unpublished benchmark/evaluation/fuzz tooling, and `doc-fixtures` gives CI
   a compile-checked consumer boundary. Features alone do not provide that
   kind of dependency boundary, but neither does every capability need its own
   crate.

## Alternatives considered

### A. Keep the current module layout and only fix issues locally

What it is: retain the present technical-layer modules and continue targeted
fixes and cleanup in place.

What it solves here: minimal disruption, no moves, easy to review one patch at
a time; it is the right approach for urgent correctness fixes.

What it costs here: the cfg branches, optional fields and multi-file rule
edits remain; every new capability or oracle keeps increasing the cognitive
load in `driver/run.rs`, `state.rs` and `scenario`. It treats symptoms rather
than giving future changes a clear home.

Decision: retain as a fallback for emergency patches, but reject as the target
architecture.

### B. Capability-oriented modular monolith with inward boundaries (chosen)

What it is: keep one publishable library crate, but organize internals into
explicit zones with ownership rules:

- **Contract**: scenario grammar/validation, rule vocabulary, parameters,
  verdict and report/state vocabulary. This is the stable language of the
  harness and should not depend on process supervision or UI/rendering
  capabilities.
- **Run engine**: driver phases, input delivery, oracle execution and
  invariant evaluation. It consumes the contract and exposes the execution
  pipeline.
- **Capabilities**: discovery observers, declared input readers, captures,
  ensure/minimization, and optional evidence producers. Each capability owns
  its feature gates, setup/observation/finalization glue and report contribution,
  instead of scattering cfg branches through the run loop. A capability may
  depend on the contract and narrow engine hooks; the engine calls a stable
  internal adapter, not capability internals.
- **Integration shells**: takeover plugin, battery process runner, summary/JUnit
  output and CLI-facing helpers. They depend inward on the contract/engine and
  own process/environment concerns. They must not become dependencies of the
  domain modules.

Rust mechanisms to use: module privacy and `pub(crate)`/`pub(super)` to make
dependency direction visible, exhaustive enums for closed rule families,
feature-gated capability modules with no-op/empty adapters where the engine
must compile without them, and the existing `Oracle` trait only where there are
multiple real implementations. Bevy schedules/systems remain inside the
engine; no object-oriented strategy/abstract-factory layers are introduced.

What it solves here: removes most optional-capability cfg branches from
`driver/run.rs`; gives each capability one owner; makes report contributions
explicit; creates a place to localize rule metadata/validation/evaluation; and
keeps one version/artifact format while allowing later extraction if a real
boundary is needed.

What it costs here: new internal modules and adapter calls, careful access
visibility, and a migration sequence that preserves behavior. It does not
eliminate all cfg gates or make Cargo features into isolation boundaries; it
only stops them polluting unrelated core code.

### C. Workspace split into core and optional capability crates

What it is: one core contract/runtime crate plus separate crates for optional
quarantined capabilities (for example captures, ensure, minimize, input
readers) and the public facade.

What it solves here: true compile/publish/version boundaries; a consumer or CI
could omit or version a capability without compiling its code. It also gives
quarantine a real boundary rather than a feature flag.

What it costs here: the report schema, scenario grammar and engine hooks are
cross-cutting and currently share internal types; splitting them now requires
a broad internal API (or many traits) before the right seams are known, adds
workspace versioning/publish overhead and increases build-matrix complexity.
Most optional capabilities are still maintained in the same repository and
tested together; there is not yet an independent external implementer.

Decision: reject for now, revisit if a quarantined capability needs an
independent release cycle, an external implementation, or a real build-time
exclusion that feature unification defeats.

### D. Trait-based plugin registry for every capability/rule

What it is: a microkernel with traits/registries for oracles, observers,
readers, scenario constructs and report contributors.

What it solves here: could make adding a new implementation locally
registerable without editing central dispatch.

What it costs here: most capabilities currently have one implementation; a
registry adds dynamic dispatch/indirection and boilerplate without a second
implementer. Rust's exhaustive matching and Bevy's compile-time systems already
provide better safety for closed internal sets. Traits should remain for real
polymorphism such as the existing `Oracle` families, not invented for future
hypothetical plugins.

Decision: reject wholesale; keep narrow traits only where multiple real
implementations exist.

## Decision

Adopt **B: a capability-oriented modular monolith in one crate**, with explicit
ownership zones and capability adapters. Preserve the documented public facade
and existing crate boundaries; do not add a public extension trait or split
optional capabilities into crates until the revisit conditions below occur.

The organizing rule for changes is: **a new oracle, scenario construct or
capability should be owned by one vertical module; core orchestration should
see a small adapter/contract, not the capability's feature-gated internals.**

## Incremental plan

1. **Introduce an input-reader capability adapter in the driver.** Move
   Leafwing/BEI observation state, frame observation and reconciliation out of
   `RunCtx`/`driver/run.rs` into a dedicated module whose feature gates live
   inside that capability. Keep report fields and observable behavior
   byte-identical. (First refactor step in this change.)
2. **Do the same for screen captures and ensure glue.** Give capture/ensure
   setup, tick observation and final report contribution one owner each so
   `driver/run.rs` loses their cfg branches and fields.
3. **Split driver orchestration by phase.** Move finalization/report assembly
   and loop observation into private submodules while keeping `RunCtx` as the
   owned per-run state. Target smaller, testable phase boundaries rather than
   changing run semantics.
4. **Localize invariant rules.** Make one rule family own its field ownership,
   validation, evaluation and evidence contribution (eventually compiling the
   flat serde DTO into a validated rule-specific internal representation).
   Keep the JSON grammar and golden reports stable while reducing the number of
   files a new rule must touch.
5. **Keep integration shells thin.** Keep battery process concerns, plugin
   takeover/env concerns and summary/JUnit formatting behind their existing
   modules; move reusable pure helpers out only where a real second caller
   exists.
6. **Revisit crate boundaries deliberately.** If quarantined capabilities need
   independent build exclusion or external consumers, extract them as separate
   crates with a small public integration contract; do not simulate crate
   isolation with more feature flags.

## Consequences and limits

- The first steps are internal refactors; public facade and report format stay
  stable unless a later step explicitly changes one.
- Some feature gates remain by design at capability module boundaries. Cargo
  feature unification means tests must still cover all-features compatibility
  and required-core combinations.
- Module moves can produce noisy diffs; each step must compile, keep existing
  tests/goldens green, and be reviewable alone.
- The architectural choice improves locality and ownership, not raw line count
  overnight. Existing large files will shrink incrementally.
- We are not yet certain whether optional captures/ensure/minimize deserve
  separate crates; this record deliberately leaves that question open pending
  measured build/CI or external-consumer pressure.
- The record does not claim that a strongly typed rule representation can be
  introduced without schema-compatibility work; the migration must preserve
  the current JSON grammar and report fields.

## Revisit conditions

Reconsider a crate split when at least one of these is true:

- a capability must be published/versioned independently or implemented by a
  different crate;
- required CI/build time is materially harmed by compiling quarantined
  capabilities in the unified feature graph;
- an external consumer needs to implement an oracle/reader/capability without
  depending on internals;
- the capability adapter contract becomes larger than the capability itself.

Reconsider trait/registry abstractions only when there are at least two real
implementations that need swapping; otherwise keep enum dispatch or direct
module ownership.
