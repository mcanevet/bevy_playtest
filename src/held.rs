//! Held-invariant evidence: the per-invariant pass-side companion to
//! the violation list (the "passing-invariant trace").
//!
//! A passing run previously carried ZERO per-invariant evidence: a
//! deadline met at frame 299 of 300 was indistinguishable from one met
//! at frame 3, and a comfortable `ge 0` margin showed nowhere. The
//! violation list only speaks when something broke. This module adds
//! the missing half: one compact object per PASSING invariant in a
//! new `held_invariants` report section, default-on, constant-size.
//!
//! ## Why a separate resource
//!
//! The accumulators live in their own `HeldBookkeeping` ECS
//! resource, deliberately SEPARATE from
//! [`crate::invariant_eval::WatchedResources`]/[`crate::invariant_eval::WatchedInvariants`]:
//! the existing watched state encodes verdict logic (deadline firing,
//! budget resets, earliest-held doctrine), while this module owns
//! only additive, per-invariant descriptive statistics. Keeping them
//! in a self-contained resource means the two concerns can later be
//! merged or reconciled without disturbing either's invariants.
//!
//! ## Semantics (chosen and documented)
//!
//! - `frames_matched`: RESOLVED frames — the count of frames on which
//!   the resource resolved and the leaf was read (existence
//!   evidence, exactly the documented meaning). For eventually-mode
//!   checks this counts RESOLUTIONS, not predicate-held frames, so a
//!   late-arriving resource shows `frames_matched < frame_count`
//!   honestly. (Amendment note: the semantics is deliberately
//!   "resolved", never conflated with "held".)
//! - `observed_min`/`observed_max`: extrema of the sampled leaf
//!   across matched frames — the "how close did it get" number for
//!   always-mode predicates. For `component_check` the extrema span
//!   every (frame × entity) sample — the selector population's
//!   numeric arc (min/max across frames AND entities), folded on
//!   every judged frame regardless of hold-state, so a passing
//!   eventually_s run can disclose a pre-crossing dip below the
//!   threshold (the resolved-never-conflated-with-held doctrine).
//! - `worst_frame`: the frame of the extremum CLOSEST TO VIOLATING
//!   (the margin frame). For `lt`/`le` that is the max sample; for
//!   `gt`/`ge` the min sample; earliest frame wins ties. Omitted for
//!   `equals`/`ne`, where "closest to violating" is not totally
//!   ordered (both sides of the threshold violate in different
//!   ways) — the extrema already carry the distance information.
//!   Applies to `resource_check` AND `component_check` (same
//!   direction rule over that tier's cross-entity extrema).
//! - `met_at_frame`/`deadline_frame`: eventually-mode only, mirroring
//!   the audited deadline formula `(eventually_s * tps).ceil()`.
//!
//! Cost: O(1) per invariant per frame (a few map lookups and float
//! compares), constant report size — one object per invariant, ~10
//! fields, no per-frame arrays. 20 invariants ≈ 3 KB (sized by test).

use bevy_ecs::prelude::*;

use crate::enums::{CheckOp, InvariantRule};
use crate::scenario::Invariant;

