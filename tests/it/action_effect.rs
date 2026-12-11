//! Schema/lint battery for the `action_effect` rule (judgement
//! layer, the agreement/relative-frame family's rung 3 — the
//! roundtable-0.25 O3 lane). An injected scripted input opens an
//! obligation window; entities matching an order-scoped selector
//! AT THE INJECTION FRAME become obligated; within the window each
//! obligated entity's observable must move in the declared
//! direction, optionally net of ambient drift.
//!
//! RED battery: written against the locked grammar spec BEFORE the
//! implementation — every acceptance test must fail
//! ("unknown rule 'action_effect'") until the schema lands, then
//! green. Every rejection test proves the error string verbatim.

use bevy_playtest::scenario::{lint_scenario, Scenario};

fn scenario_json(inv: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "bot": {
            "type": "synthetic_keyboard",
            "key_presses": [
                {"frame": 0, "key": "space", "hold_frames": 1},
                {"frame": 120, "key": "space", "hold_frames": 1},
                {"frame": 240, "key": "w", "hold_frames": 30},
            ],
            "mouse_clicks": [
                {"frame": 60, "button": "left"},
                {"frame": 180, "x": 100.0, "y": 50.0, "button": "left"},
            ],
        },
        "duration_s": 5.0,
        "tps": 60,
        "invariants": [inv],
    })
}

fn lint_errors(json: &serde_json::Value) -> Vec<String> {
    let s: Scenario = serde_json::from_value(json.clone()).unwrap();
    lint_scenario(&s)
        .into_iter()
        .map(|e| e.to_string())
        .collect()
}

fn good_action_effect() -> serde_json::Value {
    serde_json::json!({
        "name": "press_moves_racers",
        "rule": "action_effect",
        "action": {"kind": "key", "code": "space", "frame": 120},
        "scoped_to": {"with_component": {"name": "AeRacer"}},
        "observable": {"kind": "vector", "vector": [1.0, 0.0, 0.0]},
        "window_s": 1.0,
    })
}

// ---------------------------------------------------------------------------
// Acceptance (must parse + lint clean once the grammar exists)
// ---------------------------------------------------------------------------

#[test]
fn action_effect_parses_and_validates_clean() {
    let json = scenario_json(good_action_effect());
    let s: Scenario = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(s.invariants[0].rule.to_string(), "action_effect");
    let errs = lint_errors(&json);
    assert!(
        errs.is_empty(),
        "well-formed action_effect must lint clean: {errs:?}"
    );
}

#[test]
fn all_three_observable_forms_lint_clean() {
    // leaf form (direction on the numeric leaf)
    let inv = serde_json::json!({
        "name": "press_pumps_the_leaf",
        "rule": "action_effect",
        "action": {"kind": "key", "code": "w", "frame": 240},
        "scoped_to": {"with_component": {"name": "AeRacer"}},
        "observable": {"kind": "leaf", "leaf": "translation.x", "direction": "increasing"},
        "window_s": 1.0,
    });
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.is_empty(),
        "the leaf observable form must lint clean: {errs:?}"
    );
    // vector form with an explicit min_advancement
    let mut vinv = good_action_effect();
    vinv["observable"]["min_advancement"] = serde_json::json!(2.5);
    let errs = lint_errors(&scenario_json(vinv));
    assert!(
        errs.is_empty(),
        "the vector observable form with min_advancement must lint clean: {errs:?}"
    );
    // region form (the eventually_enters compatibility shim)
    let rinv = serde_json::json!({
        "name": "click_pulls_drones_home",
        "rule": "action_effect",
        "action": {"kind": "mouse_button", "code": "left", "frame": 60},
        "scoped_to": {"with_component": {"name": "AeDrone"}},
        "observable": {"kind": "region", "region": {
            "center": [10.0, 0.0, 0.0], "half_extents": [5.0, 5.0, 5.0]
        }, "approach": "toward"},
        "window_s": 2.0,
    });
    let errs = lint_errors(&scenario_json(rinv));
    assert!(
        errs.is_empty(),
        "the region observable form must lint clean: {errs:?}"
    );
}

#[test]
fn ambient_subtraction_authoring_lints_clean() {
    let mut inv = good_action_effect();
    inv["ambient"] = serde_json::json!("subtract");
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeScenery"}});
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.is_empty(),
        "ambient subtraction authoring must lint clean: {errs:?}"
    );
}

// ---------------------------------------------------------------------------
// Required fields
// ---------------------------------------------------------------------------

#[test]
fn action_effect_requires_action_scoped_to_observable_and_window() {
    for field in ["action", "scoped_to", "observable", "window_s"] {
        let mut inv = good_action_effect();
        inv.as_object_mut().unwrap().remove(field);
        let errs = lint_errors(&scenario_json(inv));
        assert!(
            errs.iter().any(|e| e.contains(field)),
            "'{field}' missing must reject: {errs:?}"
        );
    }
}

