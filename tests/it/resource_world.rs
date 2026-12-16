//! Resource/world consistency oracle twins (`resource_world_mismatch`):
//! run-self-learned association between a reflected game resource and a
//! reflected game component lifecycle. Starts informational (never gates).

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct RwScore(i32);

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct RwBrick;

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":42,"passive":true},
            "duration_s":0.5,"tps":60}"#,
    )
    .expect("scenario parses")
}

fn base_app(bricks: usize) -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    app.register_type::<RwScore>();
    app.register_type::<RwBrick>();
    app.register_type::<Transform>();
    app.insert_resource(RwScore(0));
    for _ in 0..bricks {
        app.world_mut().spawn(RwBrick);
    }
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    // Frozen-world silencer unrelated to the learned pair.
    app.add_systems(Update, |mut q: Query<&mut Transform>, mut t: Local<f32>| {
        *t += 0.05;
        for mut tr in q.iter_mut() {
            tr.translation.y = 0.01 * t.sin();
        }
    });
    app
}

fn has_mismatch(report: &bevy_playtest::state::PlaytestReport) -> bool {
    report
        .violations
        .iter()
        .any(|v| v.rule == "resource_world_mismatch")
}

fn first_brick(q: &Query<Entity, With<RwBrick>>) -> Option<Entity> {
    q.iter().next()
}

#[test]
fn same_frame_learning_then_resource_change_without_lifecycle_fires_informationally() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10) {
                score.0 += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 13 {
                // Drift: resource changes, no component lifecycle nearby.
                score.0 += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "resource_world_mismatch starts informational: {:?}",
        report.violations
    );
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_world_mismatch")
        .expect("drift after 4 healthy coincident events must fire");
    assert!(v.detail.contains("RwScore"), "{}", v.detail);
    assert!(v.detail.contains("RwBrick"), "{}", v.detail);
    assert!(v.detail.contains("4/4"), "evidence rate: {}", v.detail);
    assert!(v.detail.contains("100%"), "evidence rate: {}", v.detail);
}

#[test]
fn plus_minus_one_frame_coincidence_learns_commands_flush_lag() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            // Resource writes on one frame, Commands-flushed despawns on
            // the next: still coincident within ±1.
            if matches!(n, 1 | 6 | 11 | 16) {
                score.0 += 1;
            }
            if matches!(n, 2 | 7 | 12 | 17) {
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 22 {
                // Resource-only drift after establishment.
                score.0 += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        has_mismatch(&report),
        "±1-frame coincident pairs must establish and then catch drift: {:?}",
        report.violations
    );
}

#[test]
fn reverse_direction_lifecycle_without_resource_fires() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10) {
                score.0 += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 13 {
                // Drift: despawn without resource change.
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_world_mismatch")
        .expect("lifecycle-only drift must fire");
    assert!(v.detail.contains("lifecycle delta"), "{}", v.detail);
    assert!(v.detail.contains("-1"), "{}", v.detail);
}

#[test]
fn no_violation_before_learning_threshold() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7) {
                score.0 += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 10 {
                // Only 3 coincident changes so far; 4th is non-coincident,
                // so the association is not established (3/4 < 90%).
                score.0 += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        !has_mismatch(&report),
        "no violation before establishment (MIN_EVENTS=4): {:?}",
        report.violations
    );
}

#[test]
fn zero_evidence_silence() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>, mut score: ResMut<RwScore>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10 | 13) {
                // Resource changes with no component lifecycle at all:
                // there is no healthy pair to learn from.
                score.0 += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        !has_mismatch(&report),
        "zero-evidence runs stay silent: {:?}",
        report.violations
    );
}

#[test]
fn clean_coincident_run_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app(12);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10 | 13 | 16 | 19 | 22) {
                score.0 += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !has_mismatch(&report),
        "clean coincident pairing must stay quiet: {:?}",
        report.violations
    );
}

#[test]
fn engine_resources_and_components_are_excluded() {
    use bevy_playtest::digest::resource_is_excluded;

    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.register_type::<bevy_time::Time<bevy_time::Virtual>>();
    app.insert_resource(bevy_time::Time::<bevy_time::Virtual>::default());
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwScore>,
         time: Option<ResMut<bevy_time::Time<bevy_time::Virtual>>>,
         mut commands: Commands,
         q: Query<Entity, With<RwBrick>>| {
            let n = *step;
            *step += 1;
            if let Some(mut time) = time {
                // Engine resource changes every frame, coincident with the
                // healthy phase and then on its own.
                time.advance_by(std::time::Duration::from_secs_f64(1.0 / 60.0));
            }
            if matches!(n, 1 | 4 | 7 | 10) {
                score.0 += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
                commands.spawn(Transform::default());
            }
            if n == 13 {
                // Engine component lifecycle only; resource silent.
                commands.spawn(Transform::default());
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    for v in &report.violations {
        if v.rule == "resource_world_mismatch" {
            assert!(
                !v.detail.contains("Time<Virtual>"),
                "engine resource leaked into association: {}",
                v.detail
            );
            assert!(
                !v.detail.contains("Transform"),
                "engine component leaked into association: {}",
                v.detail
            );
        }
    }
    assert!(resource_is_excluded(
        "bevy_playtest::driver::RunState",
        "RunState"
    ));
    assert!(resource_is_excluded(
        "bevy_time::Time<bevy_time::Virtual>",
        "Time"
    ));
    assert!(resource_is_excluded(
        "bevy_transform::Transform",
        "Transform"
    ));
}
