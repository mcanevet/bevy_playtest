//! Stable report and finding vocabulary.
//!
//! Everything needed to read or construct a [`PlaytestReport`] is
//! re-exported here. This is a deliberately broad advanced surface: the
//! supported integration facade is the plugin/battery entry points
//! (`PlaytestPlugin`, `PlaytestDefaultPlugins`, `battery::{run,
//! run_and_expect_clean, BatteryConfig}`), `scenario::Scenario`, root
//! `run_scenario`, `report::PlaytestReport`, root `exit_code`, and root
//! `PlaytestSettleReady`. `Scenario` and `PlaytestReport` are not crate-root
//! re-exports.
//!
//! The wildcard re-exports below keep the complete report/finding vocabulary
//! (including restored invariant kinds and their metadata) reachable without
//! duplicating a manual allowlist that can drift. Report fields whose types
//! live in [`crate::discovery`] are reached through that module; `report`
//! does not re-export discovery types.

pub use crate::digest::StateDigest;
pub use crate::enums::*;
pub use crate::held::HeldInvariant;
pub use crate::junit::{reports_to_junit, xml_escape};
pub use crate::rules::{FindingRule, Rule};
pub use crate::state::*;

/// White-box helpers used by the repository's integration tests and the
/// unpublished tooling crate. This module is `#[doc(hidden)]` and is not
/// part of the documented consumer API.
///
/// Each re-export is kept only because an external test binary or the
/// tooling crate cannot reach the private item; prefer the public
/// `report`/`battery`/`scenario`/`plugin`/`discovery` facades first.
#[doc(hidden)]
pub mod __internal {
    // White-box state-digest integration tests construct synthetic worlds
    // whose reflected resource names must not collide with the harness prefix.
    pub use crate::digest::{build_snapshot, compute_digest, resource_is_excluded, DigestSnapshot};
    // White-box tests register/observe the driver's live run state and
    // violation resource directly inside synthetic Apps.
    pub use crate::driver::{is_violation_informational_public, RunState, RunViolations};
    // White-box snapshot/entity tests assert harness-spawned entities are
    // excluded from game scans.
    pub use crate::injected::HarnessInjected;
    // White-box log/panic/isolation tests exercise the sink lifecycle directly.
    pub use crate::sinks::{
        bridge_won, capture_lost, drain, ensure_global_subscriber, install_panic_hook,
        set_capture_buffer_cap_for_test, set_capture_phase_for_test, subscriber_won,
        try_acquire_run, with_active_run_mutex_locked_for_test, Captured, RunGuard,
    };
    // Battery integration tests pin the summary artifact contract.
    pub use crate::summary::{emit, render_summary, ARTIFACT_DIR, ENV_SUMMARY};
    // Declared-input fixture contracts exercise reader/reconcile helpers that
    // are deliberately not part of the consumer-facing discovery surface.
    #[cfg(feature = "input-readers")]
    pub use crate::discovery::bei::{
        declared_key_pool as bei_declared_key_pool,
        pressed_keys_this_frame as bei_pressed_keys_this_frame, read_declared as bei_read_declared,
        tap_manager_pipeline as bei_tap_manager_pipeline,
    };
    #[cfg(feature = "screen")]
    pub use crate::discovery::capture_rig::phash_4b;
    #[cfg(feature = "input-readers")]
    pub use crate::discovery::lw::reconcile as lw_reconcile;
    // Tooling-only seam for the unpublished fuzz/tooling crate; never
    // part of the documented API.
    #[cfg(feature = "tooling")]
    pub use crate::driver::CursorInputResource;
    #[cfg(feature = "tooling")]
    pub use crate::input::action::Action;
    #[cfg(feature = "tooling")]
    pub use crate::input::adapter::{
        BotGamepadWriters, BotKeyboardWriters, BotMouseWriters, InputDeliveryLedger,
        KeyboardModifierState,
    };
    #[cfg(feature = "tooling")]
    pub use crate::input::deliver::{deliver_actions_system, ActionQueue};
    #[cfg(feature = "tooling")]
    pub use crate::input::prepare_channels;
}