#[test]
fn action_effect_requires_the_with_component_scoped_to() {
    let mut inv = good_action_effect();
    inv["scoped_to"] = serde_json::json!("all");
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("'all'") && e.contains("scoped_to")),
        "an unscoped obligation is a guaranteed miss dressed as a check: {errs:?}"
    );
}

#[test]
fn the_action_must_match_an_authored_injection() {
    // Unknown code at a known frame: names an injection the
    // scenario never performs.
    let mut inv = good_action_effect();
    inv["action"]["code"] = serde_json::json!("q");
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("never performs")),
        "an action naming no authored injection must reject: {errs:?}"
    );
    // A known code at a frame where it is not injected.
    let mut inv2 = good_action_effect();
    inv2["action"]["frame"] = serde_json::json!(119);
    let errs = lint_errors(&scenario_json(inv2));
    assert!(
        errs.iter().any(|e| e.contains("never performs")),
        "an action at a frame the injection does not occur must reject: {errs:?}"
    );
    // Mixed spellings match (the review's MED-5): the driver
    // normalizes key names at injection, so "space" and "Space"
    // name the same physical key — the action↔injection match is
    // normalized on BOTH sides.
    let mut inv3 = good_action_effect();
    inv3["action"]["code"] = serde_json::json!("Space");
    let errs = lint_errors(&scenario_json(inv3));
    assert!(
        errs.is_empty(),
        "action 'Space' must match authored 'space' (spelling-normalized): {errs:?}"
    );
    let mut inv4 = good_action_effect();
    inv4["action"]["code"] = serde_json::json!("enter");
    let mut j4 = scenario_json(inv4);
    // The authored injection uses the canonical "Enter" spelling
    // at the same frame — still the same key.
    j4["bot"]["key_presses"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"frame": 120, "key": "Enter", "hold_frames": 1}));
    let errs = lint_errors(&j4);
    assert!(
        errs.iter().all(|e| !e.contains("never performs")),
        "action 'enter' must match authored 'Enter' (both normalize to the Enter key): {errs:?}"
    );
    // Mouse buttons too: action "Left" vs authored "left".
    let inv5 = serde_json::json!({
        "name": "click_left",
        "rule": "action_effect",
        "action": {"kind": "mouse_button", "code": "Left", "frame": 60},
        "scoped_to": {"with_component": {"name": "AeRacer"}},
        "observable": {"kind": "vector", "vector": [1.0, 0.0, 0.0]},
        "window_s": 1.0,
    });
    let errs = lint_errors(&scenario_json(inv5));
    assert!(
        errs.is_empty(),
        "mouse action 'Left' must match authored 'left' (normalized): {errs:?}"
    );
}

#[test]
fn the_action_must_be_unambiguous() {
    // Two authored presses share kind+code+frame with the action:
    // ambiguous → reject with a disambiguation demand.
    let inv = serde_json::json!({
        "name": "ambiguous",
        "rule": "action_effect",
        "action": {"kind": "key", "code": "space", "frame": 42},
        "scoped_to": {"with_component": {"name": "AeRacer"}},
        "observable": {"kind": "vector", "vector": [1.0, 0.0, 0.0]},
        "window_s": 1.0,
    });
    let mut json = scenario_json(inv);
    json["bot"]["key_presses"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"frame": 42, "key": "space"}));
    json["bot"]["key_presses"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"frame": 42, "key": "space"}));
    let errs = lint_errors(&json);
    assert!(
        errs.iter().any(|e| e.contains("distinct frames")),
        "an ambiguous action must demand disambiguation: {errs:?}"
    );
}

// ---------------------------------------------------------------------------
// Observable-form validation
// ---------------------------------------------------------------------------

#[test]
fn leaf_form_requires_a_nonempty_leaf_and_a_declared_direction() {
    // An unknown direction spelling dies at PARSE — the enum is
    // closed, so no silently-ignored knob can reach the lint.
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "translation.x", "direction": "sideways"
    });
    let s: Result<Scenario, _> = serde_json::from_value(scenario_json(inv));
    assert!(
        s.is_err(),
        "an unknown direction spelling must reject at parse"
    );
    // A leaf form without a leaf path dies at parse (missing
    // field); an EMPTY path rejects at lint.
    let mut inv2 = good_action_effect();
    inv2["observable"] = serde_json::json!({
        "kind": "leaf", "direction": "increasing"
    });
    let s2: Result<Scenario, _> = serde_json::from_value(scenario_json(inv2));
    assert!(
        s2.is_err(),
        "a leaf form without a leaf path must reject at parse"
    );
    let mut inv3 = good_action_effect();
    inv3["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "   ", "direction": "increasing"
    });
    let errs = lint_errors(&scenario_json(inv3));
    assert!(
        errs.iter().any(|e| e.contains("leaf")),
        "an empty leaf path must reject at lint: {errs:?}"
    );
}

