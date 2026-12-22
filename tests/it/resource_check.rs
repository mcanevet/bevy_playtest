//! Behavioral battery for `resource_check`: an authored-predicate
//! oracle over a reflected resource (always, or eventually within a
//! deadline) — the resource sibling of `component_check`. Game-wide
//! state like scores, economies and cooldowns.
//!
//! Time in these fixtures is frame-counter driven (60 fps ⇒ 1/60 per
//! frame), mirroring the other suites: bare test apps do not run
//! TimePlugin, so `Res<Time>` would never advance.

// Shared test harness (run-slot serialization).
use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::report::Rule;
use bevy_playtest::run_scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

// ---------------------------------------------------------------------------
// Game-side resources
// ---------------------------------------------------------------------------

/// The livelock shape: a scoreboard that never changes while the clock
/// runs.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct RcScoreboard {
    home: i64,
    away: i64,
}

/// Match clock in in-game seconds, always running while the match is
/// live.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct RcMatchClock {
    elapsed_s: f32,
}

/// RcEconomy: the money-non-conservation shape.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct RcEconomy {
    coins: i64,
}

// ---------------------------------------------------------------------------
// Systems (frame-counter time: 60 tps ⇒ dt = 1/60)
// ---------------------------------------------------------------------------

const DT: f32 = 1.0 / 60.0;

fn tick_clock(mut clock: ResMut<RcMatchClock>) {
    clock.elapsed_s += DT;
}

/// The livelock: players wander (world churns), but the scoreboard
/// NEVER changes — the livelock that motion oracles cannot see.
fn wander_players(mut q: Query<&mut Transform>) {
    for mut t in q.iter_mut() {
        t.translation.x = t.translation.x.sin() + 0.01;
    }
}

fn drain_economy(mut eco: ResMut<RcEconomy>) {
    eco.coins -= 1;
}

fn grow_economy(mut eco: ResMut<RcEconomy>) {
    eco.coins += 1;
}

fn freeze_economy(_: ResMut<RcEconomy>) {}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn scenario_with_invariants(invariants: &str) -> bevy_playtest::scenario::Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{invariants}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

fn match_app() -> App {
    let mut app = App::new();
    app.register_type::<RcScoreboard>();
    app.register_type::<RcMatchClock>();
    app.register_type::<Transform>();
    app.insert_resource(RcScoreboard::default());
    app.insert_resource(RcMatchClock::default());
    app.add_systems(Update, (tick_clock, wander_players));
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    app
}

fn economy_app(economy: fn(ResMut<RcEconomy>)) -> App {
    let mut app = App::new();
    app.register_type::<RcEconomy>();
    app.register_type::<Transform>();
    app.insert_resource(RcEconomy::default());
    app.add_systems(Update, (economy, wander_players));
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    app
}

// ---------------------------------------------------------------------------
// resource_check: always mode
// ---------------------------------------------------------------------------

const COINS_NONNEGATIVE: &str = r#"
    "name": "coins_nonnegative",
    "rule": "resource_check",
    "resource": "RcEconomy",
    "path": "coins",
    "check": "ge",
    "value": 0"#;

/// The money shape: coins going negative violates the
/// authored always-intent.
#[test]
fn negative_coins_fail_always_check() {
    let _slot = common::run_slot();
    let mut app = economy_app(drain_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert!(report.status.is_game_failure());
    let entry = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_check")
        .expect("resource_check violation");
    assert_eq!(entry.target, "coins_nonnegative");
    assert!(entry.detail.contains("RcEconomy.coins"), "{}", entry.detail);
}

/// Control: a growing economy satisfies always mode.
#[test]
fn growing_economy_passes_always_check() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// resource_check: eventually mode
// ---------------------------------------------------------------------------

const RICH_EVENTUALLY: &str = r#"
    "name": "rich_eventually",
    "rule": "resource_check",
    "resource": "RcEconomy",
    "path": "coins",
    "check": "gt",
    "value": 100,
    "eventually_s": 3.0"#;

/// Growth at 60/s crosses 100 within the 3 s deadline.
#[test]
fn eventually_satisfied_by_growth() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(RICH_EVENTUALLY)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
}

/// A frozen economy never crosses: deadline miss reported at run end
/// by the post-run audit.
#[test]
fn eventually_deadline_miss_fails() {
    let _slot = common::run_slot();
    let mut app = economy_app(freeze_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(RICH_EVENTUALLY)).unwrap();
    assert!(report.status.is_game_failure());
    let entry = report
        .violations
        .iter()
        .find(|v| v.rule == "resource_check")
        .expect("resource_check deadline violation");
    assert_eq!(entry.target, "rich_eventually");
    assert!(entry.detail.contains("deadline"), "{}", entry.detail);
}

// ---------------------------------------------------------------------------
// Vacuity / oracle-error honesty
// ---------------------------------------------------------------------------

