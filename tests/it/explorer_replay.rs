//! Explorer v2 replay: when live exploration stalls, an under-explored
//! archived place is replayed in a fresh App and exploration continues
//! from there.

#![cfg(feature = "takeover")]

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use bevy_playtest::{run_scenario, run_scenario_with_archive};

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum Phase {
    #[default]
    Menu,
    Level,
    Dead,
    Won,
}

#[derive(Resource, Default, Debug)]
struct LevelFrames(u32);

/// Generation of the App being built: live episode is 1, replay episodes
/// are later. In the replay App the Level screen lasts long enough to be
/// explored; in the live App it vanishes before live exploration's next
/// action.
#[derive(Resource, Debug)]
struct Generation(usize);

const OPEN_KEY: KeyCode = KeyCode::KeyN;
const WIN_KEY: KeyCode = KeyCode::KeyM;

fn open_level(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<Phase>>) {
    if keys.just_pressed(OPEN_KEY) {
        next.set(Phase::Level);
    }
}

fn level_logic(
    keys: Res<ButtonInput<KeyCode>>,
    phase: Res<State<Phase>>,
    generation: Res<Generation>,
    mut frames: ResMut<LevelFrames>,
    mut next: ResMut<NextState<Phase>>,
) {
    if *phase.get() != Phase::Level {
        return;
    }
    frames.0 += 1;
    let ttl = if generation.0 <= 1 { 8 } else { 100 };
    if keys.just_pressed(WIN_KEY) {
        next.set(Phase::Won);
    } else if frames.0 >= ttl {
        next.set(Phase::Dead);
    }
}

fn reset_level(mut frames: ResMut<LevelFrames>) {
    frames.0 = 0;
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn game() -> App {
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<Phase>()
        .init_resource::<LevelFrames>()
        .insert_resource(Generation(generation))
        .add_systems(Startup, setup)
        .add_systems(Update, (open_level, level_logic))
        .add_systems(OnEnter(Phase::Menu), reset_level)
        .add_systems(OnEnter(Phase::Level), reset_level)
        .add_systems(OnEnter(Phase::Dead), reset_level)
        .add_systems(OnEnter(Phase::Won), || {});
    app
}

fn explore_scenario(duration_s: f32) -> bevy_playtest::scenario::Scenario {
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"explorer","seed":1,"raw_surface":{{"keys":["KeyM","KeyN"],"mouse_buttons":[]}}}},"duration_s":{duration_s},"tps":60}}"#
    ))
    .unwrap()
}

#[test]
fn live_stalls_then_replay_lands_and_wins() {
    let _slot = common::run_slot();
    let scenario = explore_scenario(12.0);
    let report = run_scenario_with_archive(game, &scenario).expect("archived run completes");
    let archive = report.archive.expect("explorer archive summary");
    assert!(
        archive.replays_landed >= 1,
        "replay must land on the under-explored Level place: {archive:?}"
    );
    assert!(
        archive.replays_abandoned == 0,
        "the replay must not be abandoned: {archive:?}"
    );
    let trace = report.state_trace.expect("state trace");
    let won = trace
        .schedules_run
        .iter()
        .any(|s| s.label == "OnEnter(Won)");
    assert!(
        won,
        "exploration resumed from the replayed place and reached Won: {:?}",
        trace
            .schedules_run
            .iter()
            .map(|s| s.label.as_str())
            .collect::<Vec<_>>()
    );
    // Frames in the action log stay ordered across episodes.
    let frames: Vec<u64> = report.action_log.iter().map(|e| e.frame).collect();
    assert!(
        frames.windows(2).all(|w| w[0] <= w[1]),
        "action log frames monotonic across episodes: {frames:?}"
    );
    // Findings stay unique per (rule, target) and ordered by frame across
    // episodes: the replay prefix adds no duplicate findings.
    let mut keys: Vec<(&str, &str)> = report
        .violations
        .iter()
        .map(|v| (v.rule.name(), v.target.as_str()))
        .collect();
    let before = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(
        keys.len(),
        before,
        "no duplicate (rule, target) findings across episodes: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.name(), v.target.as_str(), v.first_frame))
            .collect::<Vec<_>>()
    );
    assert!(
        report
            .violations
            .windows(2)
            .all(|w| w[0].first_frame <= w[1].first_frame),
        "violation frames ordered across episodes"
    );
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum TimeoutPhase {
    #[default]
    Menu,
    Loading,
}

fn timeout_open(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<TimeoutPhase>>) {
    if keys.just_pressed(OPEN_KEY) {
        next.set(TimeoutPhase::Loading);
    }
}

/// Loading immediately schedules Dead-like Menu return: it exists for a
/// single frame, so a 2-frame settle match can never hold.
fn timeout_loading(mut next: ResMut<NextState<TimeoutPhase>>) {
    next.set(TimeoutPhase::Menu);
}

fn timeout_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<TimeoutPhase>()
        .add_systems(Startup, setup)
        .add_systems(Update, timeout_open)
        .add_systems(OnEnter(TimeoutPhase::Loading), timeout_loading)
        .add_systems(OnEnter(TimeoutPhase::Menu), || {});
    app
}