#[test]
fn vector_form_requires_a_finite_nonzero_vector_and_finite_advance() {
    // zero vector: no direction at all
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "vector", "vector": [0.0, 0.0, 0.0]
    });
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("vector")),
        "a zero vector judges nothing and must reject: {errs:?}"
    );
    // min_advancement below zero
    let mut inv2 = good_action_effect();
    inv2["observable"] = serde_json::json!({
        "kind": "vector", "vector": [1.0, 0.0, 0.0], "min_advancement": -0.5
    });
    let errs = lint_errors(&scenario_json(inv2));
    assert!(
        errs.iter().any(|e| e.contains("min_advancement")),
        "a negative min_advancement must reject: {errs:?}"
    );
}

#[test]
fn region_form_requires_the_approach_declared() {
    // `approach` is enum-typed inside the tagged observable:
    // a missing or misspelled value dies at parse, so no
    // silently-ignored trajectory can reach the lint.
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "region", "region": {
            "center": [0.0, 0.0, 0.0], "half_extents": [1.0, 1.0, 1.0]
        }
    });
    let s: Result<Scenario, _> = serde_json::from_value(scenario_json(inv));
    assert!(
        s.is_err(),
        "a region form without an approach must reject at parse"
    );
    let mut inv2 = good_action_effect();
    inv2["observable"] = serde_json::json!({
        "kind": "region", "region": {
            "center": [0.0, 0.0, 0.0], "half_extents": [1.0, 1.0, 1.0]
        }, "approach": "sideways"
    });
    let s2: Result<Scenario, _> = serde_json::from_value(scenario_json(inv2));
    assert!(
        s2.is_err(),
        "an unknown approach spelling must reject at parse"
    );
}

// ---------------------------------------------------------------------------
// Driver grammar (both-halves-or-neither, window fit — the L4
// doctrine verbatim)
// ---------------------------------------------------------------------------

#[test]
fn driver_fields_follow_the_both_halves_grammar() {
    // Lone half: reject with the both-halves message.
    let mut inv = good_action_effect();
    inv["driver_resource"] = serde_json::json!("AeClock");
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("driver_resource") && e.contains("driver_path")),
        "a lone driver half must reject: {errs:?}"
    );
}

#[test]
fn window_must_fit_the_run() {
    let mut inv = good_action_effect();
    inv["window_s"] = serde_json::json!(50.0);
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("unjudgeable")),
        "a window the run can never elapse is unjudgeable: {errs:?}"
    );
    // The fit check counts from the ACTION FRAME (the review's
    // MED-1): window 2.0s fits the 5.0s RUN, but opens at frame
    // 280 (4.667s in) with only 0.333s left — 2.0s can never
    // elapse. Both the lint and the load-time validator (the
    // same code path via validate_scenario) must reject with the
    // action frame and its offset named.
    let mut late = good_action_effect();
    late["action"]["frame"] = serde_json::json!(280);
    late["window_s"] = serde_json::json!(2.0);
    let errs = lint_errors(&scenario_json(late));
    assert!(
        errs.iter().any(
            |e| e.contains("opening at the action frame (280, 4.667s in)")
                && e.contains("exceeds the run duration (5s)")
        ),
        "the fit check must count from the action frame, not the run start: {errs:?}"
    );
    // Equilibrium: the same window opening at the DEFAULT action
    // frame 120 (2.0s in) fits (2.0 + 2.0 <= 5.0) and stays clean.
    let mut early = good_action_effect();
    early["window_s"] = serde_json::json!(2.0);
    let errs = lint_errors(&scenario_json(early));
    assert!(
        errs.is_empty(),
        "a window that fits after its action frame is fine: {errs:?}"
    );
}

// ---------------------------------------------------------------------------
// Ambient grammar
// ---------------------------------------------------------------------------

#[test]
fn ambient_subtract_requires_an_ambient_reference() {
    let mut inv = good_action_effect();
    inv["ambient"] = serde_json::json!("subtract");
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("ambient_reference")),
        "ambient subtraction without a reference population must reject: {errs:?}"
    );
}

#[test]
fn ambient_reference_without_subtract_is_foreign() {
    let mut inv = good_action_effect();
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeScenery"}});
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("ambient_reference") && e.contains("subtract")),
        "a reference population nobody subtracts is a foreign field: {errs:?}"
    );
}

// ---------------------------------------------------------------------------
// Foreign-field rejection, both directions (commitment 6)
// ---------------------------------------------------------------------------

