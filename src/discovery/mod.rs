//! What the harness can learn about a game's input surface and world.
//!
//! Discovery internals stay crate-private; the report-facing vocabulary is
//! re-exported here as the single public discovery surface.

#[cfg(feature = "screen")]
pub(crate) mod capture_rig;
#[cfg(feature = "screen")]
pub(crate) mod captures;
pub(crate) mod census;
#[cfg(feature = "takeover")]
pub(crate) mod entities_on_screen;
#[allow(dead_code)]
pub(crate) mod source_scan;
pub(crate) mod state_trace;
pub(crate) mod surface;
#[cfg(feature = "takeover")]
pub(crate) mod ui_surface;
pub(crate) mod unconsumed_messages;

pub use census::*;
#[cfg(feature = "takeover")]
pub use entities_on_screen::*;
pub use state_trace::*;
pub use surface::*;
#[cfg(feature = "takeover")]
pub use ui_surface::*;
