//! Resource/world consistency oracle (`resource_world_mismatch`).
//!
//! Observes two reflected, game-only streams after each settled frame:
//! canonical value changes of reflected resources, and per-component-kind
//! entity lifecycle deltas (spawns/despawns via the same game-only
//! component counts the state digest uses). It learns `(resource,
//! component kind)` associations from the run itself: once a resource
//! has changed at least [`MIN_EVENTS`] times and at least 90% of those
//! changes coincided (same frame or ±1 frame, covering Commands-flushed
//! despawns) with a lifecycle event of a component kind, that pair is
//! established. Thereafter either side changing while the other is
//! silent within the ±1 window produces an informational
//! `resource_world_mismatch` finding. With no established pair the oracle
//! stays silent (zero-evidence silence).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::digest::{collect_component_type_counts, collect_resource_value_hashes};

/// Minimum resource-change events before a pair can be established.
pub(crate) const MIN_EVENTS: u64 = 4;
/// Coincidence threshold: at least 9 of 10 resource changes must coincide.
const COINCIDENCE_NUMERATOR: u64 = 9;
const COINCIDENCE_DENOMINATOR: u64 = 10;

#[derive(Default, Clone)]
struct FrameEvents {
    frame: u64,
    resources: BTreeSet<String>,
    components: BTreeMap<String, i64>,
}

#[derive(Default, Clone)]
struct PairStats {
    coincident: u64,
    established: bool,
    established_coincident: u64,
    established_changes: u64,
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
    prev_resources: BTreeMap<String, u64>,
    prev_counts: BTreeMap<String, usize>,
    pending: VecDeque<FrameEvents>,
    resource_changes: BTreeMap<String, u64>,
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
        let cur_resources = collect_resource_value_hashes(world);
        let cur_counts = collect_component_type_counts(world);

        if !self.initialized {
            self.prev_resources = cur_resources;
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

        // Frame gaps should not happen in a contiguous driver loop, but a
        // reused oracle across an episode boundary must not pair stale
        // snapshots with fresh frames: restart the observation baseline.
        if let Some(last) = self.last_frame {
            if frame != last.saturating_add(1) {
                self.prev_resources = cur_resources;
                self.prev_counts = cur_counts;
                self.last_frame = Some(frame);
                self.pending.clear();
                self.pending.push_back(FrameEvents {
                    frame,
                    ..Default::default()
                });
                return Vec::new();
            }
        }

        let mut events = FrameEvents {
            frame,
            ..Default::default()
        };
        let mut resource_keys: BTreeSet<&String> = self.prev_resources.keys().collect();
        resource_keys.extend(cur_resources.keys());
        for path in resource_keys {
            if self.prev_resources.get(path) != cur_resources.get(path) {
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

        self.prev_resources = cur_resources;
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
        // Snapshot the established set before this frame's evidence is
        // folded in: an association must be established BEFORE the
        // non-coincident event it flags ("the next non-coincident event").
        let established_before: BTreeSet<(String, String)> = self
            .pairs
            .iter()
            .filter(|(_, s)| s.established)
            .map(|(k, _)| k.clone())
            .collect();

        // Component lifecycle window: any spawn/despawn in ±1 frame.
        let mut component_window: BTreeSet<&str> = BTreeSet::new();
        for ev in [left, mid, right] {
            component_window.extend(ev.components.keys().map(|s| s.as_str()));
        }
        // Resource change window: any canonical change in ±1 frame.
        let mut resource_window: BTreeSet<&str> = BTreeSet::new();
        for ev in [left, mid, right] {
            resource_window.extend(ev.resources.iter().map(|s| s.as_str()));
        }

        // Learn from resource changes on the mid frame.
        for resource in &mid.resources {
            let changes = self.resource_changes.entry(resource.clone()).or_insert(0);
            *changes += 1;
            let changes = *changes;
            for component in &component_window {
                let entry = self
                    .pairs
                    .entry((resource.clone(), (*component).to_string()))
                    .or_default();
                entry.coincident += 1;
                if !entry.established
                    && changes >= MIN_EVENTS
                    && entry.coincident * COINCIDENCE_DENOMINATOR >= changes * COINCIDENCE_NUMERATOR
                {
                    entry.established = true;
                    entry.established_coincident = entry.coincident;
                    entry.established_changes = changes;
                }
            }
            // Pairs for this resource that did NOT coincide this frame
            // still need an establishment check if they now have enough
            // changes and remain above the threshold (unlikely, but the
            // threshold is a ratio over all changes).
            let keys: Vec<(String, String)> = self
                .pairs
                .keys()
                .filter(|(r, _)| r == resource)
                .cloned()
                .collect();
            for key in keys {
                let entry = self.pairs.get_mut(&key).expect("key collected from pairs");
                if !entry.established
                    && changes >= MIN_EVENTS
                    && entry.coincident * COINCIDENCE_DENOMINATOR >= changes * COINCIDENCE_NUMERATOR
                {
                    entry.established = true;
                    entry.established_coincident = entry.coincident;
                    entry.established_changes = changes;
                }
            }
        }

        // Check both directions for every established pair.
        for (resource, component) in &established_before {
            let stats = match self.pairs.get(&(resource.clone(), component.clone())) {
                Some(s) => s,
                None => continue,
            };
            let changes = self
                .resource_changes
                .get(resource)
                .copied()
                .unwrap_or(stats.coincident);
            let established_changes = stats.established_changes.max(MIN_EVENTS);
            let established_rate = if established_changes > 0 {
                (stats.established_coincident as f64 * 100.0) / established_changes as f64
            } else {
                0.0
            };
            let current_rate = if changes > 0 {
                (stats.coincident as f64 * 100.0) / changes as f64
            } else {
                0.0
            };
            let evidence = format!(
                "learned association: {}/{} resource changes coincident ({established_rate:.0}%) \
                 at establishment (current {}/{}, {current_rate:.0}%; MIN_EVENTS={MIN_EVENTS})",
                stats.established_coincident, established_changes, stats.coincident, changes,
            );

            if mid.resources.contains(resource) && !component_window.contains(component.as_str()) {
                let detail = format!(
                    "resource `{}` ({}) changed at frame {} but component `{}` ({}) \
                     had no spawn/despawn within ±1 frame (component delta 0); {evidence}",
                    short_name(resource),
                    resource,
                    mid.frame,
                    short_name(component),
                    component,
                );
                let target = format!("{resource} <-> {component}");
                out.push(ReportedMismatch {
                    target,
                    detail,
                    frame: mid.frame,
                });
            }

            if let Some(delta) = mid.components.get(component) {
                if !resource_window.contains(resource.as_str()) {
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
                    let target = format!("{resource} <-> {component}");
                    out.push(ReportedMismatch {
                        target,
                        detail,
                        frame: mid.frame,
                    });
                }
            }
        }
    }
}

fn short_name(full_path: &str) -> &str {
    full_path.rsplit("::").next().unwrap_or(full_path)
}
