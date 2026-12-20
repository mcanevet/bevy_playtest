//! bevy_playtest: playtesting harness for Bevy games.

// A public item whose type lives in a private module cannot be named
// by users; make CI fail on it.
#![warn(unnameable_types)]

#[cfg(feature = "takeover")]
pub mod battery;
#[cfg(feature = "takeover")]
pub mod benchmark;
pub mod digest;
pub mod discovery;
pub mod driver;
pub mod ensure;
pub mod enums;
pub mod episode;
#[cfg(feature = "takeover")]
pub mod evaluation;
#[cfg(feature = "fuzz")]
pub mod fuzz;
pub mod held;
pub mod injected;
#[cfg(feature = "fuzz")]
pub mod input;
#[cfg(not(feature = "fuzz"))]
mod input;
pub mod invariant_eval;
pub mod issues;
pub mod junit;
pub mod minimize;
pub mod motion_compile;
mod oracle;
pub(crate) mod oracles;
pub mod order_fragility;
pub mod params;
#[cfg(feature = "takeover")]
pub mod plugin;
pub(crate) mod progress;
#[cfg(feature = "takeover")]
mod radio_group;
pub mod replay;
mod resource_world;
pub mod rules;
pub mod scenario;
pub mod settle;
pub mod sinks;
#[cfg(feature = "snapshot")]
pub mod snapshot;
pub mod state;
pub mod summary;
#[cfg(feature = "takeover")]
pub mod sweep;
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
