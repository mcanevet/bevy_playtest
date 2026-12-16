//! Resource/world consistency oracle (`resource_world_mismatch`).
//!
//! Observes two generic, game-only streams after each settled frame:
//! resource changes (canonical value hashes for reflected resources,
//! ECS change ticks for plain/unreflected resources) and per-component-
//! kind entity lifecycle deltas (generic ECS archetype counts, so plain
//! components work without `Reflect`). Engine and harness types
//! (`bevy_*`, `bevy::*`, `bevy_playtest::`) are excluded consistently.
//!
//! Associations are learned independently in each direction:
//! - resource -> component kind: denominator is resource-change events;
//! - component kind -> resource: denominator is component lifecycle
//!   events (frames with a nonzero spawn/despawn delta).
//!
//! Each direction is established once its own denominator has at least
//! [`MIN_EVENTS`] events and at least 90% of those events coincide with
//! the other stream in the same or ±1 frame (covering Commands-flushed
//! despawns). Only established directions are checked; a pair can have
//! one direction established and the other not. With no established
//! direction the oracle stays silent (zero-evidence silence).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::digest::{
    collect_game_component_type_counts, collect_game_resource_change_ticks,
    collect_resource_value_hashes,
};

/// Minimum events before a direction can be established.
pub(crate) const MIN_EVENTS: u64 = 4;
/// Coincidence threshold: at least 9 of 10 events must coincide.
const COINCIDENCE_NUMERATOR: u64 = 9;
const COINCIDENCE_DENOMINATOR: u64 = 10;

#[derive(Default, Clone)]
struct FrameEvents {
    frame: u64,
    resources: BTreeSet<String>,
    components: BTreeMap<String, i64>,
}

#[derive(Default, Clone)]
struct DirectionStats {
    coincident: u64,
    established: bool,
    established_coincident: u64,
    established_events: u64,
}

#[derive(Default, Clone)]
struct PairStats {
    res_to_comp: DirectionStats,
    comp_to_res: DirectionStats,
}

#[derive(Default)]
pub(crate) struct ReportedMismatch {
    pub target: String,
    pub detail: String,
    pub frame: u64,
}

#[derive(Default)]
pub(crate) struct ResourceWorldOracle {
    initialized: bool,
    last_frame: Option<u64>,
    prev_reflected_hashes: BTreeMap<String, u64>,
    prev_resource_ticks: BTreeMap<String, u32>,
    prev_counts: BTreeMap<String, usize>,
    pending: VecDeque<FrameEvents>,
    resource_changes: BTreeMap<String, u64>,
    component_changes: BTreeMap<String, u64>,
    pairs: BTreeMap<(String, String), PairStats>,
}

