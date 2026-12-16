//! State trace: what the game DID during a run, observed generically.
//!
//! Two signals, both available for unmodified games (no `Reflect`, no
//! state registration, no hooks):
//!
//! - **State schedules that ran.** Every `OnEnter(..)` / `OnExit(..)` /
//!   `OnTransition { .. }` schedule the game registered gets a tiny
//!   recorder system. When bevy_state runs the schedule, the recorder
//!   logs its label (its `Debug` form, e.g. `OnEnter(Settings)`). The
//!   labels that exist but never ran are reported too: those are the
//!   states the run never entered (only states with at least one
//!   enter/exit system have a schedule — the rest are invisible here).
//! - **Game resources that changed.** After every frame, each resource
//!   whose type path is not an engine (`bevy*`) path is checked against
//!   its change ticks. Change ticks need no reflection, so this works
//!   for plain `#[derive(Resource)]` types; it says WHEN a resource was
//!   written, never its value. A resource written every frame (timers,
//!   per-frame scratch) is visible as such via `frames_changed`.
//!
//! The recorder systems hold no world state (they push into an
//! `Arc<Mutex<..>>` the driver drains between frames), so they add no
//! entities, resources or components: the digest and census see
//! nothing new.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bevy_app::App;
use bevy_ecs::change_detection::Tick;
use bevy_ecs::schedule::Schedules;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// One state schedule run, stamped with the driver frame it ran in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRun {
    pub frame: u64,
    /// The schedule label's `Debug` form, e.g. `OnEnter(Settings)`.
    pub label: String,
}

/// Change history of one game resource (startup frame excluded).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceChange {
    /// Full type path, e.g. `fixture_game_menu::DisplayQuality`.
    pub name: String,
    pub first_frame: u64,
    pub last_frame: u64,
    /// Frames (after frame 0) in which the resource was written.
    pub frames_changed: u64,
    /// The first [`MAX_CHANGE_FRAMES`] frames in which it was written.
    #[serde(default)]
    pub change_frames: Vec<u64>,
}

/// How many individual change frames are kept per resource.
pub const MAX_CHANGE_FRAMES: usize = 64;

/// The run's state trace, attached to the report as `state_trace`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateTrace {
    /// Every state schedule run, in order.
    pub schedules_run: Vec<ScheduleRun>,
    /// State schedules the game registered that never ran, sorted.
    pub schedules_never_run: Vec<String>,
    /// Game resources written after the startup frame, sorted by name.
    pub resource_changes: Vec<ResourceChange>,
    /// Honest caveats (masked names, schedules absent, ...).
    pub notes: Vec<String>,
    /// Reflected state-variant coverage (present only when at least one
    /// reflected `State<S>` resource was discoverable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_coverage: Option<crate::state::StateCoverage>,
}

/// One reflected `State<S>` resource tracker.
struct ReflectedState {
    state_type: String,
    declared_variants: Vec<String>,
    entered: std::collections::BTreeSet<String>,
    type_id: std::any::TypeId,
    reflect_component: bevy_ecs::reflect::ReflectComponent,
}

/// Is this schedule label a bevy_state transition schedule?
fn is_state_schedule(label: &str) -> bool {
    label.starts_with("OnEnter(")
        || label.starts_with("OnExit(")
        || label.starts_with("OnTransition")
}

/// Is this resource type path engine-owned (excluded from the trace)?
fn is_engine_path(name: &str) -> bool {
    name.starts_with("bevy") || name.starts_with("core::") || name.starts_with("alloc::")
}

/// Records a [`StateTrace`] from the driver loop.
pub struct StateTraceRecorder {
    pending: Arc<Mutex<Vec<String>>>,
    labels: Vec<String>,
    runs: Vec<ScheduleRun>,
    resources: BTreeMap<String, ResourceChange>,
    last_tick: Tick,
    names_masked: bool,
    /// Last frame each non-engine resource changed (by id, so masked
    /// names still count).
    last_change: BTreeMap<bevy_ecs::component::ComponentId, u64>,
    /// Whether a state schedule ran during the last recorded frame.
    ran_this_frame: bool,
    /// Game resources changed during the last recorded frame, each with
    /// the frame it had changed before (None: first change).
    changed_this_frame: Vec<Option<u64>>,
    /// Reflected state enums discovered at install time.
    reflected_states: Vec<ReflectedState>,
    /// Honest caveats about reflected state coverage.
    state_coverage_notes: Vec<String>,
    /// Variants sampled at state-transition time by a schedule-local
    /// sampler (outside the world, so digests stay untouched).
    transition_sink: Arc<Mutex<Vec<(String, String)>>>,
}

