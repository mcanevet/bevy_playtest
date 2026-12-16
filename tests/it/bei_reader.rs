//! BEI declared-tier LIVE wire twins (T-BEI-5): real
//! bevy_enhanced_input 0.27 registrations under a full
//! `run_scenario`, proving the declared surface reaches the explorer
//! bot's key tier THROUGH the driver — the unit twins in
//! `src/discovery/bei.rs` pin the pure helpers; these pin the
//! WIRING (resource bridge, capture-on-first-BEI-state-frame,
//! precedence vs authored surfaces).
//!
//! Companion fixture twins (`known_answer/tests/bei_reflection_
//! contracts.rs`) pin the reader's reflected contract against the
//! real crate; these run the driver loop, which the fixture twins
//! cannot.

use crate::common;
use bevy::prelude::*;
use bevy_app::App;
use bevy_enhanced_input::prelude::*;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;

#[derive(Component, Default, Clone)]
struct Player;

#[derive(Component, Default, Clone)]
struct TestContext;

#[derive(InputAction)]
#[action_output(bool)]
struct TestFire;

#[derive(InputAction)]
#[action_output(bool)]
struct TestMove;

fn bei_app_with_bsn(with_bsn: bool) -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    // BSN spawning requires the asset/scene stack; BEI's PreUpdate
    // evaluation and the driver's KeyboardInput message injections
    // need the full InputPlugin (the fixture twin's plugin set).
    app.add_plugins(MinimalPlugins);
    app.add_plugins(bevy::asset::AssetPlugin::default());
    app.add_plugins(bevy::scene::ScenePlugin);
    app.add_plugins(bevy::input::InputPlugin);
    app.add_plugins(EnhancedInputPlugin);
    app.add_input_context::<TestContext>().finish();
    if with_bsn {
        // Real BSN: Fire on KeyJ, Move on KeyK — both key-eligible.
        // (Chord-class modded bindings and ineligible kinds — wheel,
        // gamepad, AnyKey — are pinned by the unit twins in
        // `src/discovery/bei.rs::tests`; BSN's grammar takes bare
        // constructor entries, so the live wire pins the seeding of
        // eligible rows only.)
        app.world_mut()
            .spawn_scene(bsn! {
                Player
                TestContext
                Actions<TestContext> [
                    Action::<TestFire>::new()
                    Bindings [
                        Binding(KeyCode::KeyJ)
                    ]
                    --
                    Action::<TestMove>::new()
                    Bindings [
                        Binding(KeyCode::KeyK)
                    ]
                ]
            })
            .unwrap();
    }
    app
}

fn bei_app() -> App {
    bei_app_with_bsn(true)
}

fn explorer_scenario(seed: u64) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"explorer","seed":{seed}}},"duration_s":1.0,"tps":60}}"#
    ))
    .expect("scenario parses")
}

/// The action-log key names of an explorer run (the scheduler emits no
/// `choices`, so the ActionQueue log is the record).
fn key_draw_labels(report: &bevy_playtest::state::PlaytestReport) -> Vec<&str> {
    report
        .action_log
        .iter()
        .filter(|a| a.action == "key_press")
        .filter_map(|a| a.details.as_deref())
        .filter_map(|d| d.split_whitespace().next())
        .collect()
}

/// T-BEI-5: with a BEI surface present and NO authored raw_surface,
/// the declared key-eligible bindings (KeyJ, KeyK) JOIN the draw
/// pool — they are in NEITHER the backbone (WASD + arrows) NOR the
/// explorer's built-in probe priors, so a draw of either key is
/// reachable ONLY through the declared-surface seeding. The
/// negative is pinned by the control test below: without the BSN,
/// the same seed never draws them. Backbone keys (KeyW etc.) may
/// still be drawn as PROBE PRIORS — the explorer layers them over
/// every surface (memo §3.4 seeds the pool, it does not amputate
/// the explorer's own prior) — so absence-of-backbone is NOT the
/// pin; presence-of-declared is.
#[test]
fn bei_surface_seeds_the_chaos_pool_over_the_backbone() {
    let _slot = common::run_slot();
    let mut app = bei_app();
    let report = run_scenario(&mut app, &explorer_scenario(42)).expect("run completes");
    crate::golden::check(
        "bei_reader__bei_surface_seeds_the_chaos_pool_over_the_backbone",
        &report,
    );

    let declared: Vec<bevy_playtest::discovery::bei::BeiDeclaration> = report.bei_declared.clone();
    assert!(
        !declared.is_empty(),
        "the BEI plant must declare rows the reader captures"
    );
    let pool: std::collections::BTreeSet<String> =
        bevy_playtest::discovery::bei::declared_key_pool(&declared)
            .into_iter()
            .collect();
    assert_eq!(
        pool,
        ["KeyJ".to_string(), "KeyK".to_string()]
            .into_iter()
            .collect(),
        "pool: key-eligible bare bindings only"
    );

    let key_labels = key_draw_labels(&report);
    assert!(
        key_labels.iter().any(|l| *l == "KeyJ" || *l == "KeyK"),
        "a declared binding must be drawn within a 1s explorer run \
         (declared keys are reachable only via the declared-surface \
         seeding; got key draws: {key_labels:?})"
    );
    // The other declared key is exercised as a combo base or draw
    // within the same run at latest by the sister seeds; this twin
    // pins REACHABILITY, not frequency.
    let _ = key_labels;
}