#[test]
fn unreproducible_place_is_abandoned_and_not_retried() {
    let _slot = common::run_slot();
    let scenario = explore_scenario(10.0);
    let report =
        run_scenario_with_archive(timeout_game, &scenario).expect("archived run completes");
    let archive = report.archive.expect("explorer archive summary");
    assert!(
        archive.replays_abandoned >= 1,
        "a place that never matches the settle requirement is abandoned: {archive:?}"
    );
    assert_eq!(
        archive.replays_landed, 0,
        "no replay can land on the one-frame Loading place: {archive:?}"
    );
    assert_eq!(
        archive.replays_attempted, archive.replays_abandoned,
        "abandoned entries are counted once and not retried: {archive:?}"
    );
}

#[test]
fn non_explorer_path_is_unchanged() {
    let _slot = common::run_slot();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,"passive":true},"duration_s":0.2,"tps":60}"#,
    )
    .unwrap();
    let mut app = game();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        report.archive.is_none(),
        "non-explorer runs carry no archive summary"
    );
}

// --- Review-fix regressions ------------------------------------------------

/// A setup plugin that logs an error at `finish`: used to prove replay
/// App setup is captured/suppressed correctly.
struct SetupLogPlugin;

impl Plugin for SetupLogPlugin {
    fn build(&self, _app: &mut App) {}
    fn finish(&self, _app: &mut App) {
        tracing::error!("replay setup error");
    }
}

#[test]
fn early_episode_gating_violation_survives_merge() {
    let _slot = common::run_slot();
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let build = || {
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let mut app = game();
        // Live episode has a NaN transform (a gating finite_transforms
        // violation reported mid-frame); replay App is clean.
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Name::new("ReplayTarget"), Transform::default()));
        })
        .add_systems(Update, move |mut q: Query<&mut Transform, With<Name>>| {
            for mut t in q.iter_mut() {
                if generation == 1 {
                    t.translation.x = f32::NAN;
                } else {
                    t.translation.x = 1.0;
                }
            }
        });
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(
        archive.replays_landed >= 1,
        "replay must have happened: {archive:?}"
    );
    assert!(
        report.status.is_game_failure(),
        "episode 0 gating violation must fail the merged run: {:?}",
        report.violations
    );
    let nan = report
        .violations
        .iter()
        .find(|v| v.rule == "finite_transforms")
        .expect("episode 0 finite_transforms preserved");
    assert!(nan.count >= 1);
    let summary = report
        .finding_summary
        .as_ref()
        .expect("finding summary computed on merged violations");
    assert!(
        summary.gating >= 1,
        "finding summary must count the early gating violation: {summary:?}"
    );
}