#[test]
fn action_effect_rejects_other_rules_vocabulary() {
    for field in [
        "resource",
        "path",
        "check",
        "value",
        "region",
        "tolerance",
        "min_distance",
        "order_selector",
        "warn_only",
        "leader_selector",
        "follower_selector",
        "arm_above",
        "drop",
        "signal_path",
        "restore_to",
        "target_selector",
    ] {
        let mut inv = good_action_effect();
        inv[field] = match field {
            "region" => serde_json::json!({
                "center": [0.0, 0.0, 0.0], "half_extents": [1.0, 1.0, 1.0]
            }),
            "tolerance" => serde_json::json!(0.5),
            "min_distance" => serde_json::json!(0.5),
            "order_selector" => serde_json::json!({"with_component": {"name": "AeRacer"}}),
            "warn_only" => serde_json::json!(true),
            "drop" => serde_json::json!(1.0),
            "arm_above" | "restore_to" => serde_json::json!(1.0),
            "check" => serde_json::json!("lt"),
            "leader_selector" | "follower_selector" | "target_selector" => {
                serde_json::json!({"with_component": {"name": "AeRacer"}})
            }
            "signal_path" => serde_json::json!("state.counter"),
            _ => serde_json::json!("AeSomething"),
        };
        let errs = lint_errors(&scenario_json(inv));
        assert!(
            errs.iter().any(|e| e.contains("action_effect")),
            "'{field}' on action_effect must reject: {errs:?}"
        );
    }
}

#[test]
fn action_effect_vocabulary_is_foreign_on_other_rules() {
    let mut inv = serde_json::json!({
        "name": "foreign_carrier",
        "rule": "component_check",
        "target_selector": {"with_component": {"name": "AeRacer"}},
        "path": "translation.x",
        "check": "gt",
        "value": 0.0,
    });
    inv["action"] = serde_json::json!({"kind": "key", "code": "space", "frame": 0});
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("action_effect")),
        "'action' on a foreign rule must reject: {errs:?}"
    );

    let inv2 = serde_json::json!({
        "name": "foreign_scoped_to",
        "rule": "eventually_enters",
        "target_selector": {"with_component": {"name": "AeRacer"}},
        "region": {"center": [0.0, 0.0, 0.0], "half_extents": [5.0, 5.0, 5.0]},
        "scoped_to": {"with_component": {"name": "AeRacer"}},
    });
    let errs = lint_errors(&scenario_json(inv2));
    assert!(
        errs.iter().any(|e| e.contains("scoped_to")),
        "'scoped_to' on eventually_enters must reject: {errs:?}"
    );
}

// ---------------------------------------------------------------------------
// S6: Behavior battery (runtime) — RED litmus, green control,
// ambient-subtraction RED, vacuity clauses 1–3
// ---------------------------------------------------------------------------

use crate::common;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::prelude::*;
use bevy_math::prelude::Vec3;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::state::PlaytestReport;
use bevy_reflect::Reflect;
use bevy_transform::prelude::{GlobalTransform, Transform, TransformPlugin};

/// The obligated racer marker (unique across suites; short-name
/// resolution collides on same-named markers).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct AeRacer;

/// The ambient scenery marker: the drift-reference population.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct AeScenery;

/// A wiggling bystander: keeps `Changed<Transform>` alive so the
/// frozen-world oracle (whole-world activity, 2.0s grace) stays
/// quiet in the RED fixtures where the racers legitimately park.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct AeProp;

/// A world-position fixture. `TransformPlugin` is structurally
/// necessary, not stylistic: `Transform` now REQUIRES
/// `GlobalTransform` (bevy_transform 0.20.1), the AE sampler reads
/// the settled `GlobalTransform` translation only
/// (`ae_world_position`, invariant_eval.rs), and the plugin's
/// PostUpdate propagation runs before the driver's post-update
/// recorder each tick.
fn ae_fixture() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TransformPlugin));
    app.register_type::<AeRacer>();
    app.register_type::<AeScenery>();
    app.register_type::<AeProp>();
    app.register_type::<AeAliasLeaf>();
    app.register_type::<Transform>();
    app.register_type::<GlobalTransform>();
    app
}

/// A bystander that genuinely changes translation every frame —
/// keeps `Changed<Transform>` activity alive (the frozen-world
/// oracle's whole-world streak reset) without adding a signal the
/// AE sampler can mistake for obligation movement.
fn wiggle_prop(app: &mut App) {
    app.world_mut()
        .spawn((AeProp, Transform::from_xyz(10.0, 0.0, 0.0)));
    app.add_systems(Update, |mut q: Query<&mut Transform, With<AeProp>>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.001;
        }
    });
}

/// The GREEN game: on Space the racer advances +X (the Bevy
/// idiom — `just_pressed`, the delivery-trace contract the driver
/// ledger checks each injection against).
fn move_on_space(keys: Res<ButtonInput<KeyCode>>, mut q: Query<&mut Transform, With<AeRacer>>) {
    if keys.just_pressed(KeyCode::Space) {
        for mut t in q.iter_mut() {
            t.translation.x += 2.0;
        }
    }
}

