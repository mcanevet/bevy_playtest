# Architecture decision: capability boundaries inside one crate

Status: accepted for incremental internal refactors. This record guides
maintenance; it is not public API documentation.

## Context

The public facade is already small (`PlaytestPlugin`, `battery`, `Scenario`,
`run_scenario`, `PlaytestReport`, exit codes). Internally, the driver and
reporting code coordinate a Bevy `App`, scenario validation, invariant
evaluation, optional discovery/readers/captures, process supervision and report
serialization.

At the time of this decision, several optional capabilities were compiled with
additive Cargo features (`takeover`, `input-readers`, `screen`, `ensure`,
`tooling`) but their state and glue were spread through the central run loop.
Cargo feature unification means these flags are not isolation boundaries; they
reduce compiled code but do not create ownership boundaries.

## Observed problems

- Optional capabilities leaked into `driver/run.rs` as feature-gated fields,
  setup/observe branches and finalization code. The driver had to know each
  capability's internals.
- `driver/run.rs`, `battery.rs` and `plugin.rs` each owned several unrelated
  concerns, making small changes require reading a large amount of surrounding
  code.
- Adding or changing an invariant rule touched the enum, flat scenario DTO,
  field ownership table, validation, evaluation, oracle registration and held
  evidence collection. The closed rule set had no single vertical owner.
- Optional discovery surfaces and report fields changed together, so the report
  contract did not have a clear owner.
- Existing boundaries worth keeping: `Oracle` has multiple real
  implementations, `crates/bevy_playtest_tooling` is an unpublished tooling
  boundary, and `doc-fixtures` is a compile-checked consumer.

## Alternatives considered

### 1. Keep the layout and fix issues locally

Minimal disruption and appropriate for urgent correctness fixes. Rejected as
the organizing principle because optional fields, cfg branches and multi-file
rule edits remain, and every new capability keeps increasing driver/report
coupling.

### 2. Capability-oriented modular monolith (chosen)

Keep one publishable library crate, with explicit internal ownership:

- **Contract**: scenario grammar/validation, rule vocabulary, parameters,
  verdict and report vocabulary.
- **Run engine**: driver phases, input delivery, oracle execution and invariant
  evaluation.
- **Capabilities**: discovery observers, input readers, captures, ensure and
  minimization. Each owns its feature gates, setup/observation/finalization
  glue and report contribution behind a narrow adapter.
- **Integration shells**: takeover plugin, battery process supervision,
  summary/JUnit output and CLI helpers. These depend inward; domain modules do
  not depend on process or rendering shells.

Use module privacy/`pub(crate)`/`pub(super)` to make dependencies visible,
exhaustive enums for closed sets, feature-gated capability modules with no-op
adapters where needed, and existing traits only where multiple real
implementations exist.

### 3. Workspace split into optional capability crates

This gives true compile/publish boundaries, but the report schema, scenario
grammar and engine hooks currently share internal types. Splitting now would
require a broad internal API before the right seams are known, plus workspace
versioning and build-matrix overhead without an independent implementer.
Rejected for now; revisit if a capability needs independent release or a real
build-time exclusion.

### 4. Trait/registry plugin system

Rejected: most capabilities have one implementation, and a dynamic registry
would add indirection without a second implementer. Keep traits for real
polymorphism such as the existing `Oracle` families.

## Decision

Adopt the capability-oriented modular monolith in one crate. Preserve the
documented public facade and existing crate boundaries. A new capability,
oracle or scenario construct should have one vertical owner; core orchestration
should see an adapter/contract rather than feature-gated internals.

Refactors are incremental and behavior-preserving: each step compiles under
the required feature combinations, keeps report/JSON output byte-identical
unless explicitly changed, and stays reviewable on its own. The first step is
the `input-readers` driver adapter; screen/ensure extraction and rule-family
localization are subsequent steps only if they prove worthwhile on their own.

## Limits and revisit conditions

- Some capability-level cfg gates remain. Required-core and all-features
  checks stay necessary.
- This record does not promise a strongly typed rule model or any particular
  file layout beyond ownership direction.
- Reconsider a crate split when a capability needs independent versioning or an
  external implementation, or when unified-feature build/CI cost becomes
  material.
- Reconsider trait abstractions only when at least two real implementations
  need swapping.