#[test]
fn report_sections_merge_across_episodes() {
    let _slot = common::run_slot();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"record_digest":true,"liveness":{"progress":{"mode":"auto"}}}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(game, &scenario).expect("archived run completes");
    let trace = report.state_trace.expect("state trace");
    let labels: Vec<&str> = trace
        .schedules_run
        .iter()
        .map(|s| s.label.as_str())
        .collect();
    assert!(labels.contains(&"OnEnter(Menu)"), "episode 0 trace kept");
    assert!(labels.contains(&"OnEnter(Level)"), "level trace merged");
    assert!(
        labels.contains(&"OnEnter(Won)"),
        "replay episode trace kept"
    );
    // Schedule frames span both episodes monotonically.
    assert!(
        trace
            .schedules_run
            .windows(2)
            .all(|w| w[0].frame <= w[1].frame),
        "schedule runs ordered across episodes"
    );
    assert!(
        !report.state_digest.is_empty(),
        "digest series merged across episodes"
    );
    assert!(
        report
            .state_digest
            .windows(2)
            .all(|w| w[0].frame <= w[1].frame),
        "digest frames monotonic across episodes"
    );
    assert!(
        !report.progress_samples.is_empty(),
        "progress samples merged across episodes"
    );
    assert!(
        report
            .progress_samples
            .windows(2)
            .all(|w| w[0].frame <= w[1].frame),
        "progress sample frames monotonic across episodes"
    );
}

#[test]
fn replay_setup_logging_produces_no_finding() {
    let _slot = common::run_slot();
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let build = || {
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let mut app = game();
        if generation > 1 {
            // Logs during replay App finish (after run acquisition, before
            // the replay place matches): must be suppressed.
            app.add_plugins(SetupLogPlugin);
        }
        app
    };
    let scenario = explore_scenario(12.0);
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(
        archive.replays_landed >= 1,
        "replay must have happened: {archive:?}"
    );
    assert!(
        !report.violations.iter().any(|v| v.rule == "log_error"),
        "replay setup logging must be suppressed: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.detail.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        report.capture_lost > 0,
        "suppressed replay-prefix drop must increment capture_lost"
    );
    assert!(
        report.status.is_inconclusive(),
        "lost capture must fail closed as Inconclusive: {:?}",
        report.status
    );
    assert_eq!(report.inconclusive_reason.as_deref(), Some("evidence lost"));
}

#[test]
fn archive_driver_reports_no_archive_for_non_explorer() {
    let _slot = common::run_slot();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"scripted","seed":1,"passive":true},"duration_s":0.2,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(game, &scenario).expect("archived run completes");
    assert!(
        report.archive.is_none(),
        "non-explorer run through the episode driver reports no archive"
    );
}

#[test]
fn eventually_satisfied_in_earlier_episode_is_not_a_deadline_miss() {
    let _slot = common::run_slot();
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let build = || {
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let mut app = game();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Name::new("Goal"), Transform::default()));
        })
        .add_systems(Update, move |mut q: Query<&mut Transform, With<Name>>| {
            for mut t in q.iter_mut() {
                // Only live episode 0 satisfies the deadline; replay and
                // later episodes start fresh with the predicate false.
                t.translation.x = if generation == 1 { 1.0 } else { 0.0 };
            }
        });
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"invariants":[{"name":"goal_reached","rule":"component_check","target_selector":{"with_component":{"name":"Name"}},"path":"translation.x","check":"gt","value":0.5,"eventually_s":2.0}]}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(archive.replays_landed >= 1, "replay happened: {archive:?}");
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "component_check" && v.target == "goal_reached"),
        "satisfaction in episode 0 must survive the fresh final App: {:?}",
        report.violations
    );
}

#[test]
fn entity_matched_only_in_earlier_episode_is_not_vacuous() {
    let _slot = common::run_slot();
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let build = || {
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let mut app = game();
        if generation == 1 {
            app.add_systems(Startup, |mut commands: Commands| {
                commands.spawn((Name::new("EpisodeZeroOnly"), Transform::default()));
            });
        }
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"invariants":[{"name":"ep0_entity","rule":"component_check","target_selector":{"with_component":{"name":"Name"}},"path":"translation.x","check":"gt","value":-1.0}]}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(
        archive.replays_attempted >= 1,
        "a replay episode ran, so the final episode is a fresh App: {archive:?}"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "ep0_entity"),
        "entity matched in episode 0 must not be called vacuous: {:?}",
        report.violations
    );
}

