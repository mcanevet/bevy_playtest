//! Engine clock driver coverage: the registered `bevy_time` paths
//! documented in the scenario-schema reference ("Engine clock
//! drivers") spell definition modules, not the crate-root
//! re-exports, and the reference's cookbook table leans on them. These
//! fixtures prove each documented row resolves in a real registry as
//! authored `resource_check` leaves.
//!
//! The apps here run `TimePlugin` on a bare `App` (not the bare apps
//! of the sibling suites — `time_system` lives in `First` and the
//! fixed loop in `Main`, and both need the plugin's scheduling).
//! `run_scenario` installs its
//! `TimeUpdateStrategy::ManualDuration(1/tps)` update strategy, so
//! Real and Virtual advance deterministically by 1/60 s per update.

// Shared test harness (run-slot serialization).
use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_time::TimePlugin;
use bevy_transform::prelude::Transform;

/// Same shape as the sibling suites: a scoreboard that never changes
/// while the engine clock runs.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub(crate) struct EcScoreboard {
    pub(crate) home: i64,
}

/// Keep the motion oracles honest: the world churns (the point of the
/// rate-form oracle is that churn alone must not read as healthy).
fn wander_players(mut q: Query<&mut Transform>) {
    for mut t in q.iter_mut() {
        t.translation.x = t.translation.x.sin() + 0.01;
    }
}

fn engine_clock_app() -> App {
    let mut app = App::new();
    // A bare App already runs the Main schedule skeleton (the
    // sibling suites' Update systems run without plugins), so
    // TimePlugin alone is enough: it inserts + registers the three
    // engine clocks and schedules `time_system` in First and the
    // fixed loop in Main. The re-export spellings
    // (`bevy_time::Time<...>`) never register — the registry keys
    // are the definition-module paths.
    app.add_plugins(TimePlugin);
    app.register_type::<EcScoreboard>();
    app.register_type::<Transform>();
    app.insert_resource(EcScoreboard::default());
    app.add_systems(Update, wander_players);
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    app
}

const REAL_PATH: &str = "bevy_time::time::Time<bevy_time::real::Real>";
const FIXED_PATH: &str = "bevy_time::time::Time<bevy_time::fixed::Fixed>";

/// The other two documented rows (Real, Fixed) must resolve and read
/// as authored `resource_check` leaves — an unknown path would come
/// back as `oracle_error` and fail the run instead of passing it.
#[test]
fn real_and_fixed_clocks_resolve_as_authored_leaves() {
    let _slot = common::run_slot();
    let mut app = engine_clock_app();
    let json = serde_json::json!({
        "bot": { "type": "explorer", "seed": 42 },
        "duration_s": 4.0,
        "tps": 60,
        "invariants": [
            {
                "name": "real_elapsed_nonneg",
                "rule": "resource_check",
                "resource": REAL_PATH,
                "path": "elapsed_secs_f64",
                "check": "ge",
                "value": 0.0
            },
            {
                "name": "fixed_elapsed_nonneg",
                "rule": "resource_check",
                "resource": FIXED_PATH,
                "path": "elapsed_secs_f64",
                "check": "ge",
                "value": 0.0
            }
        ]
    });
    let scenario: Scenario = serde_json::from_value(json).unwrap();
    let report = run_scenario(&mut app, &scenario).unwrap();
    let details: Vec<String> = report.violations.iter().map(|v| v.detail.clone()).collect();
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "both engine-clock leaves must resolve and hold: {details:?}"
    );
}
