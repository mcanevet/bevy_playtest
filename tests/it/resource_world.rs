//! Resource/world consistency oracle twins (`resource_world_mismatch`):
//! run-self-learned association between a reflected game resource and a
//! reflected game component lifecycle. Starts informational (never gates).

use crate::common;
use crate::engine_clock_drivers::EcScoreboard;
use crate::eventually_enters::EeCourier;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

#[derive(Component)]
struct RwEnemy;

#[derive(Component)]
struct RwShield;

/// Plain unreflected game state: no Reflect, no register_type.
#[derive(Resource, Default)]
struct RwPlainScore(i32);

#[derive(Component)]
struct RwPlainBrick;

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42,"passive":true},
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
    app.register_type::<EcScoreboard>();
    app.register_type::<EeCourier>();
    app.register_type::<Transform>();
    app.insert_resource(EcScoreboard::default());
    for _ in 0..bricks {
        app.world_mut().spawn(EeCourier);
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

fn base_plain_app(bricks: usize) -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    // Deliberately NOT registered: neither type derives Reflect.
    app.insert_resource(RwPlainScore(0));
    for _ in 0..bricks {
        app.world_mut().spawn(RwPlainBrick);
    }
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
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

fn first_brick(q: &Query<Entity, With<EeCourier>>) -> Option<Entity> {
    q.iter().next()
}

#[test]
fn same_frame_learning_then_resource_change_without_lifecycle_fires_informationally() {
    let _slot = common::run_slot();
    let mut app = base_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10) {
                score.home += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 13 {
                // Drift: resource changes, no component lifecycle nearby.
                score.home += 1;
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
    assert!(v.detail.contains("EcScoreboard"), "{}", v.detail);
    assert!(v.detail.contains("EeCourier"), "{}", v.detail);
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
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            // Resource writes on one frame, Commands-flushed despawns on
            // the next: still coincident within ±1.
            if matches!(n, 1 | 6 | 11 | 16) {
                score.home += 1;
            }
            if matches!(n, 2 | 7 | 12 | 17) {
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 22 {
                // Resource-only drift after establishment.
                score.home += 1;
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
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10) {
                score.home += 1;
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
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7) {
                score.home += 1;
                if let Some(e) = first_brick(&q) {
                    commands.entity(e).despawn();
                }
            }
            if n == 10 {
                // Only 3 coincident changes so far; 4th is non-coincident,
                // so the association is not established (3/4 < 90%).
                score.home += 1;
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
        |mut step: Local<u32>, mut score: ResMut<EcScoreboard>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10 | 13) {
                // Resource changes with no component lifecycle at all:
                // there is no healthy pair to learn from.
                score.home += 1;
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
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10 | 13 | 16 | 19 | 22) {
                score.home += 1;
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
         mut score: ResMut<EcScoreboard>,
         time: Option<ResMut<bevy_time::Time<bevy_time::Virtual>>>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            if let Some(mut time) = time {
                // Engine resource changes every frame, coincident with the
                // healthy phase and then on its own.
                time.advance_by(std::time::Duration::from_secs_f64(1.0 / 60.0));
            }
            if matches!(n, 1 | 4 | 7 | 10) {
                score.home += 1;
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

#[test]
fn unreflected_resource_and_component_are_observed_generically() {
    let _slot = common::run_slot();
    let mut app = base_plain_app(8);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<RwPlainScore>,
         mut commands: Commands,
         q: Query<Entity, With<RwPlainBrick>>| {
            let n = *step;
            *step += 1;
            if matches!(n, 1 | 4 | 7 | 10) {
                score.0 += 1;
                if let Some(e) = q.iter().next() {
                    commands.entity(e).despawn();
                }
            }
            if n == 13 {
                score.0 += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_world_mismatch")
        .expect("unreflected Score/Brick pair must be learned via ticks/ECS counts");
    assert!(v.detail.contains("RwPlainScore"), "{}", v.detail);
    assert!(v.detail.contains("RwPlainBrick"), "{}", v.detail);
}

#[test]
fn independent_enemy_transitions_do_not_establish_reverse_direction() {
    let _slot = common::run_slot();
    let mut app = base_app(0);
    for _ in 0..30 {
        app.world_mut().spawn(RwEnemy);
    }
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<RwEnemy>>| {
            let n = *step;
            *step += 1;
            // Enemy transitions every frame 1..=15 (independent backlog).
            if (1..=15).contains(&n) {
                if let Some(e) = q.iter().next() {
                    commands.entity(e).despawn();
                }
            }
            // Score changes only during four of those enemy transitions.
            if (5..=8).contains(&n) {
                score.home += 1;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !has_mismatch(&report),
        "4/15 enemy events coincident must not establish lifecycle->resource: {:?}",
        report.violations
    );
}

#[test]
fn multiple_component_kinds_with_independent_churn_stay_quiet() {
    let _slot = common::run_slot();
    let mut app = base_app(0);
    // Four entities carrying both kinds, plus a shield-only pool.
    for _ in 0..4 {
        app.world_mut().spawn((EeCourier, RwShield));
    }
    for _ in 0..20 {
        app.world_mut().spawn(RwShield);
    }
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         bricks: Query<Entity, With<EeCourier>>,
         shields_only: Query<Entity, (With<RwShield>, Without<EeCourier>)>| {
            let n = *step;
            *step += 1;
            if (5..=8).contains(&n) {
                score.home += 1;
                if let Some(e) = bricks.iter().next() {
                    commands.entity(e).despawn();
                }
            }
            // Shield-only entities churn independently on other frames.
            if matches!(n, 1 | 3 | 9 | 11 | 13) {
                commands.spawn(RwShield);
            }
            if matches!(n, 2 | 4 | 10 | 12 | 14) {
                if let Some(e) = shields_only.iter().next() {
                    commands.entity(e).despawn();
                }
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !has_mismatch(&report),
        "independent Shield churn must not establish reverse association: {:?}",
        report.violations
    );
}

#[test]
fn only_established_direction_is_checked() {
    let _slot = common::run_slot();
    let mut app = base_app(10);
    app.add_systems(
        Update,
        |mut step: Local<u32>,
         mut score: ResMut<EcScoreboard>,
         mut commands: Commands,
         q: Query<Entity, With<EeCourier>>| {
            let n = *step;
            *step += 1;
            // Resource changes every frame for a long stretch (including
            // one resource-only drift after the component stops).
            if (1..=22).contains(&n) {
                score.home += 1;
            }
            // Component lifecycle only on 4 coincident frames, then one
            // lifecycle-only drift after the resource stopped changing.
            if matches!(n, 5 | 10 | 15 | 20 | 25) {
                if let Some(e) = q.iter().next() {
                    commands.entity(e).despawn();
                }
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_world_mismatch")
        .expect("lifecycle->resource direction establishes independently");
    assert!(v.detail.contains("lifecycle->resource"), "{}", v.detail);
    assert_eq!(v.first_frame, 25, "{}", v.detail);
    assert_eq!(
        v.count, 1,
        "resource-only change at frame 22 must not fire an unestablished forward direction: {}",
        v.detail
    );
}
