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
    inv["ambient_reference"] =
        serde_json::json!({"with_component": {"name": "AeScenery"}});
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
        errs.iter().any(|e| e.contains("'all'")
            && e.contains("scoped_to")),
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
        errs.iter()
            .any(|e| e.contains("distinct frames")),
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
        errs.iter().any(|e| e.contains("driver_resource")
            && e.contains("driver_path")),
        "a lone driver half must reject: {errs:?}"
    );
}

#[test]
fn window_must_fit_the_run() {
    let mut inv = good_action_effect();
    inv["window_s"] = serde_json::json!(50.0);
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter()
            .any(|e| e.contains("unjudgeable")),
        "a window the run can never elapse is unjudgeable: {errs:?}"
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
    inv["ambient_reference"] =
        serde_json::json!({"with_component": {"name": "AeScenery"}});
    let errs = lint_errors(&scenario_json(inv));
    assert!(
        errs.iter().any(|e| e.contains("ambient_reference")
            && e.contains("subtract")),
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
    inv["action"] =
        serde_json::json!({"kind": "key", "code": "space", "frame": 0});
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
