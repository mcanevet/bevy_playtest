//! Focused tests: final-state oracle placement, full-transform NaN
//! scope, advisory world-scale heuristics, and per-axis selected-actor
//! gating.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::report::__internal::RunState;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::{run_scenario, scenario::Scenario};
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

fn scenario(json: &str) -> Scenario {
    serde_json::from_str(json).expect("scenario parses")
}

#[test]
fn nan_written_in_last_on_final_frame_is_caught() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    app.add_systems(
        bevy_app::Last,
        |state: Res<RunState>, mut q: Query<&mut Transform>| {
            if state.frame == 4 {
                for mut t in q.iter_mut() {
                    t.translation.x = f32::NAN;
                }
            }
        },
    );
    let report = run_scenario(
        &mut app,
        &scenario(r#"{"bot":{"type":"scripted","passive":true},"duration_s":0.5,"tps":10}"#),
    )
    .expect("run completes");
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "finite_transforms")
        .expect("final-frame NaN must be caught");
    assert_eq!(finding.first_frame, 4);
    assert!(report.status.is_game_failure());
}

#[test]
fn nan_rotation_is_caught() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.rotation.x = f32::NAN;
        }
    });
    let report = run_scenario(
        &mut app,
        &scenario(r#"{"bot":{"type":"scripted","passive":true},"duration_s":0.3,"tps":10}"#),
    )
    .expect("run completes");
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "finite_transforms" && v.detail.contains("rotation.x")));
    assert!(report.status.is_game_failure());
}

#[test]
fn nan_scale_is_caught() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.scale.z = f32::INFINITY;
        }
    });
    let report = run_scenario(
        &mut app,
        &scenario(r#"{"bot":{"type":"scripted","passive":true},"duration_s":0.3,"tps":10}"#),
    )
    .expect("run completes");
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "finite_transforms")
        .expect("non-finite scale must be caught");
    assert!(finding.detail.contains("scale.z"), "{}", finding.detail);
}

#[test]
fn frozen_world_is_a_non_gating_diagnostic() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    let report = run_scenario(
        &mut app,
        &scenario(
            r#"{"bot":{"type":"scripted","passive":true},"duration_s":2.0,"tps":20,
                "liveness":{"timeout_s":0.2}}"#,
        ),
    )
    .expect("run completes");
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        report.has_diagnostic("frozen_world", "world"),
        "{:?}",
        report.diagnostics
    );
    assert!(!report.has_violation("frozen_world", "world"));
}

#[test]
fn runaway_heuristic_is_a_non_gating_diagnostic() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 100.0;
        }
    });
    let report = run_scenario(
        &mut app,
        &scenario(r#"{"bot":{"type":"scripted","passive":true},"duration_s":2.0,"tps":20}"#),
    )
    .expect("run completes");
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.rule == "nodes_in_bounds" && d.detail.contains("still moving away")),
        "{:?}",
        report.diagnostics
    );
    assert!(report.violations.is_empty(), "{:?}", report.violations);
}

#[test]
fn wrong_axis_after_widening_stays_advisory() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.register_type::<Actor>();
    // The selected actor is inside the declared box; the unselected
    // entity is outside the default y extent, inside the declared x
    // extent, while growing on x (the wrong axis): the max-axis streak
    // reports a diagnostic but must never gate.
    app.world_mut().spawn((Actor, Transform::default()));
    app.world_mut()
        .spawn(Transform::from_xyz(1500.0, 1100.0, 0.0));
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 1.0;
        }
    });
    let report = run_scenario(
        &mut app,
        &scenario(
            r#"{"bot":{"type":"scripted","passive":true},"duration_s":1.0,"tps":20,
                "invariants":[{"name":"wide_x","rule":"nodes_in_bounds",
                    "target_selector":{"with_component":{"name":"Actor"}},
                    "min_x":-500.0,"max_x":3800.0}]}"#,
        ),
    )
    .expect("run completes");
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.rule == "nodes_in_bounds" && d.detail.contains("still moving away")),
        "{:?}",
        report.diagnostics
    );
}

#[derive(Component, Reflect, Default)]
#[reflect(Component, no_auto_register)]
struct Actor;

#[test]
fn selected_actor_per_axis_bounds_gate() {
    let _slot = common::run_slot();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.register_type::<Actor>();
    app.world_mut().spawn((Actor, Transform::default()));
    // Unselected entity far outside the declared box: selector-scoped
    // bounds must judge only the selected actor set.
    app.world_mut().spawn(Transform::from_xyz(5000.0, 0.0, 0.0));
    app.add_systems(Update, |mut q: Query<&mut Transform, With<Actor>>| {
        for mut t in q.iter_mut() {
            t.translation.y = 150.0;
        }
    });
    let report = run_scenario(
        &mut app,
        &scenario(
            r#"{"bot":{"type":"scripted","passive":true},"duration_s":0.3,"tps":10,
                "invariants":[{"name":"actor_area","rule":"nodes_in_bounds",
                    "target_selector":{"with_component":{"name":"Actor"}},
                    "min_x":-100.0,"max_x":100.0,
                    "min_y":-100.0,"max_y":100.0}]}"#,
        ),
    )
    .expect("run completes");
    assert!(report.status.is_game_failure());
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "nodes_in_bounds" && v.target == "actor_area"));
}
