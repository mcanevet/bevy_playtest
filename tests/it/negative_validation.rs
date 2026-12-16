//! Negative-path test battery: everything here MUST be rejected at load
//! or fail loudly at runtime. These encode the "never a vacuous pass"
//! doctrine at the schema boundary: any knob that would be silently
//! ignored must instead reject — unknown fields fail at parse time
//! (`deny_unknown_fields`), unimplemented-but-planned semantics fail at
//! validation time with NotImplemented.

use bevy_playtest::scenario::{validate_scenario, Scenario, ScenarioError};

fn minimal_scenario(bot_type: &str) -> serde_json::Value {
    serde_json::json!({
        "bot": { "type": bot_type },
        "duration_s": 1.0,
    })
}

fn parse(json: serde_json::Value) -> Scenario {
    serde_json::from_value(json).expect("parse scenario")
}

// ---------------------------------------------------------------------------
// Chaos bot input surface
// ---------------------------------------------------------------------------

/// Bogus key names in a chaos scenario's raw_surface must be rejected —
/// otherwise the bot silently presses nothing and the run passes
/// vacuously.
#[test]
fn rejects_invalid_chaos_keys() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": ["qwerty", "nope"] });
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => assert!(msg.contains("key"), "{msg}"),
        other => panic!("expected Rejected for bogus chaos keys, got {other:?}"),
    }
}

/// A chaos bot with a fully-empty surface (no keys, no mouse buttons)
/// can do nothing; it must reject rather than produce a vacuous pass.
#[test]
fn rejects_empty_chaos_keys() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": [], "mouse_buttons": [] });
    let s = parse(json);
    assert!(
        matches!(validate_scenario(&s), Err(ScenarioError::Rejected(_))),
        "a chaos bot with a fully-empty surface must reject, not no-op"
    );
}

// ---------------------------------------------------------------------------
// Removed bot fields: reject at parse time (deny_unknown_fields)
// ---------------------------------------------------------------------------

/// Fields that once parsed (persona, actuator, inputs, agent targeting,
/// mouse/gamepad surface knobs) have been removed from the schema until
/// implemented. Any of them in scenario JSON must fail deserialization
/// with a serde unknown-field error naming the offender — never parse
/// successfully and be silently dropped.
#[test]
fn removed_bot_fields_reject_at_parse_time() {
    for (field, value) in [
        ("persona", serde_json::json!("aggressive")),
        ("actuator", serde_json::json!("intents")),
        ("agent_target", serde_json::json!("Player")),
        ("target", serde_json::json!("Boss")),
        (
            "inputs",
            serde_json::json!([{"frame": 0, "intent": {"intent": "move", "dir": [0.0, 1.0]}}]),
        ),
    ] {
        let mut json = minimal_scenario("chaos");
        json["bot"][field] = value;
        let err =
            serde_json::from_value::<Scenario>(json).expect_err("removed bot field must not parse");
        assert!(
            err.to_string().contains(field),
            "serde error must name the removed field '{field}': {err}"
        );
    }
}

/// Removed gamepad/wheel surface knobs: declaring them must fail at
/// parse time, not yield a silently keyboard-only bot. (`mouse_buttons`
/// is now a REAL knob — the chaos mouse bot samples it — and has its
/// own schema tests in scenario_schema.rs.)
#[test]
fn removed_surface_kinds_reject_at_parse_time() {
    for field in ["mouse_motion", "wheel", "gamepad"] {
        let mut json = minimal_scenario("chaos");
        json["bot"]["raw_surface"] = serde_json::json!({ field: true });
        let err = serde_json::from_value::<Scenario>(json)
            .expect_err("removed surface knob must not parse");
        assert!(
            err.to_string().contains(field),
            "serde error must name the removed knob '{field}': {err}"
        );
    }
}

// ---------------------------------------------------------------------------
// Passive mode: the observe-only escape hatch
// ---------------------------------------------------------------------------

/// Without the opt-in, the empty-input guard keeps firing (an empty
/// synthetic_keyboard is usually a typo, not an intent).
#[test]
fn empty_synthetic_keyboard_still_rejects_without_passive() {
    let json = minimal_scenario("synthetic_keyboard");
    let s = parse(json);
    assert!(
        matches!(validate_scenario(&s), Err(ScenarioError::Rejected(msg))
            if msg.contains("\"passive\": true")),
        "empty synthetic_keyboard must keep rejecting and must point at \
         the escape hatch: {:?}",
        validate_scenario(&s)
    );
}