fn bei_app_without_bsn() -> App {
    bei_app_with_bsn(false)
}

/// T-BEI-5 control: without the BSN, the same seed never draws the
/// would-be declared keys — proving the draws above came from the
/// seeding, not from any built-in prior.
#[test]
fn without_bei_the_same_seed_never_draws_the_declared_keys() {
    let _slot = common::run_slot();
    let mut app = bei_app_without_bsn();
    let report = run_scenario(&mut app, &explorer_scenario(42)).expect("run completes");
    let drew_declared: Vec<&str> = key_draw_labels(&report)
        .into_iter()
        .filter(|l| *l == "KeyJ" || *l == "KeyK")
        .collect();
    assert!(
        drew_declared.is_empty(),
        "without a declared surface KeyJ/KeyK are unreachable: got {drew_declared:?}"
    );
}

/// T-BEI-3 fires-side LIVE arm: a real BSN action severed by a
/// REAL `ActionMock { state: None, enabled, Manual }` must produce
/// the `DeclaredButDead` alarm with `mocked=true` in the report —
/// the end-to-end seam through the reflected read of ActionMock in
/// `tap_manager_pipeline` (the unit twin pins `reconcile`'s
/// handling of synthetic stats; THIS pins the reflective read of
/// the live struct: Struct with fields state/value/span/enabled).
/// The press is scripted (`synthetic_keyboard`, deterministic):
/// the bot presses KeyJ exactly once, the mocked action can never
/// report Fired (mock.rs: bindings are ignored while mocked, the
/// action reports the MOCKED state — None), so every clause of the
/// six-clause conjunction holds except firing.
#[test]
fn live_sever_via_action_mock_yields_declared_but_dead_mocked() {
    let _slot = common::run_slot();
    let mut app = bei_app();
    // Sever TestFire with a real ActionMock (Manual span so the
    // sever never expires mid-run — mock.rs semantics).
    let mut q = app
        .world_mut()
        .query_filtered::<Entity, With<Action<TestFire>>>();
    let action_entity = q
        .single(app.world())
        .expect("exactly one TestFire action entity");
    app.world_mut()
        .entity_mut(action_entity)
        .insert(ActionMock {
            state: TriggerState::None,
            value: false.into(),
            span: MockSpan::Manual,
            enabled: true,
        });
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","seed":42,
            "key_presses":[{"frame":6,"key":"KeyJ","hold_frames":2}]},
           "duration_s":1.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let findings = report
        .bei_findings
        .as_ref()
        .expect("bei-reader findings ride the report under the feature");
    let mut alarms = findings
        .iter()
        .filter_map(|f| match f {
            bevy_playtest::discovery::bei::BeiFinding::DeclaredButDead {
                action,
                key,
                mocked,
                ..
            } => Some((action.as_str(), key.as_str(), *mocked)),
            _ => None,
        })
        .collect::<Vec<_>>();
    alarms.sort();
    assert_eq!(alarms.len(), 1, "exactly one alarm; got {alarms:?}");
    let (action, key, mocked) = alarms[0];
    assert!(
        action.ends_with("TestFire") && key == "KeyJ",
        "the mocked-severed pressed binding alarms; got {alarms:?}"
    );
    assert!(
        mocked,
        "the alarm annotates the observed live ActionMock (mocked=true)"
    );
}

/// T-BEI-5 precedence: an AUTHORED raw_surface stays authoritative —
/// the declared pool must NOT leak into the draws (memo §3.4). KeyJ
/// and KeyK are declared by the BSN but NOT in the authored surface,
/// so drawing either would prove the declared pool overrode the
/// author. (Backbone/prior keys may still be drawn as probe
/// priors — that is the explorer's own layer, not the declared
/// tier.)
#[test]
fn authored_surface_beats_the_bei_declared_pool() {
    let _slot = common::run_slot();
    let mut app = bei_app();
    let scenario: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42,
            "raw_surface":{"keys":["KeyZ"],"mouse_buttons":[]}},
           "duration_s":1.0,"tps":60}"#,
    )
    .expect("scenario parses");
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let key_labels = key_draw_labels(&report);
    assert!(
        key_labels.contains(&"KeyZ"),
        "the authored key surface must produce draws; got {key_labels:?}"
    );
    let leaked: Vec<&str> = key_labels
        .into_iter()
        .filter(|l| *l == "KeyJ" || *l == "KeyK")
        .collect();
    assert!(
        leaked.is_empty(),
        "authored surface KeyZ must win over the declared pool; \
         declared-only keys leaked into draws: {leaked:?}"
    );
}