/// The AMBIENT-SUBTRACTION game: the whole world drifts +X
/// uniformly (scenery AND racer alike); the racer adds NOTHING of
/// its own even on the press (the drift-estimate must cancel the
/// racer's disguised "advancement").
fn drift_everything(mut q: Query<&mut Transform>) {
    for mut t in q.iter_mut() {
        t.translation.x += 0.01;
    }
}

fn spawn_racer(app: &mut App, x: f32) {
    app.world_mut()
        .spawn((AeRacer, Transform::from_xyz(x, 0.0, 0.0)));
}

fn spawn_scenery(app: &mut App, x: f32) {
    app.world_mut()
        .spawn((AeScenery, Transform::from_xyz(x, 0.0, 0.0)));
}

fn run_behavior(app: &mut App, mut inv: serde_json::Value) -> PlaytestReport {
    let _slot = common::run_slot();
    inv["name"] = serde_json::json!("press_moves_racers");
    let json = scenario_json(inv);
    let scenario: Scenario = serde_json::from_value(json).unwrap();
    run_scenario(app, &scenario).unwrap()
}

/// Reference scenery whose observable lives on ITS OWN component
/// — a marker with a reflected field the leaf form can address
/// (the HIGH-1 shape: the same-named leaf exists on both the
/// scenery's own component and Transform, but only the
/// population's own chain can reach the former).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct AeAliasLeaf {
    translation: Vec3,
}

fn spawn_alias_scenery(app: &mut App, x: f32) {
    app.world_mut().spawn((
        AeScenery,
        AeAliasLeaf {
            translation: Vec3::new(x, 0.0, 0.0),
        },
    ));
}

fn ae_violation(report: &PlaytestReport) -> bevy_playtest::state::ViolationEntry {
    report
        .violations
        .iter()
        .find(|v| v.rule == "action_effect")
        .cloned()
        .expect("an action_effect miss must fire the gating rule")
}

fn vacuous_entry(report: &PlaytestReport) -> bevy_playtest::state::ViolationEntry {
    report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "press_moves_racers")
        .cloned()
        .expect("an action_effect vacuity clause must fire vacuous_invariant")
}

/// THE RED LITMUS: the game is DEAF to the press — the racer never
/// moves. A run whose causal claim went unproven must FAIL with the
/// `action_effect` gating rule, the worst-first roster carrying the
/// racer's null evidence. This is the truth-test for the entire
/// S1–S5 machinery: schema, scope binding, sampling, folding,
/// judging.
#[test]
fn red_litmus_deaf_game_misses_with_roster() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    // No movement system: the racer parks (the prop covers
    // frozen_world; the miss must be attributed to the
    // obligation, never to world liveness).
    wiggle_prop(&mut app);
    let report = run_behavior(&mut app, good_action_effect());
    crate::golden::check(
        "action_effect__red_litmus_deaf_game_misses_with_roster",
        &report,
    );
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = ae_violation(&report);
    assert!(
        v.detail
            .contains("invariant 'press_moves_racers' MISSED: 1 of 1 obligated entity"),
        "{}",
        v.detail
    );
    assert!(
        v.detail.contains("(scoped_to at frame 120) never advanced"),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("world displacement along [1.0, 0.0, 0.0]"),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("within 1 driver-unit window_s after the action"),
        "{}",
        v.detail
    );
    assert!(
        v.detail.contains("best in the declared direction"),
        "{}",
        v.detail
    );
    assert!(
        v.detail.contains("achieved 0.000 at frame 120"),
        "the parked racer was observed every frame (the best is real zero advancement, never the no-evidence corner): {}",
        v.detail
    );
    let meta = v.meta.as_ref().expect("the miss carries a _meta roster");
    let ae = meta
        .action_effect_miss
        .as_ref()
        .expect("the miss meta block is action_effect-shaped");
    assert_eq!(ae.action_frame, 120);
    assert_eq!(ae.window_s, 1.0);
    assert_eq!(ae.obligated_entities, 1);
    assert!(!ae.ambient_subtracted);
    assert_eq!(ae.roster.len(), 1);
    // The parked racer had a base and in-window samples but never
    // moved: the best is exactly zero advancement (NOT the null
    // no-evidence corner — the sampler observed it every frame).
    assert_eq!(ae.roster[0].best_value, Some(0.0));
    assert!(ae.roster[0].best_frame.is_some());
}