/// A different entity allocated at the same (index, generation) in a
/// later fresh App must never discharge an earlier episode's obligation.
#[test]
fn abandoned_replay_at_budget_end_still_audits_progress() {
    let _slot = common::run_slot();
    let build = || {
        let mut app = timeout_game();
        app.register_type::<crate::progress_liveness::Score>()
            .register_type::<Transform>()
            .init_resource::<crate::progress_liveness::Score>()
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn((Name::new("Churn"), Transform::default()));
            })
            .add_systems(Update, |mut q: Query<&mut Transform, With<Name>>| {
                for mut t in q.iter_mut() {
                    t.translation.x = if t.translation.x == 0.0 { 0.1 } else { 0.0 };
                }
            });
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyN"],"mouse_buttons":[]}},"duration_s":5.31,"tps":60,"liveness":{"progress":{"mode":"auto","markers":["Score"],"window_s":1.0,"sample_s":0.25,"require_surface":true}}}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(
        archive.replays_abandoned >= 1,
        "the unreproducible place must be abandoned at budget end: {archive:?}"
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "stalled_progress"),
        "abandoned final episode must still audit carried progress: {:?}",
        report.violations
    );
}

#[test]
fn earlier_episode_progress_stall_is_reported_from_merged_samples() {
    let _slot = common::run_slot();
    let build = || {
        let mut app = game();
        // A reflected progress marker that stays constant (no progress)
        // while a churning body keeps the world alive.
        app.register_type::<crate::progress_liveness::Score>()
            .register_type::<Transform>()
            .init_resource::<crate::progress_liveness::Score>()
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn((Name::new("Churn"), Transform::default()));
            })
            .add_systems(Update, |mut q: Query<&mut Transform, With<Name>>| {
                for mut t in q.iter_mut() {
                    t.translation.x = if t.translation.x == 0.0 { 0.1 } else { 0.0 };
                }
            });
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"liveness":{"progress":{"mode":"auto","markers":["Score"],"window_s":1.0,"sample_s":0.25,"require_surface":true}}}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(archive.replays_landed >= 1, "replay happened: {archive:?}");
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "stalled_progress"),
        "earlier-episode stalled windows must be audited over merged samples: {:?}",
        report.violations
    );
    assert!(
        report
            .progress_samples
            .windows(2)
            .all(|w| w[0].frame <= w[1].frame),
        "merged samples ordered"
    );
}

// --- Episode-boundary temporal machine regression --------------------------

#[derive(Resource, Default)]
struct T4FrameCount(u64);

/// An armed `response` from the discarded episode 0 must neither fire
/// nor be serviced in the fresh replay App.
#[test]
fn temporal_machines_reset_at_fresh_app_episode_boundary() {
    let _slot = common::run_slot();
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let build = || {
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let mut app = game();
        app.register_type::<crate::temporal_operators::T4Board>()
            .init_resource::<crate::temporal_operators::T4Board>()
            .init_resource::<T4FrameCount>()
            .add_systems(
                Update,
                move |mut board: ResMut<crate::temporal_operators::T4Board>,
                      mut frames: ResMut<T4FrameCount>| {
                    frames.0 += 1;
                    // Episode 0 holds the stays predicate (depth le 10),
                    // then arms the response late enough that its 2.5s
                    // window does not elapse before the live episode
                    // stalls. Fresh replay Apps re-seed the response
                    // machine below arm_above but far enough from the
                    // old armed value to look like a stale shortfall
                    // (2.5).
                    if generation == 1 {
                        board.depth = 10.0;
                        board.restarts = if frames.0 >= 100 { 4.0 } else { 1.0 };
                    } else {
                        board.depth = 50.0;
                        board.restarts = 2.5;
                    }
                },
            );
        app
    };
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"invariants":[
            {"name":"response_probe","rule":"response","resource":"T4Board","path":"restarts","arm_above":3.0,"drop":2.0,"window_s":2.5}
        ]}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(build, &scenario).expect("archived run completes");
    let archive = report.archive.expect("archive");
    assert!(
        archive.replays_attempted >= 1,
        "a replay episode must follow the stalled live episode: {archive:?}"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "response" && v.target == "response_probe"),
        "stale armed response from discarded ep0 must not fire in ep1: {:?}",
        report.violations
    );
}

