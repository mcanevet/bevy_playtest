//! Report-facing IR shared by the oracles: `BuildProfile` (stamped on
//! every report) and `ViolationMeta` (structured `_meta` evidence next
//! to a violation's verbatim detail, never inside it).

use serde::{Deserialize, Serialize};

/// Build profile a surface was learned under. `cfg`-gated keys
/// (e.g. `#[cfg(debug_assertions)]` debug trackers) make dev-profile
/// surfaces LARGER than release ones — a surface recorded without
/// its profile invites misleading cross-profile comparisons, so
/// `surface.json` carries this alongside the entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildProfile {
    Debug,
    Release,
}

impl BuildProfile {
    /// The profile this library was compiled with — the honest
    /// default a producer stamps when it cannot ask the game
    /// binary. A probe parent runs the GAME's binary, so the D1-c
    /// producer must read the profile from the run, not from this
    /// helper; this is the fallback for in-proces producers and
    /// tests.
    pub fn current() -> Self {
        if cfg!(debug_assertions) {
            BuildProfile::Debug
        } else {
            BuildProfile::Release
        }
    }
}

/// Machine-readable annotation block attached to a violation
/// (serialized as `_meta`), next to the verbatim human `detail`.
/// `PartialEq` only — structured report evidence carries `f32`
/// values, which have no total `Eq`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViolationMeta {
    /// `frozen_world` only: whether the broadened state digest kept
    /// changing through the silent streak (`Some(true)` — the sim was
    /// demonstrably stepping but nothing visual changed; `Some(false)`
    /// — the digest was flat too, corroborating a true freeze;
    /// `None` — no digest was recorded, so stepping is UNKNOWN and
    /// the detail keeps the legacy "soft-lock?" wording).
    #[serde(default)]
    pub stepping: Option<bool>,
    /// Unpromoted-rule posture mark (generic by design — future
    /// §2 postures reuse it): `Some(true)` marks a finding whose
    /// rule carries no fail-power claim on record (see the
    /// proposal §8 acceptance table). Currently no rule sets it
    /// (the unpromoted occupancy rule was retired); the mark is
    /// the honesty device: the finding renders as an ordinary
    /// `violations[]` entry on a status:"Pass" report, and the
    /// juxtaposition plus this flag tells the reader the rule is
    /// warn-only pending promotion evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpromoted_rule: Option<bool>,
}