/// The GREEN CONTROL: the racer obeys the press (+2.0 along the
/// declared vector on the frame after injection). The run must
/// PASS and the held evidence must carry the causal story —
/// action frame, scope sizes, satisfied-at frame, best delta.
#[test]
fn green_control_responding_racer_passes_with_held_evidence() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    spawn_scenery(&mut app, 5.0); // unjudged bystander scenery
    wiggle_prop(&mut app);
    app.add_systems(Update, move_on_space);
    let report = run_behavior(&mut app, good_action_effect());
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        report
            .violations
            .iter()
            .all(|v| v.rule != "action_effect" && v.rule != "vacuous_invariant"),
        "a discharged obligation must fire nothing: {:?}",
        report.violations
    );
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "press_moves_racers")
        .expect("a satisfied action_effect earns a held entry");
    assert_eq!(held.target, "AeRacer");
    assert_eq!(held.ae_action_frame, Some(120));
    assert_eq!(held.ae_obligated_count, Some(1));
    assert_eq!(held.ae_ambient_count, Some(0));
    assert!(held.ae_entity_judgments.unwrap_or(0) > 0);
    assert!(held.ae_frames_judged.unwrap_or(0) > 0);
    // The one movement frame: press injected @120, ButtonInput
    // sees it @121, racer jumps +2.0. Satisfaction is EXACTLY
    // there under the driver's deterministic tick.
    assert_eq!(held.ae_satisfied_at_frame, Some(121));
    assert!(held.ae_best_delta.unwrap_or(0.0) > 0.0);
    assert_eq!(held.ae_best_delta_frame, Some(121));
}

/// The AMBIENT-SUBTRACTION RED: the world drifts +X uniformly —
/// the racer's apparent "advance" is pure ambient drift, exactly
/// what `ambient: "subtract"` exists to divide out. Without the
/// subtraction this run reads GREEN (false confidence); with it
/// the corrected delta is ~0 and the miss fires.
#[test]
fn ambient_subtraction_divides_out_uniform_drift() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    spawn_scenery(&mut app, 5.0);
    spawn_scenery(&mut app, 7.0);
    app.add_systems(Update, drift_everything);
    wiggle_prop(&mut app);
    let mut inv = good_action_effect();
    inv["ambient"] = serde_json::json!("subtract");
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeScenery"}});
    inv["observable"]["min_advancement"] = serde_json::json!(0.5);
    let report = run_behavior(&mut app, inv);
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = ae_violation(&report);
    assert!(
        v.detail.contains("net of ambient drift (subtract)"),
        "{}",
        v.detail
    );
    assert!(
        v.detail.contains("reaching min_advancement 0.5"),
        "{}",
        v.detail
    );
    // The roster's best is the drift-cancelled residual: far
    // under the 0.5 bar but no longer exactly null — the
    // cancellation left measurable evidence.
    let meta = v.meta.as_ref().expect("_meta present");
    let ae = meta.action_effect_miss.as_ref().expect("AE meta");
    assert!(ae.ambient_subtracted);
    assert_eq!(ae.obligated_entities, 1);
    assert!(
        ae.roster[0].best_value.is_some_and(|b| b.abs() < 0.5),
        "cancelled drift must not masquerade as advancement: {b:?}",
        b = ae.roster[0].best_value
    );
}

/// Vacuity clause 1 / MED-1 load rejection: the run ends before
/// the action frame — the window never opens. Since the review
/// fix, the WINDOW-FIT load check counts from the ACTION frame
/// (`action.frame/tps + effective wall > duration_s` rejects),
/// so this shape is now caught at VALIDATION, before any frame
/// runs — the louder, earlier verdict. The runtime audit clause
/// stays as defense-in-depth for direct-`audit_action_effect`
/// callers.
#[test]
fn unreached_action_frame_rejects_at_load() {
    // Duration 2.0s @ 60 tps = 120 ticks (frames 0..119); the
    // action at frame 150 never fires (2.500s in + 1.0s window =
    // 3.500s > 2.0s duration). `run_scenario` validates first:
    // the Err names the action frame and the fit arithmetic.
    let _slot = common::run_slot();
    let mut inv = good_action_effect();
    inv["action"]["frame"] = serde_json::json!(150);
    let json = serde_json::json!({
        "bot": {
            "type": "synthetic_keyboard",
            "key_presses": [
                {"frame": 150, "key": "space", "hold_frames": 1},
            ],
        },
        "duration_s": 2.0,
        "tps": 60,
        "invariants": [inv],
    });
    let scenario: Scenario = serde_json::from_value(json).unwrap();
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    wiggle_prop(&mut app);
    let err = run_scenario(&mut app, &scenario)
        .expect_err("a window that cannot elapse after the action frame must reject at load");
    let msg = err.to_string();
    assert!(
        msg.contains("opening at the action frame (150, 2.500s in)"),
        "the rejection must name the action frame and its offset: {msg}"
    );
    assert!(
        msg.contains("exceeds the run duration (2s)"),
        "the rejection must name the run duration: {msg}"
    );
    assert!(
        msg.contains("unjudgeable"),
        "the rejection must keep the family's unjudgeable vocabulary: {msg}"
    );
}