#[derive(Resource, Default)]
struct UnreflectedSetting(u32);

fn setting_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.insert_resource(UnreflectedSetting(7))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            |keys: Res<ButtonInput<KeyCode>>, mut setting: ResMut<UnreflectedSetting>| {
                if keys.just_pressed(OPEN_KEY) && setting.0 != 8 {
                    setting.0 = 8;
                }
            },
        );
    app
}

#[test]
fn unreflected_resource_change_is_a_distinct_archived_place() {
    let _slot = common::run_slot();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyN"],"mouse_buttons":[]}},"duration_s":1.0,"tps":60}"#,
    )
    .unwrap();
    let report = run_scenario_with_archive(setting_game, &scenario).expect("run completes");
    let archive = report.archive.expect("explorer archive summary");
    assert!(
        archive.places_archived >= 2,
        "changing a plain non-Reflect resource must create a new place: {archive:?}"
    );
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum DelayedPhase {
    #[default]
    Menu,
    Arena,
    Dead,
}

#[derive(Resource, Default, Debug)]
struct DelayedFirstWrite(u32);

#[derive(Resource, Default, Debug)]
struct SecondWrite(u32);

#[allow(clippy::too_many_arguments)]
fn delayed_logic(
    keys: Res<ButtonInput<KeyCode>>,
    phase: Res<State<DelayedPhase>>,
    generation: Res<Generation>,
    mut frames: Local<u32>,
    mut next: ResMut<NextState<DelayedPhase>>,
    mut first: ResMut<DelayedFirstWrite>,
    mut second: ResMut<SecondWrite>,
    mut pending: Local<Option<u8>>,
) {
    if let Some(n) = *pending {
        if n == 0 {
            first.0 = 1;
            *pending = None;
        } else {
            *pending = Some(n - 1);
        }
    }
    match phase.get() {
        DelayedPhase::Menu => {
            *frames = 0;
            if keys.just_pressed(KeyCode::KeyA) {
                *pending = Some(2);
            }
            if keys.just_pressed(KeyCode::KeyN) {
                second.0 = 1;
                next.set(DelayedPhase::Arena);
            }
        }
        DelayedPhase::Arena => {
            *frames += 1;
            let ttl = if generation.0 <= 1 { 8 } else { 100 };
            if *frames >= ttl {
                next.set(DelayedPhase::Dead);
            }
        }
        DelayedPhase::Dead => {}
    }
}

fn delayed_window_game() -> App {
    static GENERATION: AtomicUsize = AtomicUsize::new(0);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<DelayedPhase>()
        .init_resource::<DelayedFirstWrite>()
        .init_resource::<SecondWrite>()
        .insert_resource(Generation(generation))
        .add_systems(Startup, setup)
        .add_systems(Update, delayed_logic)
        .add_systems(OnEnter(DelayedPhase::Menu), || {})
        .add_systems(OnEnter(DelayedPhase::Arena), || {})
        .add_systems(OnEnter(DelayedPhase::Dead), || {});
    app
}

#[test]
fn replay_waits_the_response_window_before_the_next_archived_action() {
    let _slot = common::run_slot();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyA","KeyN"],"mouse_buttons":[]}},"duration_s":10.0,"tps":60}"#,
    )
    .unwrap();
    let report =
        run_scenario_with_archive(delayed_window_game, &scenario).expect("archived run completes");
    let archive = report.archive.expect("explorer archive summary");
    assert!(
        archive.replays_landed >= 1,
        "replay must land after waiting out the first action's delayed-write window: {archive:?}"
    );
}