impl StateTraceRecorder {
    /// Install recorder systems into every state schedule of `app`.
    /// Must be called after the game built its app and before the
    /// first `update()`, so the initial `OnEnter` is captured.
    pub fn install(app: &mut App) -> Self {
        let pending: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut labels = Vec::new();
        if let Some(mut schedules) = app.world_mut().get_resource_mut::<Schedules>() {
            for (label, schedule) in schedules.iter_mut() {
                let label = format!("{label:?}");
                if !is_state_schedule(&label) {
                    continue;
                }
                let sink = Arc::clone(&pending);
                let own = label.clone();
                schedule.add_systems(move || {
                    sink.lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .push(own.clone());
                });
                labels.push(label);
            }
        }
        labels.sort();
        labels.dedup();
        let (reflected_states, state_coverage_notes) = discover_reflected_states(app.world());
        let transition_sink: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        install_state_transition_sampler(app, &reflected_states, Arc::clone(&transition_sink));
        let last_tick = app.world().read_change_tick();
        let mut recorder = Self {
            pending,
            labels,
            runs: Vec::new(),
            resources: BTreeMap::new(),
            last_tick,
            names_masked: false,
            last_change: BTreeMap::new(),
            ran_this_frame: false,
            changed_this_frame: Vec::new(),
            reflected_states,
            state_coverage_notes,
            transition_sink,
        };
        // Capture the initial/startup state before the first update.
        recorder.record_reflected_states(app.world());
        recorder
    }

    /// Sample every reflected `State<S>` resource's current variant.
    fn record_reflected_states(&mut self, world: &World) {
        if self.reflected_states.is_empty() {
            return;
        }
        let sampled = std::mem::take(
            &mut *self
                .transition_sink
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        for (state_type, variant) in sampled {
            if let Some(state) = self
                .reflected_states
                .iter_mut()
                .find(|s| s.state_type == state_type)
            {
                state.entered.insert(variant);
            }
        }
        let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
            return;
        };
        let _registry = registry_arc.0.read();
        for state in &mut self.reflected_states {
            let Some(component_id) = world.components().get_valid_id(state.type_id) else {
                continue;
            };
            let Some(resource_entity) = world.resource_entities().get(component_id) else {
                continue;
            };
            let Ok(entity_ref) = world.get_entity(resource_entity) else {
                continue;
            };
            let Some(reflected) = state.reflect_component.reflect(entity_ref) else {
                continue;
            };
            let inner = match reflected.reflect_ref() {
                bevy_reflect::ReflectRef::TupleStruct(tuple) => tuple.field(0),
                bevy_reflect::ReflectRef::Struct(value) => value.field("0"),
                _ => None,
            };
            let Some(inner) = inner else {
                continue;
            };
            if let bevy_reflect::ReflectRef::Enum(value) = inner.reflect_ref() {
                state.entered.insert(value.variant_name().to_string());
            }
        }
    }

