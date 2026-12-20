//! Single integration-test binary for the harness.
//!
//! Every suite is a module here instead of its own `tests/*.rs` target.
//! Each separate target statically linked a full debug Bevy (~400 MB per
//! binary), so ~30 targets meant ~30 link steps and a multi-GB `target/`
//! (and CI cache). One binary links once. Under cargo-nextest every test
//! still runs in its own process, so per-process exclusivity
//! (`run_scenario`'s capture state) is preserved.
//!
//! Under plain `cargo test` all suites share ONE process, so any test
//! that calls `run_scenario`, mutates the environment, or spawns
//! children that read `BEVY_PLAYTEST_*` variables must hold
//! `common::run_slot()` for its whole body.
//!
//! EXCEPTION: the `tests/log_*.rs` suites stay separate binaries. They
//! claim write-once process globals (the `log` logger slot, tracing's
//! global default) irreversibly, which would poison every other test
//! sharing their process under plain `cargo test`.
//!
//! Run one suite with e.g. `cargo test --test it explorer::` or
//! `cargo nextest run -E 'test(/^explorer::/)'`.

#[path = "../common/mod.rs"]
mod common;

mod action_effect;
mod battery;
mod bounds_oracle_twins;
// Capture-engine twins (runtime + schema): the engine and its
// grammar fields only exist under `screen`; gated so
// plain `cargo test` stays green (screen_liveness precedent).
#[cfg(feature = "screen")]
mod captures_attestation;
#[cfg(feature = "screen")]
mod captures_events;
#[cfg(feature = "screen")]
mod captures_runtime;
#[cfg(feature = "screen")]
mod captures_schema;
mod census;
mod component_check;
// BEI declared-tier live wire twins (T-BEI-5): real
// bevy_enhanced_input registrations under `run_scenario`. Gated:
// the reader module itself only exists with both features on.
#[cfg(feature = "input-readers")]
mod bei_reader;
mod cursor_teleport;
// Dangling-entity-reference twins (RED-first): the
// dangling_entity_ref invariant rule — game-owned components
// holding Entity values that point at despawned entities.
mod dangling_ref;
mod derived_transform_consistency;
mod doc_examples;
mod driver_smoke;
#[cfg(feature = "snapshot")]
mod dynamic_world_snapshots;
mod engine_clock_drivers;
mod ensure;
mod entity_containment;
mod entity_stagnation;
mod eventually_enters;
mod explorer;
mod explorer_replay;
mod explorer_scheduler;
mod fault_injection;
mod finding_summary;
mod forbidden_region;
mod frozen_world_detail;
mod golden;
mod golden_verdict_informational;
mod held_invariants;
mod input_delivery;
mod input_gamepad;
mod input_scroll;
mod input_trace;
mod isolation;
mod issue_db;
mod lint;
mod marker_union;
mod motion_compile;
// Multi-bot scenario twins (RED-first): the co-op grammar — two
// scripted players, one merged input stream. T-multi-1's BEI arm
// gates itself on bei-reader inside the suite module.
mod multi_bots;
// Measured accessibility-tree twins (RED-first; the dump is a
// `takeover` rider): real AccessibilityNode worlds walked with
// the hierarchy bevy_a11y documents.
#[cfg(feature = "takeover")]
mod a11y_tree;
// Measured entity-to-pixel projection twins (RED-first; the
// dump is a `takeover` rider): sprite/text/mesh entities
// projected to physical window pixels via the camera pipeline.
#[cfg(feature = "takeover")]
mod entities_on_screen;
mod negative_validation;
mod occupancy_cap;
mod order_fragility;
mod pairwise_global_frame;
mod pairwise_separation;
mod params;
mod progress_liveness;
mod radio_group;
mod resource_world;
// Drives the bevy_camera/bevy_render-typed API surface, which only
// exists under the feature; gated so plain `cargo test` stays green.
#[cfg(feature = "render")]
mod render_liveness;
mod report_integrity;
mod resource_check;
mod scenario_schema;
mod spawn_safety;
///  Behavioral battery for the pairwise-with-variable-margins oracle.
mod structure_clearance;
// Drives the capture rig and, for its GPU-positive cases, the real
// renderer; both only exist under the feature.
mod minimize;
#[cfg(feature = "screen")]
mod screen_liveness;
mod settle;
mod state_digest;
mod state_trace;
mod suggestion_distance;
mod sweep;
mod system_error;
mod takeover_e2e;
mod temporal_operators;
mod tracks;
mod ui_liveness;
mod ui_surface;
mod unconsumed_messages;
mod vacuous_invariant_rule;
mod verification_depth;
mod wrapped_keyboard;
