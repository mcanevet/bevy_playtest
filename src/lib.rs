//! bevy_playtest: playtesting harness for Bevy games.
//!
//! # Supported public facade
//!
//! The documented, supported integration surface is intentionally small:
//!
//! - [`PlaytestPlugin`] and [`PlaytestDefaultPlugins`] (feature `takeover`)
//!   to run a game binary under the takeover contract;
//! - [`battery::run`], [`battery::run_and_expect_clean`] and
//!   [`battery::BatteryConfig`] for subprocess tests (`takeover`);
//! - [`Scenario`](scenario::Scenario), [`run_scenario`],
//!   [`PlaytestReport`](report::PlaytestReport),
//!   [`exit_code`], and [`PlaytestSettleReady`].
//!
//! Everything else public is **opt-in or advanced** and exists to support
//! specific restored capabilities or explicit workflows:
//!
//! - [`scenario`] re-exports the full scenario grammar, validation/lint
//!   helpers, parameters/presets (`params`), settle types, and key/chord
//!   normalizers.
//! - [`report`] carries the complete report and finding vocabulary,
//!   including invariant metadata. Report fields whose types live in
//!   `crate::discovery::*` are reachable through [`discovery`]; `report`
//!   does not re-export discovery types. Its `__internal` module is a
//!   doc-hidden white-box seam for this repository's tests and the
//!   unpublished tooling crate.
//! - [`discovery`] exposes report-facing discovery types (UI surface,
//!   state trace, capability census, declared-input readers). The
//!   `input-readers` feature adds the opt-in Leafwing and
//!   bevy_enhanced_input readers.
//! - [`battery`] also exports explicit-config, expected-finding and
//!   parameter-override helpers used by authored scenarios and fixtures.
//! - [`minimize`] (feature `minimize`), `ensure` (feature `ensure`),
//!   and `screen`/`render` captures are quarantined, non-default opt-in
//!   features. They are not part of the battery or required CI path.
//!
//! Feature gates: `default = ["in-process", "takeover"]`; `input-readers`
//! is opt-in; `ensure`, `minimize`, `render` and `screen` are quarantined
//! opt-ins; `tooling` is an internal seam for the unpublished tooling crate
//! and is not part of the documented API.

// A public item whose type lives in a private module cannot be named
// by users; make CI fail on it.
#![warn(unnameable_types)]

#[cfg(feature = "takeover")]
pub mod battery;
mod digest;
pub mod discovery;
mod driver;
#[cfg(feature = "ensure")]
mod ensure;
mod enums;
#[allow(dead_code)]
mod episode;
mod held;
mod injected;
mod input;
mod invariant_eval;
mod junit;
#[cfg(feature = "minimize")]
pub mod minimize;
mod motion_compile;
mod oracle;
pub(crate) mod oracles;
mod params;
#[cfg(feature = "takeover")]
pub mod plugin;
pub(crate) mod progress;
#[cfg(feature = "takeover")]
mod radio_group;
#[cfg(test)]
mod replay;
pub mod report;
mod rules;
pub mod scenario;
mod settle;
mod sinks;
mod state;
mod summary;
mod system_error;
pub(crate) mod verdict;

/// Convenience re-export: run a scenario, get a report.
pub use driver::run_scenario;

#[cfg(feature = "takeover")]
pub use battery::BatteryConfig;
#[cfg(feature = "takeover")]
pub use plugin::PlaytestDefaultPlugins;
#[cfg(feature = "takeover")]
pub use plugin::{exit_code, PlaytestPlugin};

/// Convenience re-export for the settle prelude's game-facing readiness
/// hook. The historical replay-pass labels are available under
/// [`scenario`] for code that still names them.
pub use settle::PlaytestSettleReady;
