//! bevy_playtest: playtesting harness for Bevy games.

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
mod issues;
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
mod replay;
pub mod report;
mod rules;
pub mod scenario;
mod settle;
mod sinks;
#[cfg(feature = "snapshot")]
pub mod snapshot;
mod state;
mod summary;
mod system_error;
pub(crate) mod verdict;

/// Convenience re-export: run a scenario, get a report.
pub use driver::{run_scenario, run_scenario_with_archive};

#[cfg(feature = "takeover")]
pub use battery::BatteryConfig;
#[cfg(feature = "takeover")]
pub use plugin::PlaytestDefaultPlugins;
#[cfg(feature = "takeover")]
pub use plugin::{exit_code, PlaytestPlugin};

/// Convenience re-exports for the settle prelude's game-facing API
/// (issue #299): the readiness hook, the replay-pass resource and its
/// pass labels.
pub use settle::{Pass, PlaytestSettleReady, ReplayPass};