impl ResourceWorldOracle {
    /// Observe the settled world at `frame` and report any mismatch whose
    /// ±1-frame window is complete.
    pub(crate) fn observe(
        &mut self,
        world: &bevy_ecs::world::World,
        frame: u64,
    ) -> Vec<ReportedMismatch> {
        let cur_reflected = collect_resource_value_hashes(world);
        let cur_ticks = collect_game_resource_change_ticks(world);
        let cur_counts = collect_game_component_type_counts(world);

        if !self.initialized
            || self
                .last_frame
                .is_some_and(|last| frame != last.saturating_add(1))
        {
            // First frame, or an episode-boundary frame gap: establish a
            // fresh baseline without manufacturing events.
            self.prev_reflected_hashes = cur_reflected;
            self.prev_resource_ticks = cur_ticks;
            self.prev_counts = cur_counts;
            self.initialized = true;
            self.last_frame = Some(frame);
            self.pending.clear();
            self.pending.push_back(FrameEvents {
                frame,
                ..Default::default()
            });
            return Vec::new();
        }

        let mut events = FrameEvents {
            frame,
            ..Default::default()
        };
        let mut resource_keys: BTreeSet<&String> = self.prev_reflected_hashes.keys().collect();
        resource_keys.extend(cur_reflected.keys());
        resource_keys.extend(self.prev_resource_ticks.keys());
        resource_keys.extend(cur_ticks.keys());
        for path in resource_keys {
            let reflected =
                self.prev_reflected_hashes.contains_key(path) || cur_reflected.contains_key(path);
            let changed = if reflected {
                self.prev_reflected_hashes.get(path) != cur_reflected.get(path)
            } else {
                self.prev_resource_ticks.get(path) != cur_ticks.get(path)
            };
            if changed {
                events.resources.insert(path.clone());
            }
        }
        let mut component_keys: BTreeSet<&String> = self.prev_counts.keys().collect();
        component_keys.extend(cur_counts.keys());
        for path in component_keys {
            let before = self.prev_counts.get(path).copied().unwrap_or(0) as i64;
            let after = cur_counts.get(path).copied().unwrap_or(0) as i64;
            let delta = after - before;
            if delta != 0 {
                events.components.insert(path.clone(), delta);
            }
        }

        self.prev_reflected_hashes = cur_reflected;
        self.prev_resource_ticks = cur_ticks;
        self.prev_counts = cur_counts;
        self.last_frame = Some(frame);
        self.pending.push_back(events);

        let mut out = Vec::new();
        // With [t-2, t-1, t] present, frame t-1 has both neighbors known.
        while self.pending.len() >= 3 {
            let left = self.pending[0].clone();
            let mid = self.pending[1].clone();
            let right = self.pending[2].clone();
            self.pending.pop_front();
            self.evaluate_window(&left, &mid, &right, &mut out);
        }
        out
    }

    /// Flush the final frame at run end (no right neighbor exists yet).
    pub(crate) fn close(&mut self) -> Vec<ReportedMismatch> {
        let mut out = Vec::new();
        if let Some(last) = self.pending.back().cloned() {
            let empty = FrameEvents {
                frame: last.frame.saturating_add(1),
                ..Default::default()
            };
            let left = if self.pending.len() >= 2 {
                self.pending[self.pending.len() - 2].clone()
            } else {
                empty.clone()
            };
            // `pending` is [t-1, t] after t was observed; t-1 was
            // processed at observation of t, so only t is pending.
            self.pending.clear();
            self.evaluate_window(&left, &last, &empty, &mut out);
        }
        self.pending.clear();
        out
    }

