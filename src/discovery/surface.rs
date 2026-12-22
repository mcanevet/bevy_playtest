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
/// `PartialEq` only — the `pairwise_separation` episode block
/// carries `f32` distances, which have no total `Eq`.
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
    /// `pairwise_separation` only: the episode's evidence — the
    /// distinct violating pairs (first + worst + frame count per
    /// pair, capped, truncation disclosed via `roster_truncated`)
    /// plus how many pairs the frame enumerator sampled vs. saw.
    /// Populated only by episode findings; the detail text names
    /// the worst pair, the roster holds the full story so a
    /// handoff A–B → A–C cannot hide the persistent offender A.
    #[serde(default)]
    pub pairwise_episode: Option<PairwiseEpisodeMeta>,
    /// `tracks` only: the disagreement episode's evidence — the
    /// distinct disagreeing followers (first/worst frames and a
    /// count per entity, capped, truncation disclosed via
    /// `roster_truncated`), the run-wide leader-pool tally, and
    /// both leaf paths + the tolerance echoed. Same doctrine as
    /// the containment block: the detail names the worst
    /// disagreement, the roster holds the full story.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks_episode: Option<TracksEpisodeMeta>,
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

/// The `pairwise_separation` episode evidence block (`_meta`).
/// Roster entries are `(low, high)` entity indices, ordered worst
/// pair first (minimum distance, then earliest frame). `PartialEq`
/// only — the roster carries `f32` distances, which have no total
/// `Eq`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PairwiseEpisodeMeta {
    /// How many DISTINCT violating pairs the episode saw in total —
    /// `roster.len()` plus the pairs the cap dropped. Disclosed so
    /// `_meta` never lies by omission when a crowd exceeds the cap
    /// (`roster_truncated`). (Enumeration itself is uncapped in
    /// this slice: each frame walks all `n·(n−1)/2` candidate pairs
    /// over the selector's `n` checkable entities, O(n²) time; the
    /// author bounds the cost by choosing the selector; a sampling
    /// stride stays TBD by the cost model per the design doc.)
    pub sampled_pairs: u64,
    /// Distinct violating pairs with first/worst/count evidence,
    /// worst-first. Capped at the roster cap; `roster_truncated`
    /// discloses when the episode had more.
    pub roster: Vec<PairwiseRosterEntry>,
    /// True when the episode saw more distinct pairs than the
    /// roster cap admits — disclosed truncation, never silent
    /// subsampling.
    pub roster_truncated: bool,
}

/// One roster entry: the evidence for one distinct violating pair
/// inside an episode. Serialized field names are wire-stable
/// (`first_frame`, `worst_frame`, `worst_distance`,
/// `violating_frames`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairwiseRosterEntry {
    /// The ordered pair: lower entity index first.
    pub low: u32,
    pub high: u32,
    /// First violating frame this pair was seen in the episode.
    pub first_frame: u64,
    /// The minimum distance observed for this pair.
    pub worst_distance: f32,
    /// The frame the worst (minimum) distance was seen at.
    pub worst_frame: u64,
    /// How many frames this pair violated within the episode.
    pub violating_frames: u64,
}

/// The `tracks` episode evidence block (`_meta`), the
/// containment doctrine transposed to differential leaf
/// agreement: the distinct disagreeing FOLLOWERS with
/// first/worst/count evidence (worst-first, capped,
/// truncation disclosed), the run-wide leader-pool tally, and
/// both leaf paths + the tolerance echoed so the evidence is
/// self-describing. `PartialEq` only — the roster carries
/// `f32` disagreements, which have no total `Eq`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TracksEpisodeMeta {
    /// How many DISTINCT disagreeing followers the episode saw
    /// in total — `roster.len()` plus the entities the cap
    /// dropped. Disclosed so `_meta` never lies by omission
    /// when a crowd exceeds the cap (`roster_truncated`).
    pub sampled_entities: u64,
    /// Distinct disagreeing followers with first/worst/count
    /// evidence, worst-first. Capped at the roster cap;
    /// `roster_truncated` discloses when the episode had more.
    pub roster: Vec<TracksRosterEntry>,
    /// True when the episode saw more distinct entities than
    /// the roster cap admits — disclosed truncation, never
    /// silent subsampling.
    pub roster_truncated: bool,
    /// How many DISTINCT leader entities the run observed for
    /// this invariant (the agreement reference's provenance) —
    /// the closest-leader pool. Run-wide, not episode-scoped:
    /// the episode engine keys by follower entity, so the
    /// leader tally accumulates over the whole run.
    pub leaders: u64,
    /// The follower side's leaf, echoed (selector-marker /
    /// `all` + reflect path) so the evidence is
    /// self-describing.
    pub follower_leaf: String,
    /// The leader side's leaf, echoed.
    pub leader_leaf: String,
    /// The declared agreement band, echoed.
    pub tolerance: f32,
}

/// One roster entry: the evidence for one distinct disagreeing
/// follower inside an episode. Serialized field names are
/// wire-stable (the containment roster's, with
/// `worst_disagreement` naming the measured quantity).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TracksRosterEntry {
    /// The disagreeing follower's index.
    pub entity: u32,
    /// First violating frame this follower was seen in the
    /// episode.
    pub first_frame: u64,
    /// The maximum disagreement beyond the band observed for
    /// this follower (farther from the closest leader is
    /// worse).
    pub worst_disagreement: f32,
    /// The frame the worst (maximum) disagreement was seen at.
    pub worst_frame: u64,
    /// How many frames this follower stayed disagreeing within
    /// the episode.
    pub violating_frames: u64,
}
