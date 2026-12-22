//! What the harness can learn about a game's input surface and world.
//!
//! Advanced/report-facing discovery vocabulary. Discovery internals stay
//! crate-private; the report-facing types (and the opt-in `input-readers`
//! reader types) are re-exported here as a single advanced surface. The
//! supported integration facade does not require importing this module.

#[cfg(feature = "input-readers")]
pub(crate) mod bei;
#[cfg(feature = "screen")]
pub(crate) mod capture_rig;
#[cfg(feature = "screen")]
pub(crate) mod captures;
pub(crate) mod census;
pub(crate) mod declared_common;
#[cfg(feature = "takeover")]
pub(crate) mod entities_on_screen;
#[cfg(feature = "input-readers")]
#[allow(dead_code)]
pub(crate) mod lw;
pub(crate) mod provenance;
#[allow(dead_code)]
pub(crate) mod source_scan;
pub(crate) mod state_trace;
pub(crate) mod surface;
#[cfg(feature = "takeover")]
pub(crate) mod ui_surface;
pub(crate) mod unconsumed_messages;

#[cfg(feature = "input-readers")]
pub use bei::{BeiBinding, BeiDeclaration, BeiFinding, BeiRunStat, BeiTapStats};
pub use census::*;
#[cfg(feature = "takeover")]
pub use entities_on_screen::*;
#[cfg(feature = "input-readers")]
pub use lw::{LwDeclaration, LwRunEvidence, LwTapStats, ReconciledLw};
pub use provenance::{ProvenanceGrade, TAP_STAGE_MANAGER_PIPELINE};
pub use state_trace::*;
pub use surface::*;
#[cfg(feature = "takeover")]
pub use ui_surface::*;
