//! BEI declared-tier LIVE wire twins (T-BEI-5): real
//! bevy_enhanced_input 0.27 registrations under a full
//! `run_scenario`, proving the declared surface reaches the chaos
//! bot's draw pool THROUGH the driver — the unit twins in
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

fn chaos_scenario(seed: u64) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"chaos","seed":{seed},"explore":true}},"duration_s":1.0,"tps":60}}"#
    ))
    .expect("scenario parses")
}

fn key_draw_labels(report: &bevy_playtest::state::PlaytestReport) -> Vec<&str> {
    report
        .choices
        .iter()
        .filter(|c| c.kind == bevy_playtest::choice::ChoiceKind::Key)
        .filter_map(|c| c.label.as_deref())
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
    let report = run_scenario(&mut app, &chaos_scenario(42)).expect("run completes");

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
        "a declared binding must be drawn within a 1s explore run \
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
    let report = run_scenario(&mut app, &chaos_scenario(42)).expect("run completes");
    let drew_declared: Vec<&str> = key_draw_labels(&report)
        .into_iter()
        .filter(|l| *l == "KeyJ" || *l == "KeyK")
        .collect();
    assert!(
        drew_declared.is_empty(),
        "without a declared surface KeyJ/KeyK are unreachable: got {drew_declared:?}"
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
        r#"{"bot":{"type":"chaos","seed":42,"explore":true,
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