// ---------------------------------------------------------------------------
// Opt-in snapshot replay: verification failure at frame 0 must fall back to
// the promised input replay for the SAME target and continue the budget.
// ---------------------------------------------------------------------------

#[cfg(feature = "snapshot")]
mod snapshot_replay_fallback {
    use super::*;

    #[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
    enum SnapshotPhase {
        #[default]
        Menu,
        Level,
        Dead,
        Won,
    }

    #[derive(Resource, Reflect, Default, Debug)]
    #[reflect(Resource, no_auto_register)]
    struct SnapshotLevelFrames(u32);

    #[derive(Resource, Reflect, Debug)]
    #[reflect(Resource, no_auto_register)]
    struct SnapshotGeneration(usize);

    fn snapshot_open_level(
        keys: Res<ButtonInput<KeyCode>>,
        mut next: ResMut<NextState<SnapshotPhase>>,
    ) {
        if keys.just_pressed(OPEN_KEY) {
            next.set(SnapshotPhase::Level);
        }
    }

    fn snapshot_level_logic(
        keys: Res<ButtonInput<KeyCode>>,
        phase: Res<State<SnapshotPhase>>,
        generation: Res<SnapshotGeneration>,
        mut frames: ResMut<SnapshotLevelFrames>,
        mut next: ResMut<NextState<SnapshotPhase>>,
    ) {
        if *phase.get() != SnapshotPhase::Level {
            return;
        }
        frames.0 += 1;
        let ttl = if generation.0 <= 1 { 8 } else { 100 };
        if keys.just_pressed(WIN_KEY) {
            next.set(SnapshotPhase::Won);
        } else if frames.0 >= ttl {
            next.set(SnapshotPhase::Dead);
        }
    }

    fn snapshot_reset_level(mut frames: ResMut<SnapshotLevelFrames>) {
        frames.0 = 0;
    }

    fn snapshot_setup(mut commands: Commands) {
        commands.spawn(Camera2d);
    }

    fn snapshot_game() -> App {
        static GENERATION: AtomicUsize = AtomicUsize::new(0);
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        bevy_playtest::report::__internal::ensure_global_subscriber();
        let mut app = App::new();
        app.add_plugins(
            bevy::DefaultPlugins
                .build()
                .disable::<bevy_winit::WinitPlugin>(),
        );
        app.register_type::<SnapshotLevelFrames>()
            .register_type::<SnapshotGeneration>()
            .init_state::<SnapshotPhase>()
            .insert_resource(SnapshotLevelFrames(0))
            .insert_resource(SnapshotGeneration(generation))
            .add_systems(Startup, snapshot_setup)
            .add_systems(Update, (snapshot_open_level, snapshot_level_logic))
            .add_systems(OnEnter(SnapshotPhase::Menu), snapshot_reset_level)
            .add_systems(OnEnter(SnapshotPhase::Level), snapshot_reset_level)
            .add_systems(OnEnter(SnapshotPhase::Dead), snapshot_reset_level)
            .add_systems(OnEnter(SnapshotPhase::Won), || {});
        app
    }

    fn snapshot_explore_scenario() -> bevy_playtest::scenario::Scenario {
        serde_json::from_str(
            r#"{"bot":{"type":"explorer","seed":1,"raw_surface":{"keys":["KeyM","KeyN"],"mouse_buttons":[]}},"duration_s":12.0,"tps":60,"snapshot_replay":true}"#,
        )
        .unwrap()
    }