    /// Record what happened during `frame` (call right after `update()`).
    /// Returns the state schedules that ran during this frame.
    pub fn after_frame(&mut self, world: &World, frame: u64) -> Vec<String> {
        self.record_reflected_states(world);
        let ran: Vec<String> = std::mem::take(
            &mut *self
                .pending
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        self.runs.extend(ran.iter().map(|label| ScheduleRun {
            frame,
            label: label.clone(),
        }));

        let now = world.read_change_tick();
        self.ran_this_frame = !ran.is_empty();
        self.changed_this_frame.clear();
        if frame > 0 {
            for (id, info, _) in world.iter_resources() {
                let name = info.name().to_string();
                if name.starts_with('<') {
                    // DebugName placeholder: bevy's `debug` feature is off.
                    // Engine, harness and game resources look alike then,
                    // so none of them counts as a reaction either.
                    self.names_masked = true;
                    continue;
                }
                if is_engine_path(&name) {
                    continue;
                }
                let Some(ticks) = world.get_resource_change_ticks_by_id(id) else {
                    continue;
                };
                if !ticks.is_changed(self.last_tick, now) {
                    continue;
                }
                let previous = self.last_change.insert(id, frame);
                self.changed_this_frame.push(previous);
                self.resources
                    .entry(name.clone())
                    .and_modify(|r| {
                        r.last_frame = frame;
                        r.frames_changed += 1;
                        if r.change_frames.len() < MAX_CHANGE_FRAMES {
                            r.change_frames.push(frame);
                        }
                    })
                    .or_insert(ResourceChange {
                        name,
                        first_frame: frame,
                        last_frame: frame,
                        frames_changed: 1,
                        change_frames: vec![frame],
                    });
            }
        }
        self.last_tick = now;
        ran
    }

    /// Whether the last recorded frame shows the game reacting to an
    /// input made at frame `press`: a state schedule ran, or a game
    /// resource changed that had been quiet for `quiet` frames before
    /// the press. That filters out resources written every few frames;
    /// a timer firing less often can still coincide with a press, which
    /// is why learning needs two credits. Resources only count when their names are readable
    /// (bevy `debug` feature): masked names cannot be told apart from
    /// the engine's and the harness's own.
    pub fn reacted_after(&self, press: u64, quiet: u64) -> bool {
        self.ran_this_frame
            || self
                .changed_this_frame
                .iter()
                .any(|previous| previous.is_none_or(|p| p + quiet < press))
    }

    /// Finish the trace.
    pub fn into_result(self) -> StateTrace {
        let ran: std::collections::BTreeSet<&str> =
            self.runs.iter().map(|r| r.label.as_str()).collect();
        let schedules_never_run = self
            .labels
            .iter()
            .filter(|l| !ran.contains(l.as_str()))
            .cloned()
            .collect();
        let mut notes = Vec::new();
        if self.labels.is_empty() {
            notes.push(
                "no OnEnter/OnExit/OnTransition schedules found: the game has no \
                 bevy_state states with enter/exit systems, so state progress is \
                 only visible through resource changes"
                    .to_string(),
            );
        }
        if self.names_masked {
            notes.push(
                "some resource names are masked (bevy `debug` feature off): those \
                 resources are not traced"
                    .to_string(),
            );
        }
        let state_coverage = if self.reflected_states.is_empty() {
            None
        } else {
            let mut by_state = Vec::new();
            for state in self.reflected_states {
                let entered_variants: Vec<String> = state.entered.into_iter().collect();
                let never_entered: Vec<String> = state
                    .declared_variants
                    .iter()
                    .filter(|v| !entered_variants.contains(v))
                    .cloned()
                    .collect();
                by_state.push(crate::state::StateTypeCoverage {
                    state_type: state.state_type,
                    declared_variants: state.declared_variants,
                    entered_variants,
                    never_entered,
                });
            }
            by_state.sort_by(|a, b| a.state_type.cmp(&b.state_type));
            Some(crate::state::StateCoverage {
                by_state,
                notes: self.state_coverage_notes,
            })
        };
        StateTrace {
            schedules_run: self.runs,
            schedules_never_run,
            resource_changes: self.resources.into_values().collect(),
            notes,
            state_coverage,
        }
    }
}

/// Add an exclusive sampler to the `StateTransition` schedule so
/// variants entered during a transition (including transient same-frame
/// entries) are observed at transition time, not only at end of frame.
fn install_state_transition_sampler(
    app: &mut App,
    states: &[ReflectedState],
    sink: Arc<Mutex<Vec<(String, String)>>>,
) {
    if states.is_empty() {
        return;
    }
    let descriptors: Vec<(
        String,
        std::any::TypeId,
        bevy_ecs::reflect::ReflectComponent,
    )> = states
        .iter()
        .map(|s| (s.state_type.clone(), s.type_id, s.reflect_component.clone()))
        .collect();
    let Some(mut schedules) = app.world_mut().get_resource_mut::<Schedules>() else {
        return;
    };
    for (label, schedule) in schedules.iter_mut() {
        if format!("{label:?}") != "StateTransition" {
            continue;
        }
        schedule.add_systems(move |world: &mut World| {
            let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
            else {
                return;
            };
            let _registry = registry_arc.0.read();
            let mut sampled = Vec::new();
            for (state_type, type_id, reflect_component) in &descriptors {
                let Some(component_id) = world.components().get_valid_id(*type_id) else {
                    continue;
                };
                let Some(resource_entity) = world.resource_entities().get(component_id) else {
                    continue;
                };
                let Ok(entity_ref) = world.get_entity(resource_entity) else {
                    continue;
                };
                let Some(reflected) = reflect_component.reflect(entity_ref) else {
                    continue;
                };
                let inner = match reflected.reflect_ref() {
                    bevy_reflect::ReflectRef::TupleStruct(tuple) => tuple.field(0),
                    bevy_reflect::ReflectRef::Struct(value) => value.field("0"),
                    _ => None,
                };
                let Some(inner) = inner else {
                    continue;
                };
                if let bevy_reflect::ReflectRef::Enum(value) = inner.reflect_ref() {
                    sampled.push((state_type.clone(), value.variant_name().to_string()));
                }
            }
            if !sampled.is_empty() {
                sink.lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .extend(sampled);
            }
        });
        break;
    }
}

/// Merge per-episode reflected state coverage into an accumulator.
pub(crate) fn merge_state_coverage(
    acc: &mut Option<crate::state::StateCoverage>,
    new: crate::state::StateCoverage,
) {
    let Some(acc) = acc.as_mut() else {
        *acc = Some(new);
        return;
    };
    for row in new.by_state {
        if let Some(existing) = acc
            .by_state
            .iter_mut()
            .find(|r| r.state_type == row.state_type)
        {
            for v in row.declared_variants {
                if !existing.declared_variants.contains(&v) {
                    existing.declared_variants.push(v);
                }
            }
            let mut entered: std::collections::BTreeSet<String> =
                existing.entered_variants.iter().cloned().collect();
            entered.extend(row.entered_variants);
            existing.entered_variants = entered.into_iter().collect();
            existing.never_entered = existing
                .declared_variants
                .iter()
                .filter(|v| !existing.entered_variants.contains(v))
                .cloned()
                .collect();
        } else {
            acc.by_state.push(row);
        }
    }
    acc.by_state.sort_by(|a, b| a.state_type.cmp(&b.state_type));
    for note in new.notes {
        if !acc.notes.contains(&note) {
            acc.notes.push(note);
        }
    }
}

/// Discover reflected `State<S>` resources and their enum variants.
///
/// A state enum is enumerable through reflection only when the game
/// registered it (for example `App::register_type_state::<S>()`); an
/// unregistered state still appears in the schedule trace but cannot be
/// reported as a declared-variant denominator.
fn discover_reflected_states(world: &World) -> (Vec<ReflectedState>, Vec<String>) {
    let Some(registry_arc) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
        return (Vec::new(), Vec::new());
    };
    let registry = registry_arc.0.read();
    let mut states = Vec::new();
    let mut notes = Vec::new();
    for type_reg in registry.iter() {
        let full_path = type_reg.type_info().type_path_table().path();
        let short_path = type_reg.type_info().type_path_table().short_path();
        if !full_path.starts_with("bevy_state::") || !short_path.starts_with("State<") {
            continue;
        }
        let Some(reflect_component) = type_reg.data::<bevy_ecs::reflect::ReflectComponent>() else {
            continue;
        };
        let Some(inner_path) = full_path
            .split_once("State<")
            .and_then(|(_, rest)| rest.strip_suffix('>'))
        else {
            continue;
        };
        let Some(inner_reg) = registry
            .iter()
            .find(|reg| reg.type_info().type_path() == inner_path)
        else {
            notes.push(format!(
                "reflected state {inner_path} has no type registration: declared variants are unknown"
            ));
            continue;
        };
        let Ok(enum_info) = inner_reg.type_info().as_enum() else {
            notes.push(format!(
                "reflected state {inner_path} is not an enum: declared variants are unknown"
            ));
            continue;
        };
        let declared_variants = enum_info
            .variant_names()
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        states.push(ReflectedState {
            state_type: inner_path.to_string(),
            declared_variants,
            entered: std::collections::BTreeSet::new(),
            type_id: type_reg.type_id(),
            reflect_component: reflect_component.clone(),
        });
    }
    (states, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_schedule_labels_are_recognized() {
        assert!(is_state_schedule("OnEnter(Settings)"));
        assert!(is_state_schedule("OnExit(Main)"));
        assert!(is_state_schedule("OnTransition { exited: A, entered: B }"));
        assert!(!is_state_schedule("Update"));
        assert!(!is_state_schedule("FixedUpdate"));
    }

    #[test]
    fn engine_resource_paths_are_excluded() {
        assert!(is_engine_path("bevy_time::time::Time"));
        assert!(is_engine_path("bevy_playtest::driver::RunViolations"));
        assert!(!is_engine_path("fixture_game_menu::DisplayQuality"));
    }
}