/// Vacuity clause 2: `scoped_to` matched ZERO entities at the
/// action frame. The marker TYPE is registered (resolution
/// succeeds — this is not an oracle_error), the injection really
/// fires, but no entity owes anything: an obligation about
/// nothing proves nothing.
#[test]
fn vacuity_clause_2_zero_match_scoped_to() {
    let mut app = ae_fixture();
    spawn_scenery(&mut app, 5.0); // populated world, no racers
    wiggle_prop(&mut app);
    let report = run_behavior(&mut app, good_action_effect());
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = vacuous_entry(&report);
    assert!(
        v.detail
            .contains("scoped_to ('AeRacer') matched ZERO entities at the action frame (120)"),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("an obligation about nothing proves nothing"),
        "{}",
        v.detail
    );
}

/// Vacuity clause 3: `ambient: "subtract"` declared but the
/// `ambient_reference` matched ZERO entities at the action frame
/// (net of the obligated). A drift estimate with no reference
/// population judges nothing. The obligated side stays POPULATED
/// and SATISFIED — the finding must be about the reference
/// population alone, never a competing miss.
#[test]
fn vacuity_clause_3_zero_match_ambient_reference() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    app.add_systems(Update, move_on_space);
    // AeScenery registered in the fixture, zero instances: the
    // selector resolves, the population is empty.
    let mut inv = good_action_effect();
    inv["ambient"] = serde_json::json!("subtract");
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeScenery"}});
    let report = run_behavior(&mut app, inv);
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = vacuous_entry(&report);
    assert!(
        v.detail.contains(
            "ambient \"subtract\" whose ambient_reference ('AeScenery') \
             matched ZERO entities at the action frame (120)"
        ),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("a drift estimate with no reference population"),
        "{}",
        v.detail
    );
    // No action_effect miss on the satisfied obligation, and no
    // held entry either (the audit failed the run).
    assert!(
        report.violations.iter().all(|v| v.rule != "action_effect"),
        "a satisfied obligation must not double-fire: {:?}",
        report.violations
    );
    assert!(
        report
            .held_invariants
            .iter()
            .all(|h| h.name != "press_moves_racers"),
        "the vacuous run may not earn held evidence"
    );
}

/// HIGH-1 regression (the review's probe A, made permanent): the
/// leaf-form drift reference lives on the SCENERY'S OWN component
/// (`AeAliasLeaf.translation.x`) — a leaf the OLD shared-chain
/// sampler could never read (it probed `scoped_to`'s `AeRacer`),
/// so the drift estimate silently folded to zero and uniform
/// drift masqueraded as advancement. The per-population chain
/// fix reads the reference through its own component: the
/// subtraction now cancels and the run FAILS.
#[test]
fn leaf_ambient_reference_reads_its_own_component() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    // Reference scenery carrying the observable on its own
    // component — NO Transform, so only the ambient_reference
    // chain can reach the leaf.
    spawn_alias_scenery(&mut app, 5.0);
    spawn_alias_scenery(&mut app, 7.0);
    // The whole world drifts +X/frame on the observable leaf:
    // the racer via its Transform, the scenery via AeAliasLeaf.
    app.add_systems(
        Update,
        (
            |mut q: Query<&mut Transform, With<AeRacer>>| {
                for mut t in q.iter_mut() {
                    t.translation.x += 0.01;
                }
            },
            |mut q: Query<&mut AeAliasLeaf>| {
                for mut t in q.iter_mut() {
                    t.translation.x += 0.01;
                }
            },
        ),
    );
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "translation.x", "direction": "increasing"
    });
    inv["ambient"] = serde_json::json!("subtract");
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeAliasLeaf"}});
    let report = run_behavior(&mut app, inv);
    // FALSE-GREEN BEFORE THE FIX: the shared chain sampled the
    // scenery through AeRacer (absent) -> zero drift -> the
    // racer's uniform drift read as its own advancement -> Pass.
    assert_eq!(
        report.status,
        PlaytestStatus::Fail,
        "the drift-cancelling subtraction must read the reference's own component"
    );
    let v = ae_violation(&report);
    assert!(
        v.detail.contains("net of ambient drift (subtract)"),
        "{}",
        v.detail
    );
    let meta = v.meta.as_ref().expect("_meta present");
    let ae = meta.action_effect_miss.as_ref().expect("AE meta");
    assert!(
        ae.roster[0].best_value.is_some_and(|b| b.abs() < 0.01),
        "cancelled drift must not masquerade as advancement: {:?}",
        ae.roster[0].best_value
    );
}