/// `"passive": true` permits the empty input lists: observe-only
/// scenarios become expressible instead of unparseable. The
/// authoring shape this guards: judge a boot/menu/attract
/// screen with no inputs at all.
#[test]
fn passive_allows_empty_synthetic_keyboard() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["passive"] = serde_json::json!(true);
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "passive must permit an observe-only run: {:?}",
        validate_scenario(&s)
    );
}

/// Passive chaos: an empty surface opts into observation instead of the
/// vacuous-bot rejection.
#[test]
fn passive_allows_empty_chaos_surface() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": [], "mouse_buttons": [] });
    json["bot"]["passive"] = serde_json::json!(true);
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "passive must permit a no-surface chaos run: {:?}",
        validate_scenario(&s)
    );
}

/// Reserved-surface honesty: passive promises no inputs, so declared
/// inputs alongside it are a contradiction that must reject, never
/// parse and be silently skipped.
#[test]
fn passive_with_scripted_inputs_rejects() {
    // synthetic_keyboard with a declared key press.
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["key_presses"] =
        serde_json::json!([{ "frame": 0, "key": "Space", "hold_frames": 1 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}")
        }
        other => panic!("passive + key_presses must reject: {other:?}"),
    }

    // chaos with a declared surface.
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": ["Space"], "mouse_buttons": [] });
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}")
        }
        other => panic!("passive + raw_surface must reject: {other:?}"),
    }
}

/// The HOISTED matrix corners: `passive` promises no inputs, and
/// the promise is BOT-INDEPENDENT. Before the hoist the honesty
/// guards were per-bot-type — synthetic_keyboard rejected
/// passive+scripted-lists, chaos rejected passive+raw_surface —
/// and the cross corners loaded silently:
/// - passive CHAOS + mouse_clicks/mouse_motion: the scripted mouse
///   system is scheduled unconditionally, so the clicks/moves
///   STILL FIRED while the report claimed an observe-only run —
///   the loud lie.
/// - passive CHAOS + key_presses: the synthetic keyboard system
///   runs only for the synthetic_keyboard bot, so the keys were
///   silently discarded — a quieter lie, but the scenario still
///   declared a contradiction the loader swallowed.
/// - passive SYNTHETIC_KEYBOARD + raw_surface: the mirror corner —
///   the chaos-side surface guard did not apply.
#[test]
fn passive_chaos_with_mouse_clicks_rejects() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["mouse_clicks"] =
        serde_json::json!([{ "frame": 0, "button": "left", "x": 10.0, "y": 10.0 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("scripted inputs"), "{msg}");
        }
        other => panic!("passive chaos + mouse_clicks must reject, got {other:?}"),
    }
}

#[test]
fn passive_chaos_with_key_presses_rejects() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 0, "key": "w", "hold_frames": 1 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("scripted inputs"), "{msg}");
        }
        other => panic!("passive chaos + key_presses must reject, got {other:?}"),
    }
}

#[test]
fn passive_chaos_with_mouse_motion_rejects() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["mouse_motion"] =
        serde_json::json!([{ "frame": 0, "dx": 1.0, "dy": 0.0, "repeat_frames": 10 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("scripted inputs"), "{msg}");
        }
        other => panic!("passive chaos + mouse_motion must reject, got {other:?}"),
    }
}

/// Passive + mouse_scrolls: the same honesty guard as clicks/motion —
/// passive runs emit no inputs, and a scripted scroll contradicts the
/// promise whoever declares it.
#[test]
fn passive_chaos_with_mouse_scrolls_rejects() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["mouse_scrolls"] = serde_json::json!([{ "frame": 0, "dx": 0.0, "dy": 1.0 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("mouse_scrolls"), "{msg}");
        }
        other => panic!("passive chaos + mouse_scrolls must reject, got {other:?}"),
    }
}

/// Scroll-specific shape guards: zero-delta (silent no-op), NaN
/// (zoom arithmetic poisoning), unknown unit (must not silently
/// default), and past-the-run-end (fires on no frame).
#[test]
fn zero_delta_scroll_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["mouse_scrolls"] = serde_json::json!([{ "frame": 0, "dx": 0.0, "dy": 0.0 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("zero"), "{msg}");
            assert!(msg.contains("frame 0"), "{msg}");
        }
        other => panic!("zero-delta scroll must reject, got {other:?}"),
    }
}

// NOTE: no NaN-scroll twin here — JSON cannot express NaN/Inf
// (serde_json rejects them at the number layer before validation
// ever runs), the same reason `mouse_motion`'s finite guard has no
// negative twin: the guard is defense-in-depth for programmatic
// (Rust API) scenario construction.