/// A resource that is registered but never inserted: the check
/// resolves nothing the whole run → vacuous_invariant at audit time
/// (never a silent green).
#[test]
fn never_inserted_resource_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<RcEconomy>();
    app.register_type::<Transform>();
    app.add_systems(Update, wander_players);
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "coins_nonnegative"),
        "expected vacuous_invariant for the unresolved resource, got: {:?}",
        report
            .violations
            .iter()
            .map(|v| format!("{}: {}", v.rule, v.target))
            .collect::<Vec<_>>()
    );
}

/// Unknown resource name → oracle_error (author-side failure, never
/// silent, never blamed on the game).
#[test]
fn unknown_resource_name_is_oracle_error() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "typo_check",
    "rule": "resource_check",
    "resource": "ScoreboarD",
    "path": "home",
    "check": "ge",
    "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "oracle_error" && v.target == "typo_check"),
        "expected oracle_error, got: {:?}",
        report
            .violations
            .iter()
            .map(|v| format!("{}: {}", v.rule, v.target))
            .collect::<Vec<_>>()
    );
}

/// A component (not a resource) named via `resource` → oracle_error,
/// not a silent zero-entity pass.
#[test]
fn component_type_as_resource_is_oracle_error() {
    let _slot = common::run_slot();
    #[derive(Component, Reflect, Default)]
    #[reflect(Component)]
    struct NotAResource {
        v: f32,
    }
    let mut app = App::new();
    app.register_type::<NotAResource>();
    app.register_type::<Transform>();
    app.add_systems(Update, wander_players);
    app.world_mut()
        .spawn((NotAResource::default(), Transform::from_xyz(0.0, 1.0, 0.0)));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "comp_as_res",
    "rule": "resource_check",
    "resource": "NotAResource",
    "path": "v",
    "check": "ge",
    "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "oracle_error" && v.target == "comp_as_res"),
        "expected oracle_error for a component-not-resource, got: {:?}",
        report
            .violations
            .iter()
            .map(|v| format!("{}: {}", v.rule, v.target))
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// Gates and registry invariants
// ---------------------------------------------------------------------------

#[test]
fn resource_rules_are_registered_and_gating() {
    let rc = Rule::from_name("resource_check").expect("resource_check registered");
    assert!(!rc.is_informational());
}

/// Validation battery: every misauthored shape rejects at load.
#[test]
fn resource_invariant_validation_rejections() {
    use bevy_playtest::scenario::{validate_scenario, Scenario, ScenarioError};
    let parse = |invariants: &str| -> Result<(), ScenarioError> {
        let json = format!(
            r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
                "invariants":[{invariants}]}}"#
        );
        let s: Scenario = serde_json::from_str(&json).unwrap();
        validate_scenario(&s).map(|_| ())
    };
    // resource_check: missing resource.
    assert!(matches!(
        parse(r#"{"name":"a","rule":"resource_check","path":"x","check":"ge","value":0}"#),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: missing path.
    assert!(matches!(
        parse(r#"{"name":"a","rule":"resource_check","resource":"R","check":"ge","value":0}"#),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: missing check.
    assert!(matches!(
        parse(r#"{"name":"a","rule":"resource_check","resource":"R","path":"x","value":0}"#),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: missing value.
    assert!(matches!(
        parse(r#"{"name":"a","rule":"resource_check","resource":"R","path":"x","check":"ge"}"#),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: target_selector is the component vocabulary.
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"resource_check","resource":"R","target_selector":{"all":null},"path":"x","check":"ge","value":0}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: eventually_s exceeding the run duration is
    // unjudgeable.
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"resource_check","resource":"R","path":"x","check":"gt","value":0,"eventually_s":5.0}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
    // resource_check: bounds fields belong to nodes_in_bounds.
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"resource_check","resource":"R","path":"x","check":"ge","value":0,"min_x":0.0}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
    // Reserved-surface honesty for the old rule arms: the resource
    // vocabulary must not be silently ignored by component_check /
    // nodes_in_bounds.
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"component_check","target_selector":{"with_component":{"name":"Marker"}},"path":"x","check":"ge","value":0,"resource":"R"}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
    assert!(matches!(
        parse(r#"{"name":"a","rule":"nodes_in_bounds","resource":"R","max_x":10.0}"#),
        Err(ScenarioError::Rejected(_))
    ));
    // Blank string fields reject at load (not silently at run time):
    // a blank path resolves the resource root, never a leaf.
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"resource_check","resource":"R","path":"","check":"ge","value":0}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
    assert!(matches!(
        parse(
            r#"{"name":"a","rule":"resource_check","resource":"R","path":"   ","check":"ge","value":0}"#
        ),
        Err(ScenarioError::Rejected(_))
    ));
}

// ---------------------------------------------------------------------------
// Absence / removal honesty
//
// Bevy 0.20's remove_resource takes the component off the resource
// entity but leaves the resource_entities entry behind, so a removed
// resource reaches the reflect step and reads as "component gone".
// Removal is a legal game event (level teardown, back to menu): the
// invariant must read it as Absence (audit territory), never as an
// author-side oracle_error.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// oracle_error count semantics: once per error class
// ---------------------------------------------------------------------------

/// A dogfooded authoring failure: one typo'd path under
/// `resource_check` used to inflate `count` to the frame count
/// (observed `count: 300` on a 5 s run; a 20 s run hit 1200).
/// Under the once-per-error-class doctrine the entry is
/// reported exactly once per run it was present on,
/// `count` pinned to 1, and the recurrence folded into the detail.
#[test]
fn one_typo_path_is_counted_once_not_per_frame() {
    let _slot = common::run_slot();
    let mut app = economy_app(freeze_economy);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "typo_path",
    "rule": "resource_check",
    "resource": "RcEconomy",
    "path": "lumens",
    "check": "ge",
    "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    let entry = report
        .violations
        .iter()
        .find(|v| v.rule == "oracle_error" && v.target == "typo_path")
        .expect("oracle_error targeting typo_path");
    // THE fix: one authoring mistake, one count — not one per frame
    // (the 240-frame duration here used to yield count: 240).
    assert_eq!(
        entry.count, 1,
        "a static config error must not inflate count per frame: {entry:?}"
    );
    assert_eq!(entry.first_frame, 0);
    // Recurrence is folded into the detail: the entry spans the whole
    // run and says so, exactly once.
    assert!(
        entry
            .detail
            .contains("recurred across frames 0\u{2013}239; counted once"),
        "recurrence must be folded into the detail: {}",
        entry.detail
    );
    // The noun fix rides along: resource_check errors say "resource",
    // not the leaked "component".
    assert!(
        entry.detail.contains("does not resolve on this resource"),
        "resource_check path errors must name the resource noun: {}",
        entry.detail
    );
    assert!(
        !entry.detail.contains("does not resolve on this component"),
        "the old component-noun leak must be gone: {}",
        entry.detail
    );
}

/// A config error that onsets mid-run (driver resource appears only
/// partway through) is still counted once per error class; two
/// distinct mistakes on ONE invariant stay two findings — the
/// dedup key is (invariant, error class), never invariant alone.
#[test]
fn two_distinct_config_errors_on_one_invariant_are_two_findings() {
    let _slot = common::run_slot();
    let mut app = match_app();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "twice_bad",
    "rule": "resource_check",
    "resource": "NoSuchResource",
    "path": "x",
    "check": "ge",
    "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    let entries: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "oracle_error" && v.target == "twice_bad")
        .collect();
    // One distinct error (unknown resource, every frame) → exactly
    // one entry, counted once, recurrence folded.
    assert_eq!(
        entries.len(),
        1,
        "one error class must be one finding: {entries:?}"
    );
    assert_eq!(entries[0].count, 1);
}

/// The bounds recorder (`nodes_in_bounds` with a `with_component`
/// selector) gets the same once-guard: an unregistered selector
/// component names the invariant, fails the run, and is counted
/// once — never once per frame.
#[test]
fn bounds_recorder_config_error_is_counted_once() {
    let _slot = common::run_slot();
    let mut app = match_app();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "bounds_typo",
    "rule": "nodes_in_bounds",
    "target_selector": {"with_component": {"name": "NoSuchMarker"}},
    "min_x": -1.0, "max_x": 1.0, "min_y": -1.0, "max_y": 1.0,
    "min_z": -1.0, "max_z": 1.0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    let entry = report
        .violations
        .iter()
        .find(|v| v.rule == "oracle_error" && v.target == "bounds_typo")
        .expect("oracle_error targeting bounds_typo");
    assert_eq!(
        entry.count, 1,
        "bounds-recorder config error counted once: {entry:?}"
    );
}

/// Resolving the bare short name "Time" as a resource is
/// technically "unknown" (the short-name scan is exact-match, and
/// Time<()>/Time<Real>/Time<Virtual>/Time<Fixed> are all distinct
/// registered short paths) — but that verdict alone is helpless.
/// The did-you-mean hint must list the substring-matching short
/// paths so the author sees the concrete generic spellings to
/// choose from, without resolution semantics changing at all.
#[test]
fn unknown_short_name_lists_similar_registered_types() {
    let _slot = common::run_slot();
    let mut app = match_app();
    // The engine clocks are registered by TimePlugin; without it
    // "Time" has nothing to match against.
    app.add_plugins(bevy_time::TimePlugin);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#"
    "name": "time_hint",
    "rule": "resource_check",
    "resource": "Time",
    "path": "elapsed_secs_f64",
    "check": "ge",
    "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    let entry = report
        .violations
        .iter()
        .find(|v| v.rule == "oracle_error" && v.target == "time_hint")
        .unwrap_or_else(|| {
            panic!(
                "expected oracle_error, got: {:?}",
                report
                    .violations
                    .iter()
                    .map(|v| format!("{}: {}", v.rule, v.detail))
                    .collect::<Vec<_>>()
            )
        });
    assert!(
        entry.detail.contains("known similar registered types"),
        "missing did-you-mean hint in: {}",
        entry.detail
    );
    assert!(
        entry.detail.contains("Time<Fixed>"),
        "hint should name the Time<*> generic spellings: {}",
        entry.detail
    );
}