/// Report object: evidence that one invariant HELD — the pass-side
/// mirror of a violation entry. Serialized additively
/// (`skip_serializing_if = "Vec::is_empty"` on the section): the
/// section stays additive within report schema_version 2 (older v2
/// readers deserialize it as default/empty; older writers omit it).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeldInvariant {
    /// Author's invariant name (same key violations use as target).
    pub name: String,
    /// Rule kind (`resource_check`, `component_check`, ...) — the
    /// same identifier a violation entry's `rule` field uses.
    pub rule: String,
    /// What was judged, human-readable: the reflect target path
    /// (`Resource.leaf`).
    pub target: String,
    /// Predicate in author syntax, e.g. `ge 0` (operator + threshold).
    /// Absent for rule kinds without a numeric predicate.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub predicate: Option<String>,
    /// Frames on which the resource resolved and the leaf was read
    /// (existence evidence; see module docs for the semantics).
    pub frames_matched: u64,
    /// Extrema of the sampled leaf across matched frames. For
    /// `resource_check`: the single leaf per frame. For
    /// `component_check`: min/max across every (frame × entity)
    /// sample — the selector population's numeric arc. Absent for
    /// rule kinds without a numeric observable leaf.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub observed_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub observed_max: Option<f64>,
    /// Frame of the extremum closest to violating (earliest wins).
    /// `resource_check` and `component_check`, ordered predicates
    /// only. Omitted for `equals`/`ne` predicates (see module
    /// docs).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub worst_frame: Option<u64>,
    /// Eventually-mode only: first frame the predicate held
    /// (earliest-holding doctrine, from `first_held_frame`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub met_at_frame: Option<u64>,
    /// Eventually-mode only: `eventually_s × tps`, ceil'ed — the
    /// same formula the post-run deadline audit uses.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub deadline_frame: Option<u64>,
    /// Eventually-mode parameter, when authored.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub eventually_s: Option<f32>,
    /// Component tier (component_check / nodes_in_bounds):
    /// total entity-judgments — the
    /// sum of per-frame matched-entity counts over observed frames.
    /// A workload figure ("N entity-judgments were made"), not a
    /// census: entities surviving many frames are counted once per
    /// observed frame.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entity_judgments: Option<u64>,
    /// Component tier only: peak per-frame entity count the judge
    /// worked over — the largest scope any single frame presented.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub peak_entities: Option<u64>,
    /// Component-tier only: frame of that peak scope, earliest
    /// frame winning ties.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub peak_entities_frame: Option<u64>,
    /// component_check only: the smallest margin by which any judged
    /// entity's value cleared the threshold on a frame where EVERY
    /// judged entity held — the run's "how close did it get" story.
    /// Absent on runs that never had an all-held frame (those carry
    /// a violation entry, not a held record).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nearest_margin: Option<f64>,
    /// component_check only: frame of that nearest-margin sample,
    /// earliest frame winning ties. Absent with its margin.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nearest_margin_frame: Option<u64>,
}

/// An observed leaf extremum: the value and the FIRST frame it was
/// seen at.
type Extremum = (f64, u64);

/// Per-invariant accumulators feeding the `held_invariants` report
/// section. One entry per invariant NAME (scenario validation
/// guarantees uniqueness).
///
/// Kept deliberately flat — this resource owns only descriptive
/// statistics, no verdict logic (that stays in the watched state).
///
/// The component-tier maps hold the "naming what was judged"
/// evidence for `component_check` / `nodes_in_bounds`: entity and
/// frame counts plus a nearest-margin witness, mirroring the
/// resource tier's extrema doctrine (a passing run's "how close did
/// it get" story). Values fold in only for FULLY observed frames —
/// frames where the selector resolved and matched at least one
/// entity — matching the `frames_matched` semantics of the
/// resource tier (existence evidence).
#[derive(Resource, Default)]
pub(crate) struct HeldBookkeeping {
    /// Invariant name → count of frames the resource resolved and
    /// the leaf was read.
    pub frames_matched: std::collections::HashMap<String, u64>,
    /// Invariant name → leaf extrema with the frame each extremum
    /// was FIRST seen at: ((min, min_frame), (max, max_frame)).
    pub extrema: std::collections::HashMap<String, (Extremum, Extremum)>,
    /// component_check/nodes_in_bounds: invariant name → total
    /// entity-matches summed over observed frames. A per-frame
    /// entity count double-counts spawned/despawned entities across
    /// frames; the run-total is the judge's workload figure ("N
    /// entity-judgments were made").
    pub entity_judgments: std::collections::HashMap<String, u64>,
    /// component_check/nodes_in_bounds: invariant name → peak
    /// per-frame entity count and the frame it was FIRST seen at:
    /// (count, frame).
    pub peak_entities: std::collections::HashMap<String, (u64, u64)>,
    /// component_check/nodes_in_bounds: invariant name → total
    /// frames with ≥1 entity matched (selector resolved AND judged
    /// something).
    pub frames_judged: std::collections::HashMap<String, u64>,
    /// component_check only: invariant name → nearest-margin sample
    /// so far and the frame FIRST seen at: (margin, frame). Lower
    /// margin = closer to violating; strictly better samples
    /// replace, ties keep the earliest frame (the resource tier's
    /// extrema doctrine).
    pub nearest_margin: std::collections::HashMap<String, (f64, u64)>,
}

/// The rule families' bookkeeping, taken out of the world once the
/// run-end audits are done; [`HeldBooks::sources`] lends it to
/// [`HeldBookkeeping::collect`].
#[derive(Default)]
pub(crate) struct HeldBooks {
    pub watched: crate::invariant_eval::WatchedResources,
    pub watched_inv: crate::invariant_eval::WatchedInvariants,
}

