//! Stable report and finding vocabulary.
//!
//! Everything a caller needs to read or construct a
//! [`PlaytestReport`] is re-exported here, keeping the public surface
//! focused on battery/scenario/report/plugin entry points.

pub use crate::digest::StateDigest;
pub use crate::enums::*;
pub use crate::held::HeldInvariant;
pub use crate::issues::{
    FindingAdjudication, GateOutcome, IssueEntry, IssueFile, IssueGateCounts, IssueMatch,
    IssueStatus, LoadOutcome, MintedIssues,
};
pub use crate::junit::{reports_to_junit, xml_escape};
pub use crate::replay::{compare, Divergence, FrameFingerprint};
pub use crate::rules::{FindingRule, Rule};
pub use crate::state::*;

/// Crate-internal helpers used by the repository's integration tests and
/// unpublished tooling crate. Not part of the documented public API.
///
/// Each re-export below is kept only because an external test binary or the
/// tooling crate cannot reach the private module; prefer the public
/// `report`/`battery`/`scenario`/`plugin`/`discovery` façades first.
#[doc(hidden)]
pub mod __internal {
    // White-box state-digest integration tests construct synthetic worlds
    // whose reflected resource names must not collide with the harness prefix.
    pub use crate::digest::{build_snapshot, compute_digest, resource_is_excluded, DigestSnapshot};
    // White-box tests register/observe the driver's live run state and
    // violation resource directly inside synthetic Apps.
    pub use crate::driver::{
        is_violation_informational_public, RunDiagnostics, RunState, RunViolations,
    };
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
    // Tooling-only seam for the unpublished fuzz/tooling crate and the
    // issue-DB white-box tests; never part of the documented API.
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
    pub use crate::input::learned::test_summary as learned_test_summary;
    #[cfg(feature = "tooling")]
    pub use crate::input::prepare_channels;
    #[cfg(feature = "tooling")]
    pub use crate::issues::fingerprint_hex;
}