#[test]
fn unknown_scroll_unit_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["mouse_scrolls"] =
        serde_json::json!([{ "frame": 0, "dx": 1.0, "dy": 1.0, "unit": "lines" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("unit"), "{msg}");
            assert!(msg.contains("lines"), "{msg}");
        }
        other => panic!("unknown scroll unit must reject, got {other:?}"),
    }
}

#[test]
fn scroll_past_run_end_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["mouse_scrolls"] = serde_json::json!([{ "frame": 9999, "dx": 0.0, "dy": 1.0 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("run end"), "{msg}");
        }
        other => panic!("past-run-end scroll must reject, got {other:?}"),
    }
}

/// Hoist inversion guard for scroll: a NON-passive chaos bot may
/// script scrolls (any bot type may) — only the passive combination
/// rejects.
#[test]
fn non_passive_chaos_with_mouse_scrolls_loads() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["mouse_scrolls"] = serde_json::json!([{ "frame": 0, "dx": 0.0, "dy": 1.0 }]);
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "non-passive chaos + mouse_scrolls must load: {:?}",
        validate_scenario(&s)
    );
}

/// Passive + gamepad inputs: the same honesty guard as the mouse
/// kinds — passive runs emit no inputs, and a scripted pad
/// (connect, button or axis) contradicts the promise.
#[test]
fn passive_chaos_with_gamepad_connects_rejects() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 0 }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("gamepad"), "{msg}");
        }
        other => panic!("passive chaos + gamepad_connects must reject, got {other:?}"),
    }
}

/// Unknown gamepad button name: loud rejection with the spelled
/// name and the known-buttons roster (did-you-mean when close —
/// "suth" is Levenshtein-1 from "south").
#[test]
fn unknown_gamepad_button_rejects_with_suggestion() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 0 }]);
    json["bot"]["gamepad_buttons"] =
        serde_json::json!([{ "frame": 2, "button": "suth", "hold_frames": 1 }]);
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 3, "key": "w" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("'suth'"), "{msg}");
            assert!(msg.contains("did you mean 'south'"), "{msg}");
        }
        other => panic!("unknown gamepad button must reject, got {other:?}"),
    }
}

/// Unknown gamepad axis name: same doctrine ("left_stick" is
/// Levenshtein-1 from "left_stick_x").
#[test]
fn unknown_gamepad_axis_rejects_with_suggestion() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 0 }]);
    json["bot"]["gamepad_axes"] =
        serde_json::json!([{ "frame": 2, "axis": "left_stick", "value": 0.5 }]);
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 3, "key": "w" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("'left_stick'"), "{msg}");
            assert!(msg.contains("did you mean"), "{msg}");
        }
        other => panic!("unknown gamepad axis must reject, got {other:?}"),
    }
}

/// Frame discipline: a button entry at or before the connect frame
/// races the engine's component insert (connect processed in
/// PreUpdate connect+1) and must reject naming the frames.
#[test]
fn gamepad_button_at_or_before_connect_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 5 }]);
    json["bot"]["gamepad_buttons"] = serde_json::json!([{ "frame": 5, "button": "south" }]);
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 6, "key": "w" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("gamepad_buttons at frame 5"), "{msg}");
            assert!(msg.contains("BEFORE"), "{msg}");
        }
        other => panic!("button at connect frame must reject, got {other:?}"),
    }
}

/// Inputs without a connect entry: events for an unconnected pad
/// are silently dropped by the engine — the loader must demand the
/// connect.
#[test]
fn gamepad_inputs_without_connect_reject() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["gamepad_buttons"] = serde_json::json!([{ "frame": 2, "button": "south" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("gamepad_connects"), "{msg}");
        }
        other => panic!("gamepad inputs without connect must reject, got {other:?}"),
    }
}

/// Past-the-run-end connect: fires on no frame (the same silent
/// no-op doctrine as the mouse lists).
#[test]
fn gamepad_connect_past_run_end_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 9999 }]);
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 1, "key": "w" }]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("run end"), "{msg}");
        }
        other => panic!("past-run-end connect must reject, got {other:?}"),
    }
}

/// Hoist inversion guard: a NON-passive chaos bot may script a full
/// pad script (connect + button + axis) — only the passive
/// combination rejects.
#[test]
fn non_passive_chaos_with_full_pad_script_loads() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 0 }]);
    json["bot"]["gamepad_buttons"] = serde_json::json!([{ "frame": 2, "button": "south" }]);
    json["bot"]["gamepad_axes"] =
        serde_json::json!([{ "frame": 4, "axis": "left_stick_x", "value": 0.5 }]);
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "non-passive chaos + gamepad script must load: {:?}",
        validate_scenario(&s)
    );
}