impl HeldBooks {
    /// Remove every family's bookkeeping from `world` (a missing one
    /// is empty).
    pub(crate) fn take(world: &mut bevy_ecs::world::World) -> Self {
        fn take<B: bevy_ecs::resource::Resource + Default>(
            world: &mut bevy_ecs::world::World,
        ) -> B {
            world.remove_resource::<B>().unwrap_or_default()
        }
        Self {
            watched_inv: take(world),
            watched: take(world),
        }
    }

    /// Lend the bookkeeping to the collector.
    pub(crate) fn sources(&self) -> HeldSources<'_> {
        HeldSources {
            watched: &self.watched,
            watched_inv: &self.watched_inv,
        }
    }
}

/// The tier bookkeepings `collect` cross-references, bundled so the
/// collector's signature stays inside clippy's argument budget.
pub(crate) struct HeldSources<'a> {
    /// Resource-tier bookkeeping (`WatchedResources`).
    pub watched: &'a crate::invariant_eval::WatchedResources,
    /// Component-tier bookkeeping (`WatchedInvariants`).
    pub watched_inv: &'a crate::invariant_eval::WatchedInvariants,
}

impl HeldBookkeeping {
    /// Fold one resolved frame (resource + leaf read) of a
    /// `resource_check` invariant: bump the resolution count and
    /// track leaf extrema with first-seen frames. O(1) per fold.
    pub fn observe_resource_leaf(&mut self, name: &str, value: f64, frame: u64) {
        *self.frames_matched.entry(name.to_string()).or_insert(0) += 1;
        match self.extrema.entry(name.to_string()) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let ((lo, lo_f), (hi, hi_f)) = e.get_mut();
                if value < *lo {
                    *lo = value;
                    *lo_f = frame;
                }
                if value > *hi {
                    *hi = value;
                    *hi_f = frame;
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(((value, frame), (value, frame)));
            }
        }
    }

    /// Fold one observed frame of a `component_check` /
    /// `nodes_in_bounds` invariant: the selector resolved and matched
    /// `matched_entities` entities this frame. Counts the judge's
    /// workload (run-total entity-judgments, peak per-frame scope
    /// with the frame it was FIRST seen at) and bumps the
    /// frames-judged tally. Called only for frames where
    /// `matched_entities > 0` — a zero-match frame is
    /// existence-absence, not a judged frame.
    ///
    /// `margin` (component_check only): this frame's nearest-margin
    /// sample — the smallest |value − threshold| among matched
    /// entities that HELD, i.e. the closest any judged entity came
    /// to violating. Strictly smaller samples replace, earliest
    /// frame wins ties (the extrema doctrine). `None` on frames
    /// where some entity violated (the held record only exists for
    /// passing runs, so a violating frame contributes no
    /// nearest-margin evidence) or where no per-entity numeric
    /// margin is computable.
    pub fn observe_component_frame(
        &mut self,
        name: &str,
        matched_entities: usize,
        frame: u64,
        margin: Option<f64>,
    ) {
        let tallied = matched_entities as u64;
        *self.frames_judged.entry(name.to_string()).or_insert(0) += 1;
        *self.entity_judgments.entry(name.to_string()).or_insert(0) += tallied;
        match self.peak_entities.entry(name.to_string()) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let peak = e.get_mut();
                if tallied > peak.0 {
                    *peak = (tallied, frame);
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert((tallied, frame));
            }
        }
        if let Some(margin) = margin {
            match self.nearest_margin.entry(name.to_string()) {
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    let best = e.get_mut();
                    if margin < best.0 {
                        *best = (margin, frame);
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert((margin, frame));
                }
            }
        }
    }

    /// Fold one judged frame's cross-entity leaf extrema of a
    /// `component_check` invariant into the SHARED extrema map
    /// (the same map `observe_resource_leaf` folds into — safe
    /// because an invariant is exactly one rule, so the tiers'
    /// keys never collide). The pair becomes the held record's
    /// `observed_min`/`observed_max`, stamped with the frame each
    /// extremum was FIRST seen at; strictly smaller/larger samples
    /// replace, ties keep the earliest frame (the extrema
    /// doctrine). Folds EVERY judged frame, hold-state irrelevant:
    /// the extrema describe the OBSERVED series (the module's
    /// resolved-never-conflated-with-held doctrine), so a passing
    /// eventually_s run can disclose a pre-crossing dip below the
    /// threshold. Called only when
    /// `sample_min`/`sample_max` are `Some` (the judge resolved
    /// ≥1 entity's numeric leaf this frame).
    ///
    /// Finite samples only: a non-finite
    /// leaf is the `finite_transforms` oracle's finding (or a
    /// game-side data defect the violation channel discloses via
    /// the ordered predicates), never held-side evidence — and a
    /// NaN sample must not poison the arc, because NaN comparisons
    /// are false so a poisoned entry can never be replaced again.
    /// On a frame whose cross-entity pair mixes finite and
    /// non-finite samples, only the finite half rides (a `ne`
    /// predicate can hold a NaN value, so a passing run CAN see
    /// this shape — the fold discards the NaN, keeping the finite
    /// population's arc).
    pub fn observe_cc_extrema(&mut self, name: &str, sample_min: f64, sample_max: f64, frame: u64) {
        // Filter each half independently: min/max are folded as
        // separate comparisons, so a NaN at one end must not block
        // the other. On a frame whose extrema are both non-finite
        // nothing folds (the entry stays absent or unchanged).
        let (sample_min, sample_max) = (
            sample_min.is_finite().then_some(sample_min),
            sample_max.is_finite().then_some(sample_max),
        );
        match self.extrema.entry(name.to_string()) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let ((lo, lo_f), (hi, hi_f)) = e.get_mut();
                if let Some(sample_min) = sample_min {
                    if sample_min < *lo {
                        *lo = sample_min;
                        *lo_f = frame;
                    }
                }
                if let Some(sample_max) = sample_max {
                    if sample_max > *hi {
                        *hi = sample_max;
                        *hi_f = frame;
                    }
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                if let Some(sample_min) = sample_min {
                    if let Some(sample_max) = sample_max {
                        e.insert(((sample_min, frame), (sample_max, frame)));
                    }
                }
            }
        }
    }

    /// The frame of the extremum closest to violating, for predicates
    /// where that extremum is well-defined (`lt`/`le` → the max
    /// sample, `gt`/`ge` → the min sample; earliest frame wins ties).
    /// `None` for `equals`/`ne` — "closest to violating" is not
    /// totally ordered there (both sides of the threshold violate in
    /// different ways), and the extrema already carry the distance.
    /// Shared by `resource_check` (single leaf per frame) and
    /// `component_check` (min/max across frames × entities): both
    /// tiers fold into the same extrema map, so one formula serves
    /// both directions.
    pub fn worst_frame_for(&self, name: &str, op: CheckOp) -> Option<u64> {
        let ((_lo, lo_f), (_hi, hi_f)) = self.extrema.get(name)?;
        match op {
            CheckOp::Lt | CheckOp::Le => Some(*hi_f),
            CheckOp::Gt | CheckOp::Ge => Some(*lo_f),
            CheckOp::Equals | CheckOp::Ne => None,
        }
    }

    /// Build the `held_invariants` section: one entry per PASSING
    /// invariant, in scenario order. `failed` is the caller's test
    /// for "this invariant produced a violation entry" (checked
    /// against the post-audit violation snapshot; entry rule varies
    /// — resource_check, component_check, vacuous_invariant, ... —
    /// so the caller judges by TARGET name, the invariant's unique
    /// key).
    ///
    /// `sources` bundles the tiers' bookkeeping
    /// (`WatchedResources`, `WatchedInvariants`); each tier's exclusion
    /// evidence lives in its respective bookkeeping.
    ///
    /// Entries are built from the SCENARIO invariants (authoritative
    /// names, rule, authored fields) cross-referenced with the
    /// accumulated statistics and the watched verdict bookkeeping.
    pub fn collect(
        &self,
        invariants: &[Invariant],
        sources: &HeldSources<'_>,
        tps: u64,
        failed: &dyn Fn(&str) -> bool,
    ) -> Vec<HeldInvariant> {
        let HeldSources {
            watched,
            watched_inv,
        } = sources;
        let mut out = Vec::new();
        for inv in invariants.iter().filter(|i| {
            matches!(
                i.rule,
                InvariantRule::ResourceCheck
                    | InvariantRule::ComponentCheck
                    | InvariantRule::NodesInBounds
            )
        }) {
            if failed(&inv.name) {
                continue;
            }
            let is_component_tier = matches!(
                inv.rule,
                InvariantRule::ComponentCheck | InvariantRule::NodesInBounds
            );
            // The all-selector `nodes_in_bounds` path never touches
            // `WatchedInvariants`, so for that shape `frames_judged > 0`
            // is the sole vacuity test.
            let all_selector_bounds = inv.rule == InvariantRule::NodesInBounds
                && !inv
                    .target_selector
                    .as_ref()
                    .is_some_and(|sel| sel.component_names().is_some());
            if is_component_tier {
                if watched_inv.config_errored.contains(&inv.name) {
                    continue;
                }
                if all_selector_bounds {
                    if self.frames_judged.get(&inv.name).is_none_or(|f| *f == 0) {
                        continue;
                    }
                } else if !watched_inv.matched.contains(&inv.name)
                    || self.frames_judged.get(&inv.name).is_none_or(|f| *f == 0)
                {
                    continue;
                }
            } else if watched.config_errored.contains(&inv.name)
                || !watched.matched.contains(&inv.name)
            {
                continue;
            }
            let frames_matched = if is_component_tier {
                self.frames_judged.get(&inv.name).copied().unwrap_or(0)
            } else {
                self.frames_matched.get(&inv.name).copied().unwrap_or(0)
            };
            let (observed_min, observed_max, worst_frame) = if inv.rule
                == InvariantRule::ResourceCheck
                || inv.rule == InvariantRule::ComponentCheck
            {
                let extrema = self.extrema.get(&inv.name);
                let worst = inv.check.and_then(|op| self.worst_frame_for(&inv.name, op));
                (extrema.map(|e| (e.0).0), extrema.map(|e| (e.1).0), worst)
            } else {
                (None, None, None)
            };
            let predicate = inv.check.map(|op| {
                let wire = match op {
                    CheckOp::Lt => "lt",
                    CheckOp::Le => "le",
                    CheckOp::Gt => "gt",
                    CheckOp::Ge => "ge",
                    CheckOp::Equals => "equals",
                    CheckOp::Ne => "ne",
                };
                let threshold = crate::invariant_eval::cc_threshold(inv)
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| "?".to_string());
                format!("{wire} {threshold}")
            });
            let first_held = if is_component_tier {
                watched_inv.first_held_frame.get(&inv.name).copied()
            } else {
                watched.first_held_frame.get(&inv.name).copied()
            };
            let (met_at_frame, deadline_frame) = match inv.eventually_s {
                Some(secs) => {
                    let deadline = (secs * tps as f32).ceil() as u64;
                    (first_held, Some(deadline))
                }
                None => (None, None),
            };
            let (entity_judgments, peak_entities, peak_entities_frame, nearest, nearest_frame) =
                if is_component_tier {
                    let judgments = self.entity_judgments.get(&inv.name).copied().unwrap_or(0);
                    let (peak, peak_frame) = self
                        .peak_entities
                        .get(&inv.name)
                        .map(|(p, f)| (*p, *f))
                        .unwrap_or((0, 0));
                    let (nearest, nearest_frame) = if inv.rule == InvariantRule::ComponentCheck {
                        self.nearest_margin
                            .get(&inv.name)
                            .map(|(m, f)| (*m, *f))
                            .unzip()
                    } else {
                        (None, None)
                    };
                    (
                        Some(judgments),
                        Some(peak),
                        (peak > 0).then_some(peak_frame),
                        nearest,
                        nearest_frame,
                    )
                } else {
                    (None, None, None, None, None)
                };
            out.push(HeldInvariant {
                name: inv.name.clone(),
                rule: inv.rule.to_string(),
                target: leaf_target(inv),
                predicate,
                frames_matched,
                observed_min,
                observed_max,
                worst_frame,
                met_at_frame,
                deadline_frame,
                eventually_s: inv.eventually_s,
                entity_judgments,
                peak_entities,
                peak_entities_frame,
                nearest_margin: nearest,
                nearest_margin_frame: nearest_frame,
            });
        }
        out
    }
}

/// Human-readable "what was judged" for the entry. Resource tier:
/// `Resource.path`. Component tier: `Component.path` for
/// `component_check` (the selector names the entity, the path the
/// judged leaf); for `nodes_in_bounds` the selector component or
/// `all` (containment in the authored box, no leaf).
fn leaf_target(inv: &Invariant) -> String {
    if inv.rule == InvariantRule::NodesInBounds {
        return inv
            .target_selector
            .as_ref()
            .map(|sel| sel.render())
            .unwrap_or_else(|| "all".to_string());
    }
    if inv.rule == InvariantRule::ComponentCheck {
        let name = inv
            .target_selector
            .as_ref()
            .map(|sel| sel.render())
            .unwrap_or_else(|| "?".to_string());
        return match &inv.path {
            Some(path) => format!("{name}.{path}"),
            None => name,
        };
    }
    match (&inv.resource, &inv.path) {
        (Some(res), Some(path)) => format!("{res}.{path}"),
        (Some(res), None) => res.clone(),
        (None, Some(path)) => path.clone(),
        (None, None) => "?".to_string(),
    }
}
