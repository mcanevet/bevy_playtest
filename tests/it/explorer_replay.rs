//! Explorer v2 replay: when live exploration stalls, an under-explored
//! archived place is replayed in a fresh App and exploration continues
//! from there.

#![cfg(feature = "takeover")]

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use bevy_playtest::driver::{run_scenario, run_scenario_with_archive};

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
    let scenario: bevy_playtest::scenario::Scenario =
        serde_json::from_str(r#"{"bot":{"type":"chaos","seed":1},"duration_s":0.2,"tps":60}"#)
            .unwrap();
    let mut app = game();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        report.archive.is_none(),
        "non-explorer runs carry no archive summary"
    );
}