#[test]
fn passive_synthetic_keyboard_with_raw_surface_rejects() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["passive"] = serde_json::json!(true);
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": ["Space"], "mouse_buttons": [] });
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => {
            assert!(msg.contains("passive"), "{msg}");
            assert!(msg.contains("input surface"), "{msg}");
        }
        other => panic!("passive synthetic_keyboard + raw_surface must reject, got {other:?}"),
    }
}

/// Hoist inversion guard: the honesty guards fire ONLY on passive
/// scenarios — a NON-passive chaos bot declaring scripted mouse
/// clicks is a legal combination (the scripted mouse system
/// serves any bot type) and must keep loading. Pins the hoisted
/// guard's polarity against a future over-broad condition that
/// would push the rejection into legal territory, where only
/// slow runtime fixtures would notice.
#[test]
fn non_passive_chaos_with_mouse_clicks_loads() {
    let mut json = minimal_scenario("chaos");
    json["bot"]["mouse_clicks"] =
        serde_json::json!([{ "frame": 0, "button": "left", "x": 10.0, "y": 10.0 }]);
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "non-passive chaos + mouse_clicks must load: {:?}",
        validate_scenario(&s)
    );
}

/// Hoist inversion guard, surface side: a NON-passive
/// synthetic_keyboard bot declaring an (empty) raw_surface loads —
/// only the passive+surface contradiction rejects.
#[test]
fn non_passive_synthetic_keyboard_with_empty_surface_loads() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 0, "key": "w", "hold_frames": 1 }]);
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": [], "mouse_buttons": [] });
    let s = parse(json);
    assert!(
        validate_scenario(&s).is_ok(),
        "non-passive synthetic + empty surface must load: {:?}",
        validate_scenario(&s)
    );
}

/// `"oracles": []` parses to "run all" — the same meaning as `None`. A
/// user writing `[]` almost certainly intends "none", which is not
/// implemented. Until it is, the empty list must reject.
#[test]
fn rejects_empty_oracles_list() {
    let mut json = minimal_scenario("chaos");
    json["oracles"] = serde_json::json!([]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(_)) | Err(ScenarioError::NotImplemented(_)) => {}
        other => panic!("empty oracles list must not silently mean 'all': {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Explorer policy config
// ---------------------------------------------------------------------------

#[test]
fn explorer_policy_learned_is_accepted_and_non_explorer_rejects_it() {
    let mut explorer = minimal_scenario("explorer");
    explorer["bot"]["policy"] = serde_json::json!("learned");
    let explorer = parse(explorer);
    validate_scenario(&explorer).expect("explorer learned policy is valid");

    let mut scheduler = minimal_scenario("explorer");
    scheduler["bot"]["policy"] = serde_json::json!("scheduler");
    validate_scenario(&parse(scheduler)).expect("explicit scheduler is valid");

    let mut chaos = minimal_scenario("chaos");
    chaos["bot"]["policy"] = serde_json::json!("learned");
    let chaos = parse(chaos);
    let err = validate_scenario(&chaos).expect_err("chaos + learned must reject");
    assert!(
        err.to_string().contains("policy") && err.to_string().contains("explorer"),
        "{err}"
    );

    let mut unknown = minimal_scenario("explorer");
    unknown["bot"]["policy"] = serde_json::json!("omniscient");
    let err = serde_json::from_value::<Scenario>(unknown)
        .expect_err("unknown policy must fail strict deserialization");
    assert!(
        err.to_string().contains("omniscient")
            || err.to_string().contains("scheduler")
            || err.to_string().contains("learned"),
        "{err}"
    );
}

#[test]
fn bot_overrides_policy_applies_and_validates_on_non_explorer() {
    let overrides: bevy_playtest::params::ScenarioOverrides =
        serde_json::from_str(r#"{"bot_overrides":{"policy":"learned"}}"#).unwrap();
    let mut chaos = parse(minimal_scenario("chaos"));
    bevy_playtest::params::apply_bot_overrides(&mut chaos, overrides.bot_overrides.as_ref());
    assert_eq!(
        chaos.single_bot().policy,
        bevy_playtest::scenario::BotPolicy::Learned
    );
    let err = validate_scenario(&chaos).expect_err("override must be validated too");
    assert!(err.to_string().contains("explorer"), "{err}");

    let mut explorer = parse(minimal_scenario("explorer"));
    bevy_playtest::params::apply_bot_overrides(&mut explorer, overrides.bot_overrides.as_ref());
    validate_scenario(&explorer).expect("explorer override valid");
}