    #[test]
    fn snapshot_verification_failure_at_frame_zero_falls_back_to_input_replay() {
        let _slot = common::run_slot();
        let scenario = snapshot_explore_scenario();
        let report =
            run_scenario_with_archive(snapshot_game, &scenario).expect("archived run completes");
        let archive = report.archive.expect("explorer archive summary");
        assert!(
            archive.replays_snapshot_used == 0,
            "time-divergent fresh App must never be marked snapshot-used: {archive:?}"
        );
        assert!(
            archive.replays_snapshot_fallback >= 1,
            "the failed snapshot attempt must disclose an actual input-replay fallback: {archive:?}"
        );
        assert!(
            archive.replays_landed >= 1,
            "input replay for the same target must proceed after snapshot failure: {archive:?}"
        );
        assert_eq!(
            archive.replays_abandoned, 0,
            "the fallback input replay must land, not abandon: {archive:?}"
        );
        let trace = report.state_trace.expect("state trace");
        assert!(
            trace
                .schedules_run
                .iter()
                .any(|s| s.label == "OnEnter(Won)"),
            "exploration continued from the fallback replay and reached Won: {:?}",
            trace
                .schedules_run
                .iter()
                .map(|s| s.label.as_str())
                .collect::<Vec<_>>()
        );
    }
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum TimedPhase {
    #[default]
    Menu,
    Timed,
}

#[derive(Resource, Default, Debug)]
struct TimedFrames(u32);

/// The Menu leaves for Timed on a timer; KeyA does nothing. The key
/// press lands inside the timer's transition window, so without
/// confirmation the reaction detector would credit KeyA.
fn timed_transition_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<TimedPhase>()
        .init_resource::<TimedFrames>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            |mut frames: ResMut<TimedFrames>,
             phase: Res<State<TimedPhase>>,
             mut next: ResMut<NextState<TimedPhase>>| {
                if *phase.get() == TimedPhase::Menu {
                    frames.0 += 1;
                    if frames.0 == 20 {
                        next.set(TimedPhase::Timed);
                    }
                }
            },
        )
        .add_systems(OnEnter(TimedPhase::Menu), || {})
        .add_systems(OnEnter(TimedPhase::Timed), || {});
    app
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum NeededKeyPhase {
    #[default]
    Menu,
    Level,
}

/// Only KeyN leaves Menu: the reaction is genuinely the key's.
fn needed_key_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<NeededKeyPhase>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            |keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<NeededKeyPhase>>| {
                if keys.just_pressed(OPEN_KEY) {
                    next.set(NeededKeyPhase::Level);
                }
            },
        )
        .add_systems(OnEnter(NeededKeyPhase::Menu), || {})
        .add_systems(OnEnter(NeededKeyPhase::Level), || {});
    app
}

fn key_scenario(keys: &[&str]) -> bevy_playtest::scenario::Scenario {
    let keys: Vec<String> = keys.iter().map(|k| format!("\"{k}\"")).collect();
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"explorer","seed":1,"raw_surface":{{"keys":[{}],"mouse_buttons":[]}}}},"duration_s":2.0,"tps":60}}"#,
        keys.join(",")
    ))
    .unwrap()
}

/// A timed Menu transition that coincides with the KeyA press must not
/// keep key credit: replaying the prefix without KeyA reaches the same
/// Timed place.
#[test]
fn timed_transition_does_not_credit_the_key_after_replay_confirmation() {
    let _slot = common::run_slot();
    let scenario = key_scenario(&["KeyA"]);
    // Non-vacuous: without replay confirmation the same fixtures credits
    // KeyA (the timed transition lands inside its reaction window).
    let mut app = timed_transition_game();
    let unchecked = run_scenario(&mut app, &scenario).expect("run completes");
    let unchecked_coverage = unchecked.coverage.expect("explorer coverage");
    assert!(
        unchecked_coverage.candidates_reacted >= 1,
        "pre-confirm run must credit KeyA before replay proves otherwise: {unchecked_coverage:?}"
    );
    let report = run_scenario_with_archive(timed_transition_game, &scenario)
        .expect("archived run completes");
    let coverage = report.coverage.expect("explorer coverage");
    assert!(
        coverage.key_reactions_rejected >= 1,
        "the timed transition claim must be rejected by replay: {coverage:?}"
    );
    assert_eq!(
        coverage.candidates_reacted, 0,
        "the rejected claim removes KeyA credit: {coverage:?}"
    );
    for row in &coverage.by_evidence {
        assert_eq!(row.reacted, 0, "no tier credits a reacted key: {row:?}");
    }
}