/// Vacuity clause 4 (the review's HIGH-2 / probe D): the
/// obligated population is bound and non-empty but the observable
/// never resolves for ANY member on ANY in-window frame (here:
/// leaf "bogus.x" — unresolvable at every tier). The OLD judge
/// read the empty record map as zero misses and the run PASSED
/// in total silence. The loud verdict is `vacuous_invariant` —
/// never a silent pass, never a competing miss.
#[test]
fn vacuity_clause_4_wholly_unmeasurable_scope() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    wiggle_prop(&mut app);
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "bogus.x", "direction": "increasing"
    });
    let report = run_behavior(&mut app, inv);
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = vacuous_entry(&report);
    assert!(
        v.detail.contains(
            "bound 1 obligated entity at the action frame (120) but the \
             observable (leaf 'bogus.x' increasing) never resolved"
        ),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("an obligation nothing observable ever discharged proves nothing"),
        "{}",
        v.detail
    );
    assert!(
        report.violations.iter().all(|v| v.rule != "action_effect"),
        "the vacuous verdict owns the story — no competing miss: {:?}",
        report.violations
    );
    assert!(
        report
            .held_invariants
            .iter()
            .all(|h| h.name != "press_moves_racers"),
        "an obligation nothing observed may not earn held evidence"
    );
}

/// Vacuity clause 5 (the review's HIGH-1 companion): the
/// `ambient_reference` population MATCHED at the action frame
/// but never yielded ONE measurable sample across the window
/// (here: scenery markers WITHOUT the Transform the leaf chain
/// needs — resolution fails at every tier, every frame). The
/// drift estimate folded to the nothing-to-subtract zero the
/// whole run; a silent zero is a stolen vacuity verdict.
#[test]
fn vacuity_clause_5_reference_never_measurable() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    app.add_systems(Update, move_on_space);
    // Scenery markers carry NO Transform and no alias leaf: the
    // leaf observable cannot resolve for any of them, ever.
    for _x in [5.0, 7.0] {
        app.world_mut().spawn((AeScenery,));
    }
    wiggle_prop(&mut app);
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "translation.x", "direction": "increasing"
    });
    inv["ambient"] = serde_json::json!("subtract");
    inv["ambient_reference"] = serde_json::json!({"with_component": {"name": "AeScenery"}});
    let report = run_behavior(&mut app, inv);
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = vacuous_entry(&report);
    assert!(
        v.detail.contains(
            "ambient_reference ('AeScenery') matched 2 entities at the action \
             frame (120) but the observable (leaf 'translation.x' increasing) \
             never resolved for any of them"
        ),
        "{}",
        v.detail
    );
    assert!(
        v.detail
            .contains("a subtraction that never measured anything cannot divide anything out"),
        "{}",
        v.detail
    );
    assert!(
        report.violations.iter().all(|v| v.rule != "action_effect"),
        "the satisfied obligation must not double-fire: {:?}",
        report.violations
    );
}

/// MED-2 (the review's probe G): a MIXED scope — one racer with
/// a Transform (observed every frame, parks at zero), one racer
/// without (the leaf never resolves — null evidence). The miss
/// detail and the roster must both tell the WHOLE story: 2 of 2
/// obligated, roster length TWO, the unobserved row carrying a
/// null `best_value` and null `last_frame` (never a fabricated
/// sighting at frame 0).
#[test]
fn mixed_scope_roster_keeps_never_sampled_rows() {
    let mut app = ae_fixture();
    spawn_racer(&mut app, 0.0);
    // The unobservable twin: marker WITHOUT a Transform — the
    // leaf resolves at no tier for it.
    app.world_mut().spawn((AeRacer,));
    wiggle_prop(&mut app);
    let mut inv = good_action_effect();
    inv["observable"] = serde_json::json!({
        "kind": "leaf", "leaf": "translation.x", "direction": "increasing"
    });
    let report = run_behavior(&mut app, inv);
    assert_eq!(report.status, PlaytestStatus::Fail);
    let v = ae_violation(&report);
    assert!(
        v.detail
            .contains("invariant 'press_moves_racers' MISSED: 2 of 2 obligated entities"),
        "{}",
        v.detail
    );
    let meta = v.meta.as_ref().expect("_meta present");
    let ae = meta.action_effect_miss.as_ref().expect("AE meta");
    assert_eq!(ae.roster.len(), 2, "the roster is scope-complete: {ae:?}");
    let parked = ae
        .roster
        .iter()
        .find(|r| r.best_value.is_some())
        .expect("the observed twin parks at a real zero best");
    assert_eq!(parked.best_value, Some(0.0));
    assert!(parked.last_frame.is_some());
    let unobserved = ae
        .roster
        .iter()
        .find(|r| r.best_value.is_none())
        .expect("the unobservable twin must NOT vanish from the roster");
    assert_eq!(unobserved.best_frame, None);
    assert_eq!(
        unobserved.last_frame, None,
        "a never-sampled row must not fabricate a sighting"
    );
}
