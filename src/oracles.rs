//! Minimal final-state oracle suite: bounds, NaN.
//!
//! These checks run from the driver loop AFTER `app.update()` returns,
//! the same doctrine the recorders use: no schedule placement — not even
//! `Last` — can guarantee ordering relative to the game's own systems, so
//! the only guaranteed end-of-frame observation point is outside all
//! schedules. Scenario configuration gates which families run (bounds/NaN
//! run over all entities with a zero-annotation query, so they stay
//! meaningful on games with no bevy_playtest-specific code). The other
//! rule families — frozen-world (diagnostic), panic capture, and log
//! findings — live in [`crate::driver`] / [`crate::sinks`]; see
//! [`crate::rules`] for the full registry and each rule's meaning.

use bevy_ecs::prelude::*;
use bevy_transform::prelude::Transform;

use crate::driver::{RunDiagnostics, RunState, RunViolations};
use crate::rules::Rule;

/// Default play-space half-extent (±1000 on all axes), used for the
/// runaway diagnostic when the scenario declares no bounds. A DECLARED
/// `nodes_in_bounds` invariant still gets its strict per-axis box check
/// from `invariant_eval` AND widens this heuristic's effective box per
/// axis (see [`report_runaway_bounds`]); the heuristic is advisory only
/// and never gates.
pub const DEFAULT_BOUNDS_EXTENT: f32 = 1000.0;

/// How long (seconds of game time) an entity must keep moving AWAY
/// while outside the default bounds before the runaway heuristic reports.
pub const RUNAWAY_SECONDS: f32 = 0.5;

/// Default bounds diagnostic: reports RUNAWAY geometry under `diagnostics`.
/// An entity is reported when it is outside the effective runaway box AND
/// its distance (largest absolute coordinate, per axis vs. that axis's
/// effective extent) grew on every frame of the last [`RUNAWAY_SECONDS`].
///
/// The effective box starts at ±[`DEFAULT_BOUNDS_EXTENT`] on every axis and
/// WIDENS per axis when the scenario declares `nodes_in_bounds`
/// invariants: each declared bound (min or max) pushes that axis's extent
/// to at least its own absolute value, so an entity inside a DECLARED box
/// never enters the streak tracker, no matter how far the declared world
/// reaches. The union over multiple invariants is per-axis, and an axis
/// nobody declares keeps the default — the widening is strictly
/// authoring-gated, never free.
///
/// Being far away is not enough: games routinely place level geometry
/// beyond ±1000 (thetawave's arena barrier sits at y = 2250), and a
/// default box cannot know a game's world size. What is worth surfacing
/// as a diagnostic is something that keeps flying off and is never
/// despawned, like a leaked projectile. Gating for bounds comes only from
/// a declared per-axis `nodes_in_bounds` invariant on a selected actor set.
///
/// This heuristic is advisory: its findings go to `diagnostics` and never
/// change the verdict.
pub fn report_runaway_bounds(world: &mut World) {
    let (frame, extents, needed, previous) = {
        let state = world.resource::<RunState>();
        let needed = ((state.tps.max(1) as f32) * RUNAWAY_SECONDS)
            .ceil()
            .max(1.0) as u32;
        (
            state.frame,
            state.runaway_extents(),
            needed,
            state.runaway_outward.clone(),
        )
    };
    let transforms: Vec<(Entity, [f32; 3])> = {
        let mut query = world.query::<(Entity, &Transform)>();
        query
            .iter(world)
            .map(|(entity, transform)| {
                let t = transform.translation;
                (entity, [t.x, t.y, t.z])
            })
            .collect()
    };
    let mut next: std::collections::HashMap<Entity, (f32, u32)> =
        std::collections::HashMap::with_capacity(previous.len());
    let mut findings: Vec<(Entity, [f32; 3], u32)> = Vec::new();
    for (entity, [x, y, z]) in transforms {
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            continue; // NaN oracle owns this case
        }
        // Streak metric unchanged (largest absolute coordinate):
        // an entity outside ANY axis's extent accumulates here,
        // exactly as before when nothing is declared.
        let distance = x.abs().max(y.abs()).max(z.abs());
        if x.abs() <= extents[0] && y.abs() <= extents[1] && z.abs() <= extents[2] {
            continue;
        }
        let streak = match previous.get(&entity) {
            Some(&(last, streak)) if distance > last => streak + 1,
            _ => 0,
        };
        next.insert(entity, (distance, streak));
        if streak >= needed {
            findings.push((entity, [x, y, z], needed));
        }
    }
    world.resource_mut::<RunState>().runaway_outward = next;
    if findings.is_empty() {
        return;
    }
    if let Some(mut diagnostics) = world.get_resource_mut::<RunDiagnostics>() {
        for (entity, [x, y, z], needed) in findings {
            diagnostics.0.report(
                Rule::NodesInBounds,
                &format!("{entity:?}"),
                format!(
                    "entity {entity:?} out of bounds and still moving away after \
                     {needed} frames: ({x:.2}, {y:.2}, {z:.2})"
                ),
                frame,
            );
        }
    }
}

/// NaN oracle: all `Transform`s must hold finite values across every one
/// of the ten local transform floats (translation, rotation, scale).
/// Queries ALL entities (zero-annotation) so the oracle is never vacuous
/// on games that use no bevy_playtest-specific code.
pub fn check_finite_transforms(world: &mut World) {
    let frame = world.resource::<RunState>().frame;
    let findings: Vec<(Entity, String)> = {
        let mut query = world.query::<(Entity, &Transform)>();
        query
            .iter(world)
            .filter_map(|(entity, transform)| {
                let t = &transform.translation;
                let r = &transform.rotation;
                let s = &transform.scale;
                let fields = [
                    ("translation.x", t.x),
                    ("translation.y", t.y),
                    ("translation.z", t.z),
                    ("rotation.x", r.x),
                    ("rotation.y", r.y),
                    ("rotation.z", r.z),
                    ("rotation.w", r.w),
                    ("scale.x", s.x),
                    ("scale.y", s.y),
                    ("scale.z", s.z),
                ];
                let bad: Vec<&str> = fields
                    .iter()
                    .filter(|(_, value)| !value.is_finite())
                    .map(|(name, _)| *name)
                    .collect();
                (!bad.is_empty()).then(|| {
                    (
                        entity,
                        format!(
                            "entity {entity:?} has non-finite transform ({})",
                            bad.join(", ")
                        ),
                    )
                })
            })
            .collect()
    };
    if findings.is_empty() {
        return;
    }
    if let Some(mut violations) = world.get_resource_mut::<RunViolations>() {
        for (entity, detail) in findings {
            violations.0.report(
                Rule::FiniteTransforms,
                &format!("{entity:?}"),
                detail,
                frame,
            );
        }
    }
}