/// A key that is genuinely needed stays credited: the same replay
/// without KeyN never reaches Level.
#[test]
fn key_needed_for_a_transition_keeps_its_credit() {
    let _slot = common::run_slot();
    let scenario = key_scenario(&["KeyN"]);
    let report =
        run_scenario_with_archive(needed_key_game, &scenario).expect("archived run completes");
    let coverage = report.coverage.expect("explorer coverage");
    assert!(
        coverage.candidates_reacted >= 1,
        "KeyN is necessary and stays credited: {coverage:?}"
    );
    assert!(
        coverage.key_reactions_confirmed >= 1,
        "the necessary key claim is confirmed by replay: {coverage:?}"
    );
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
enum ReuseKeyPhase {
    #[default]
    Menu,
    Timed,
    Done,
}

#[derive(Resource, Default, Debug)]
struct ReuseKeyFrames(u32);

/// The same KeyA has a timed-transition reaction at Menu (rejected) and
/// a genuine reaction later at Timed (confirmed): rejecting the first
/// claim must not erase the key's confirmed credit.
fn reuse_key_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    );
    app.init_state::<ReuseKeyPhase>()
        .init_resource::<ReuseKeyFrames>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            |keys: Res<ButtonInput<KeyCode>>,
             phase: Res<State<ReuseKeyPhase>>,
             mut frames: ResMut<ReuseKeyFrames>,
             mut next: ResMut<NextState<ReuseKeyPhase>>| {
                match phase.get() {
                    ReuseKeyPhase::Menu => {
                        frames.0 += 1;
                        if frames.0 == 20 {
                            next.set(ReuseKeyPhase::Timed);
                        }
                    }
                    ReuseKeyPhase::Timed => {
                        if keys.just_pressed(KeyCode::KeyA) {
                            next.set(ReuseKeyPhase::Done);
                        }
                    }
                    ReuseKeyPhase::Done => {}
                }
            },
        )
        .add_systems(OnEnter(ReuseKeyPhase::Menu), || {})
        .add_systems(OnEnter(ReuseKeyPhase::Timed), || {})
        .add_systems(OnEnter(ReuseKeyPhase::Done), || {});
    app
}

#[test]
fn rejected_timed_claim_does_not_erase_a_later_confirmed_reaction_of_the_same_key() {
    let _slot = common::run_slot();
    let mut scenario = key_scenario(&["KeyA"]);
    scenario.duration_s = 5.0;
    let report =
        run_scenario_with_archive(reuse_key_game, &scenario).expect("archived run completes");
    let coverage = report.coverage.expect("explorer coverage");
    assert!(
        coverage.key_reactions_rejected >= 1,
        "the Menu timed claim is rejected: {coverage:?}"
    );
    assert!(
        coverage.key_reactions_confirmed >= 1,
        "the later Timed reaction is confirmed: {coverage:?}"
    );
    assert!(
        coverage.candidates_reacted >= 1,
        "KeyA keeps credit because a genuine reaction exists: {coverage:?}"
    );
}

#[derive(Resource, Default, Debug)]
struct CrashFrames(u32);

/// The final episode panics after the explorer has emitted an action:
/// its per-frame partial coverage must survive the crash, not be
/// overwritten by a previous episode's stale coverage inputs.
fn crashing_final_episode_game() -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>(),
    )
    .init_resource::<CrashFrames>()
    .add_systems(Startup, setup)
    .add_systems(Update, |mut frames: ResMut<CrashFrames>| {
        frames.0 += 1;
        if frames.0 == 20 {
            panic!("boom");
        }
    });
    app
}

#[test]
fn crashed_final_episode_keeps_its_partial_coverage() {
    let _slot = common::run_slot();
    let scenario = key_scenario(&["KeyA"]);
    let report = run_scenario_with_archive(crashing_final_episode_game, &scenario)
        .expect("archived run completes");
    assert!(report.metrics.crash_detected, "the final episode crashed");
    let coverage = report.coverage.expect("partial coverage survives crash");
    assert!(
        coverage.candidates_seen >= 1 && coverage.candidates_tried >= 1,
        "the crashed episode's partial coverage is kept: {coverage:?}"
    );
}