    fn evaluate_window(
        &mut self,
        left: &FrameEvents,
        mid: &FrameEvents,
        right: &FrameEvents,
        out: &mut Vec<ReportedMismatch>,
    ) {
        // Snapshot the established sets before this frame's evidence is
        // folded in: an association must be established BEFORE the
        // non-coincident event it flags ("the next non-coincident event").
        let established_res: BTreeSet<(String, String)> = self
            .pairs
            .iter()
            .filter(|(_, s)| s.res_to_comp.established)
            .map(|(k, _)| k.clone())
            .collect();
        let established_comp: BTreeSet<(String, String)> = self
            .pairs
            .iter()
            .filter(|(_, s)| s.comp_to_res.established)
            .map(|(k, _)| k.clone())
            .collect();

        let mut component_window: BTreeSet<&str> = BTreeSet::new();
        for ev in [left, mid, right] {
            component_window.extend(ev.components.keys().map(|s| s.as_str()));
        }
        let mut resource_window: BTreeSet<&str> = BTreeSet::new();
        for ev in [left, mid, right] {
            resource_window.extend(ev.resources.iter().map(|s| s.as_str()));
        }

        // Learn resource -> component from resource-change events.
        for resource in &mid.resources {
            let events = {
                let entry = self.resource_changes.entry(resource.clone()).or_insert(0);
                *entry += 1;
                *entry
            };
            for component in &component_window {
                self.pairs
                    .entry((resource.clone(), (*component).to_string()))
                    .or_default()
                    .res_to_comp
                    .coincident += 1;
            }
            let keys: Vec<(String, String)> = self
                .pairs
                .keys()
                .filter(|(r, _)| r == resource)
                .cloned()
                .collect();
            for key in keys {
                let entry = self.pairs.get_mut(&key).expect("key collected from pairs");
                let dir = &mut entry.res_to_comp;
                if !dir.established
                    && events >= MIN_EVENTS
                    && dir.coincident * COINCIDENCE_DENOMINATOR >= events * COINCIDENCE_NUMERATOR
                {
                    dir.established = true;
                    dir.established_coincident = dir.coincident;
                    dir.established_events = events;
                }
            }
        }

        // Learn component -> resource independently from component
        // lifecycle events (each frame with a spawn/despawn delta counts
        // once for that component kind).
        for component in mid.components.keys() {
            let events = {
                let entry = self.component_changes.entry(component.clone()).or_insert(0);
                *entry += 1;
                *entry
            };
            for resource in &resource_window {
                self.pairs
                    .entry(((*resource).to_string(), component.clone()))
                    .or_default()
                    .comp_to_res
                    .coincident += 1;
            }
            let keys: Vec<(String, String)> = self
                .pairs
                .keys()
                .filter(|(_, c)| c == component)
                .cloned()
                .collect();
            for key in keys {
                let entry = self.pairs.get_mut(&key).expect("key collected from pairs");
                let dir = &mut entry.comp_to_res;
                if !dir.established
                    && events >= MIN_EVENTS
                    && dir.coincident * COINCIDENCE_DENOMINATOR >= events * COINCIDENCE_NUMERATOR
                {
                    dir.established = true;
                    dir.established_coincident = dir.coincident;
                    dir.established_events = events;
                }
            }
        }

        // Check each established direction independently.
        for (resource, component) in &established_res {
            let Some(stats) = self.pairs.get(&(resource.clone(), component.clone())) else {
                continue;
            };
            if !(mid.resources.contains(resource) && !component_window.contains(component.as_str()))
            {
                continue;
            }
            let dir = &stats.res_to_comp;
            let current_events = self.resource_changes.get(resource).copied().unwrap_or(0);
            let evidence = evidence("resource->lifecycle", dir, current_events);
            let detail = format!(
                "resource `{}` ({}) changed at frame {} but component `{}` ({}) \
                 had no spawn/despawn within ±1 frame (component delta 0); {evidence}",
                short_name(resource),
                resource,
                mid.frame,
                short_name(component),
                component,
            );
            out.push(ReportedMismatch {
                target: format!("{resource} <-> {component}"),
                detail,
                frame: mid.frame,
            });
        }

        for (resource, component) in &established_comp {
            let Some(stats) = self.pairs.get(&(resource.clone(), component.clone())) else {
                continue;
            };
            let Some(delta) = mid.components.get(component) else {
                continue;
            };
            if resource_window.contains(resource.as_str()) {
                continue;
            }
            let dir = &stats.comp_to_res;
            let current_events = self.component_changes.get(component).copied().unwrap_or(0);
            let evidence = evidence("lifecycle->resource", dir, current_events);
            let detail = format!(
                "component `{}` ({}) had lifecycle delta {:+} (spawn/despawn) at \
                 frame {} but resource `{}` ({}) did not change within ±1 frame \
                 (resource delta 0); {evidence}",
                short_name(component),
                component,
                delta,
                mid.frame,
                short_name(resource),
                resource,
            );
            out.push(ReportedMismatch {
                target: format!("{resource} <-> {component}"),
                detail,
                frame: mid.frame,
            });
        }
    }
}

fn evidence(direction: &str, dir: &DirectionStats, current_events: u64) -> String {
    let established_events = dir.established_events.max(MIN_EVENTS);
    let established_rate = if established_events > 0 {
        (dir.established_coincident as f64 * 100.0) / established_events as f64
    } else {
        0.0
    };
    let current_rate = if current_events > 0 {
        (dir.coincident as f64 * 100.0) / current_events as f64
    } else {
        0.0
    };
    format!(
        "learned {direction} association: {}/{} events coincident ({established_rate:.0}%) \
         at establishment (current {}/{}, {current_rate:.0}%; MIN_EVENTS={MIN_EVENTS})",
        dir.established_coincident, established_events, dir.coincident, current_events,
    )
}

fn short_name(full_path: &str) -> &str {
    full_path.rsplit("::").next().unwrap_or(full_path)
}
