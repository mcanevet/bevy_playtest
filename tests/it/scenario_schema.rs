use bevy_playtest::report::{BotType, CheckOp};
use bevy_playtest::scenario::{normalize_key_name, validate_scenario, Scenario, ScenarioError};

fn minimal_scenario(bot_type: &str) -> serde_json::Value {
    serde_json::json!({
        "bot": { "type": bot_type },
        "duration_s": 1.0,
    })
}

fn parse(json: serde_json::Value) -> Scenario {
    serde_json::from_value(json).expect("parse scenario")
}

#[test]
fn parses_minimal_explorer_scenario() {
    let s = parse(minimal_scenario("explorer"));
    assert_eq!(s.single_bot().bot_type, BotType::Explorer);
    assert_eq!(s.tps, 60);
    assert_eq!(s.duration_s, 1.0);
    assert!(s.simulated_time);
    assert!(s.single_threaded);
    validate_scenario(&s).expect("valid");
}

#[test]
fn rejects_zero_and_negative_duration() {
    for dur in [0.0, -1.0] {
        let mut json = minimal_scenario("explorer");
        json["duration_s"] = serde_json::json!(dur);
        let s = parse(json);
        match validate_scenario(&s) {
            Err(ScenarioError::Rejected(_)) => {}
            other => panic!("expected Rejected for duration {dur}, got {other:?}"),
        }
    }
    // NaN/inf are not representable in JSON; test the runtime float path.
    let mut s = parse(minimal_scenario("explorer"));
    s.duration_s = f32::NAN;
    assert!(matches!(
        validate_scenario(&s),
        Err(ScenarioError::Rejected(_))
    ));
    s.duration_s = f32::INFINITY;
    assert!(matches!(
        validate_scenario(&s),
        Err(ScenarioError::Rejected(_))
    ));
}

#[test]
fn rejects_dos_oversize_scenarios() {
    let mut json = minimal_scenario("explorer");
    json["tps"] = serde_json::json!(100_000);
    let s = parse(json);
    assert!(matches!(
        validate_scenario(&s),
        Err(ScenarioError::Rejected(_))
    ));

    let mut json = minimal_scenario("explorer");
    json["duration_s"] = serde_json::json!(10_000.0);
    let s = parse(json);
    assert!(matches!(
        validate_scenario(&s),
        Err(ScenarioError::Rejected(_))
    ));
}

#[test]
fn rejects_low_tps_distorting_dt() {
    let mut json = minimal_scenario("explorer");
    json["tps"] = serde_json::json!(2);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("max_delta"), "{err}");
}

#[test]
fn rejects_path_traversal_in_name() {
    let mut json = minimal_scenario("explorer");
    json["name"] = serde_json::json!("../../etc/passwd");
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("invalid"), "{err}");
}

#[test]
fn rejects_removed_bot_types_loudly() {
    // Unimplemented bot types are removed from the enum: they fail
    // deserialization with an unknown-variant error naming the type.
    for bot in [
        "pursuit",
        "planner",
        "custom",
        "synthetic_pointer",
        "replay",
        "chaos",
        "synthetic_keyboard",
    ] {
        let err = serde_json::from_value::<Scenario>(minimal_scenario(bot))
            .expect_err("removed bot type must not parse");
        assert!(
            err.to_string().contains(bot),
            "serde error must name the bot type '{bot}': {err}"
        );
    }
}

#[test]
fn rejects_liveness_off_loudly() {
    // The mode knob is not implemented; "off" must reject instead of
    // silently behaving like real_time (never a vacuous pass).
    let mut json = minimal_scenario("explorer");
    json["liveness"] = serde_json::json!({ "mode": "off", "timeout_s": 0.5 });
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::NotImplemented(msg)) => {
            assert!(msg.contains("liveness.mode"), "{msg}")
        }
        other => panic!("expected NotImplemented for liveness off, got {other:?}"),
    }
}

#[test]
fn rejects_oracles_selection_loudly() {
    // Oracle selection is not implemented; a populated list would
    // silently change nothing.
    let mut json = minimal_scenario("explorer");
    json["oracles"] = serde_json::json!(["finite_transforms"]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::NotImplemented(msg)) => {
            assert!(msg.contains("oracles"), "{msg}")
        }
        other => panic!("expected NotImplemented for oracles, got {other:?}"),
    }
}

#[test]
fn empty_oracles_list_rejects_like_any_selection() {
    // Oracle selection is not implemented at all: `[]` is as much a
    // selection as a populated list (and reads as "none" to a human
    // author). Any non-None oracles value must reject.
    let mut json = minimal_scenario("explorer");
    json["oracles"] = serde_json::json!([]);
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::NotImplemented(msg)) => assert!(msg.contains("oracles"), "{msg}"),
        other => panic!("expected NotImplemented for oracles: [], got {other:?}"),
    }
}

#[test]
fn accepts_real_time_liveness_mode() {
    let mut json = minimal_scenario("explorer");
    json["liveness"] = serde_json::json!({ "mode": "real_time", "timeout_s": 0.5 });
    let s = parse(json);
    validate_scenario(&s).expect("real_time mode is valid");
}

#[test]
fn rejects_unknown_fields() {
    let mut json = minimal_scenario("explorer");
    json["compare_golden"] = serde_json::json!("goldens/");
    let err = serde_json::from_value::<Scenario>(json).unwrap_err();
    assert!(err.to_string().contains("compare_golden"));
}

#[test]
fn rejects_duplicate_invariant_names() {
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "hp", "rule": "nodes_in_bounds" },
        { "name": "hp", "rule": "nodes_in_bounds" }
    ]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("duplicate invariant name"), "{err}");
}

#[test]
fn rejects_invariant_names_that_break_regression_lines() {
    // The name is the finding target, half of a regression-file line:
    // '#' starts a comment and a line break splits the line.
    for name in ["hp<=100 #boss", "two\nlines", "cr\r"] {
        let mut json = minimal_scenario("explorer");
        json["invariants"] = serde_json::json!([
            { "name": name, "rule": "nodes_in_bounds" }
        ]);
        let s = parse(json);
        let err = validate_scenario(&s).unwrap_err().to_string();
        assert!(err.contains("may not contain '#'"), "{name:?}: {err}");
    }
}

#[test]
fn rejects_entity_shaped_nodes_in_bounds_invariant_names() {
    // The invariant NAME is the finding's TARGET, and the sweep's
    // fingerprint layer canonicalizes entity-debug-shaped
    // nodes_in_bounds targets (and the literal "entity") to the
    // global oracle's canonical key. A name like "3v1" or "entity"
    // would collide: one regression-file line would silence the
    // authored invariant AND the global oracle's finding. Reject at
    // validation so the collision is unreachable.
    for name in ["3v1", "entity", "17v3", "0v0"] {
        let mut json = minimal_scenario("explorer");
        json["invariants"] = serde_json::json!([
            { "name": name, "rule": "nodes_in_bounds" }
        ]);
        let s = parse(json);
        let err = validate_scenario(&s).unwrap_err().to_string();
        assert!(
            err.contains("collide with the global oracle"),
            "name {name:?} must be rejected: {err}"
        );
    }
    // Sanity: the same names stay legal for component_check (its
    // rule string differs, so no canonicalization applies) and
    // ordinary bounds names stay legal.
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "3v1", "rule": "component_check", "target_selector": {"with_component": {"name": "Hp"}},
          "path": "current", "check": "le", "value": 100 },
        { "name": "arena_bounds", "rule": "nodes_in_bounds" }
    ]);
    let s = parse(json);
    validate_scenario(&s).expect("non-colliding names are legal");
}

#[test]
fn pairwise_separation_driver_needs_both_halves() {
    // Unlike stagnant_resource there is no 'resource' to default the
    // driver host to: declaring a driver means naming BOTH halves.
    for (field, other) in [
        ("driver_resource", "driver_path"),
        ("driver_path", "driver_resource"),
    ] {
        let mut json = pairwise_json(
            Some("Enemy"),
            serde_json::json!(0.5),
            serde_json::json!(1.0),
        );
        json["invariants"][0][field] = serde_json::json!("MatchClock");
        let errs = lint_errors(json);
        assert!(
            errs.iter()
                .any(|e| e.contains("both 'driver_resource' and 'driver_path'")),
            "{field} without {other}: {errs:?}"
        );
    }
    // Both halves together: the declaration is complete — lint is
    // clean (the rule is fully evaluated at run time now).
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    );
    json["invariants"][0]["driver_resource"] = serde_json::json!("MatchClock");
    json["invariants"][0]["driver_path"] = serde_json::json!("minutes");
    let errs = lint_errors(json);
    assert!(errs.is_empty(), "both halves + shape-valid: {errs:?}");
}

#[test]
fn pairwise_separation_rejects_a_rate_without_a_driver() {
    // The frame-clock default is seconds BY DEFINITION — accepting
    // a declared rate would mis-validate the soak fit in the
    // author's fake units and cross-contaminate the one-leaf-one-
    // rate join with an empty ("","") leaf key.
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    );
    json["invariants"][0]["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(json);
    assert!(
        errs.iter()
            .any(|e| e.contains("driver_units_per_second needs the driver declared")),
        "{errs:?}"
    );

    // The same rate WITH a declared driver is coherent (the fit
    // check judges it below).
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(50.0),
    );
    json["invariants"][0]["driver_resource"] = serde_json::json!("MatchClock");
    json["invariants"][0]["driver_path"] = serde_json::json!("minutes");
    json["invariants"][0]["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(json);
    assert!(
        errs.is_empty(),
        "fitting rate, complete declaration: {errs:?}"
    );
}

#[test]
fn pairwise_separation_declared_rate_must_fit_the_run() {
    // Same declared-rate fit arithmetic as stagnant_resource: a soak
    // the run can never elapse is unjudgeable, rejected at load.
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(600.0),
    );
    json["invariants"][0]["driver_resource"] = serde_json::json!("MatchClock");
    json["invariants"][0]["driver_path"] = serde_json::json!("minutes");
    json["invariants"][0]["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(json);
    assert!(
        errs.iter().any(|e| e.contains("exceeds the run duration")),
        "600 units at 10/s = 60s > 10s run: {errs:?}"
    );

    // A fitting rate passes the fit check — the declaration lints
    // clean end to end.
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(50.0),
    );
    json["invariants"][0]["driver_resource"] = serde_json::json!("MatchClock");
    json["invariants"][0]["driver_path"] = serde_json::json!("minutes");
    json["invariants"][0]["driver_units_per_second"] = serde_json::json!(10.0);
    let errs = lint_errors(json);
    assert!(
        errs.is_empty(),
        "fitting rate, complete declaration: {errs:?}"
    );
}

#[test]
fn rejects_custom_invariants_at_parse_time() {
    // "custom" is removed from InvariantRule: it fails deserialization
    // with an unknown-variant error.
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "phase", "rule": "custom" }
    ]);
    let err =
        serde_json::from_value::<Scenario>(json).expect_err("custom invariant must not parse");
    assert!(
        err.to_string().contains("custom"),
        "serde error must name the variant 'custom': {err}"
    );
}

// -----------------------------------------------------------------------
// forbidden_region grammar (the episode-tier no-go-zone oracle)
// -----------------------------------------------------------------------

fn pairwise_json(
    selector: Option<&str>,
    min_distance: serde_json::Value,
    window_s: serde_json::Value,
) -> serde_json::Value {
    let selector = match selector {
        Some(name) => serde_json::json!({ "with_component": { "name": name } }),
        None => serde_json::json!(null),
    };
    serde_json::json!({
        "bot": { "type": "explorer" },
        "duration_s": 10.0,
        "invariants": [{
            "name": "no_coincident_enemies",
            "rule": "pairwise_separation",
            "target_selector": selector,
            "min_distance": min_distance,
            "window_s": window_s,
        }],
    })
}

fn lint_errors(json: serde_json::Value) -> Vec<String> {
    use bevy_playtest::scenario::lint_scenario;
    let s = parse(json);
    lint_scenario(&s)
        .into_iter()
        .map(|e| e.to_string())
        .collect()
}

#[test]
fn pairwise_separation_parses_and_validates_clean() {
    // The full authoring surface is real: the parse succeeds, the
    // shape lint is clean, and validation accepts the scenario —
    // the episode recorder evaluates the rule at run time.
    let s = parse(pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    ));
    assert_eq!(s.invariants[0].min_distance, Some(0.5));
    let errs = lint_errors(pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    ));
    assert!(
        errs.is_empty(),
        "well-formed grammar must lint clean: {errs:?}"
    );
    validate_scenario(&s).expect("well-formed pairwise_separation validates");
}

#[test]
fn pairwise_separation_requires_a_component_selector() {
    // "all" is the deserialized absence of a selector: pairwising
    // every Transform in the world (walls, camera, UI) at n·(n−1)/2
    // pairs per frame (O(n²)) is
    // never what an author means.
    let errs = lint_errors(pairwise_json(
        None,
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    ));
    assert!(
        errs.iter()
            .any(|e| e.contains("pairwise_separation requires") && e.contains("target_selector")),
        "{errs:?}"
    );

    let errs = lint_errors(pairwise_json(
        Some("  "),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    ));
    assert!(
        errs.iter().any(|e| e.contains("name must be non-empty")),
        "{errs:?}"
    );
}

#[test]
fn pairwise_separation_requires_positive_min_distance() {
    for bad in [0.0, -1.0] {
        let errs = lint_errors(pairwise_json(
            Some("Enemy"),
            serde_json::json!(bad),
            serde_json::json!(1.0),
        ));
        assert!(
            errs.iter()
                .any(|e| e.contains("min_distance must be a finite number > 0")),
            "min_distance={bad}: {errs:?}"
        );
    }
    let errs = lint_errors(pairwise_json(
        Some("Enemy"),
        serde_json::json!(null),
        serde_json::json!(1.0),
    ));
    assert!(
        errs.iter()
            .any(|e| e.contains("pairwise_separation requires 'min_distance'")),
        "{errs:?}"
    );
}

#[test]
fn pairwise_separation_requires_a_soak_window() {
    // Instant-fire form (no window_s) is rejected at load: ε
    // semantics plus a soak is the rule's contract, and rejecting
    // the authoring mistake once is cheaper than a post-run
    // finding explaining fly-bys.
    let errs = lint_errors(pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(null),
    ));
    assert!(
        errs.iter()
            .any(|e| e.contains("pairwise_separation requires 'window_s'")),
        "{errs:?}"
    );

    for bad in [0.0, -2.0] {
        let errs = lint_errors(pairwise_json(
            Some("Enemy"),
            serde_json::json!(0.5),
            serde_json::json!(bad),
        ));
        assert!(
            errs.iter()
                .any(|e| e.contains("window_s must be a finite number > 0")),
            "window_s={bad}: {errs:?}"
        );
    }
}

#[test]
fn min_distance_and_cross_population_only_reject_on_non_pairwise_rules() {
    for rule in [
        "nodes_in_bounds",
        "component_check",
        "resource_check",
        "stagnant_resource",
        "tracks",
        "response",
        "dangling_entity_ref",
    ] {
        let mut json = minimal_scenario("explorer");
        json["invariants"] = serde_json::json!([{
            "name": "foreign",
            "rule": rule,
            "min_distance": 0.5,
            "cross_population_only": true,
        }]);
        let errs = lint_errors(json);
        assert!(
            errs.iter().any(|e| {
                e.contains("'min_distance'")
                    && e.contains("'cross_population_only'")
                    && e.contains("not supported by")
                    && e.contains("pairwise_separation only")
            }),
            "{rule}: {errs:?}"
        );
    }
}

#[test]
fn driver_units_per_second_and_bounds_reject_on_wrong_rules() {
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([{
        "name": "bounds",
        "rule": "nodes_in_bounds",
        "driver_units_per_second": 10.0,
    }]);
    let errs = lint_errors(json);
    assert!(
        errs.iter().any(|e| {
            e.contains("'driver_units_per_second'")
                && e.contains("not supported by nodes_in_bounds")
        }),
        "{errs:?}"
    );

    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([{
        "name": "tracks_bounds",
        "rule": "tracks",
        "leader_selector": { "with_component": { "name": "Leader" } },
        "follower_selector": { "with_component": { "name": "Follower" } },
        "leader_path": "translation.x",
        "follower_path": "translation.x",
        "tolerance": 0.1,
        "min_x": -1.0,
    }]);
    let errs = lint_errors(json);
    assert!(
        errs.iter().any(|e| e.contains("bounds")),
        "bounds on tracks must reject: {errs:?}"
    );
}

#[test]
fn pairwise_separation_rejects_foreign_fields() {
    // Rule-exclusive fields silently accepted = the reserved-field
    // hole the schema lint exists to close.
    for (field, value) in [
        ("check", serde_json::json!("le")),
        ("value", serde_json::json!(100)),
        ("path", serde_json::json!("translation.z")),
        ("resource", serde_json::json!("Scoreboard")),
        ("min_x", serde_json::json!(-900.0)),
        ("max_z", serde_json::json!(900.0)),
    ] {
        let mut json = pairwise_json(
            Some("Enemy"),
            serde_json::json!(0.5),
            serde_json::json!(1.0),
        );
        json["invariants"][0][field] = value;
        let errs = lint_errors(json);
        assert!(
            errs.iter()
                .any(|e| e.contains("pairwise_separation does not use")),
            "{field}: {errs:?}"
        );
    }
    // eventually_s is rejected by the GENERIC eventually-mode check
    // (one defect, one error) — assert that message, not a
    // pairwise-specific one.
    let mut json = pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(1.0),
    );
    json["invariants"][0]["eventually_s"] = serde_json::json!(2.0);
    let errs = lint_errors(json);
    assert!(
        errs.iter()
            .any(|e| e.contains("eventually mode is only supported")),
        "{errs:?}"
    );
}

#[test]
fn key_normalization_common_forms() {
    assert_eq!(normalize_key_name("space"), Some("Space"));
    assert_eq!(normalize_key_name("SPACE"), Some("Space"));
    assert_eq!(normalize_key_name("w"), Some("KeyW"));
    assert_eq!(normalize_key_name("KeyW"), Some("KeyW"));
    assert_eq!(normalize_key_name("keyw"), Some("KeyW"));
    assert_eq!(normalize_key_name("5"), Some("Digit5"));
    assert_eq!(normalize_key_name("Digit5"), Some("Digit5"));
    assert_eq!(normalize_key_name("up"), Some("ArrowUp"));
    assert_eq!(normalize_key_name("arrowdown"), Some("ArrowDown"));
    assert_eq!(normalize_key_name("shift"), Some("ShiftLeft"));
    assert_eq!(normalize_key_name("ctrl"), Some("ControlLeft"));
    assert_eq!(normalize_key_name("qwerty"), None);
    assert_eq!(normalize_key_name("f13"), None);
    assert_eq!(normalize_key_name(""), None);
}

#[test]
fn scripted_requires_valid_keys() {
    let mut json = minimal_scenario("scripted");
    json["bot"]["key_presses"] = serde_json::json!([
        { "frame": 0, "key": "space", "hold_frames": 2 },
        { "frame": 10, "key": "spce" }
    ]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("spce"), "{err}");
    assert!(err.contains("did you mean"), "{err}");
}

#[test]
fn scripted_requires_nonempty() {
    let s = parse(minimal_scenario("scripted"));
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("non-empty"), "{err}");
}

#[test]
fn scripted_accepts_mouse_only() {
    // `mouse_clicks` is documented as orthogonal to the bot type: a
    // scripted scenario with clicks but no key presses is valid.
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_clicks"] =
        serde_json::json!([{ "frame": 0, "button": "left", "x": 10.0, "y": 10.0 }]);
    let s = parse(json);
    validate_scenario(&s).unwrap();
}

#[test]
fn mouse_button_normalization_common_forms() {
    use bevy_playtest::scenario::normalize_mouse_button_name;
    assert_eq!(normalize_mouse_button_name("left"), Some("Left"));
    assert_eq!(normalize_mouse_button_name("LEFT"), Some("Left"));
    assert_eq!(normalize_mouse_button_name("Right"), Some("Right"));
    assert_eq!(normalize_mouse_button_name("middle"), Some("Middle"));
    assert_eq!(normalize_mouse_button_name("back"), Some("Back"));
    assert_eq!(normalize_mouse_button_name("Forward"), Some("Forward"));
    assert_eq!(normalize_mouse_button_name("side"), None);
    assert_eq!(normalize_mouse_button_name(""), None);
}

#[test]
fn mouse_clicks_require_valid_buttons() {
    let mut json = minimal_scenario("explorer");
    json["bot"]["mouse_clicks"] = serde_json::json!([
        { "frame": 0, "button": "left", "x": 100.0, "y": 50.0 },
        { "frame": 10, "button": "lift" }
    ]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("lift"), "{err}");
    assert!(err.contains("did you mean"), "{err}");
}

#[test]
fn mouse_clicks_reject_zero_hold() {
    let mut json = minimal_scenario("explorer");
    json["bot"]["mouse_clicks"] =
        serde_json::json!([{ "frame": 0, "button": "left", "hold_frames": 0 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("hold_frames"), "{err}");
}

#[test]
fn mouse_clicks_default_hold_and_position() {
    // Minimal click: frame + button only; position defaults to absent
    // (click in place), hold to 1 frame.
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_clicks"] = serde_json::json!([{ "frame": 3, "button": "right" }]);
    let s: Scenario = serde_json::from_value(json).unwrap();
    assert_eq!(s.single_bot().mouse_clicks.len(), 1);
    assert_eq!(s.single_bot().mouse_clicks[0].frame, 3);
    assert_eq!(s.single_bot().mouse_clicks[0].button, "right");
    // Absent position = click-in-place (B2): no
    // teleport, no cursor events — the click fires wherever the
    // harness cursor already is.
    assert_eq!(s.single_bot().mouse_clicks[0].x, None);
    assert_eq!(s.single_bot().mouse_clicks[0].y, None);
    assert_eq!(s.single_bot().mouse_clicks[0].hold_frames, 1);
    validate_scenario(&s).unwrap();
}

#[test]
fn mouse_motion_defaults_and_parses() {
    // Minimal motion: frame + deltas only; repeat defaults to 1
    // frame. Motion alone satisfies the scripted non-empty
    // check (orthogonal input channel, same doctrine as clicks).
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_motion"] = serde_json::json!([{ "frame": 3, "dx": 10.0, "dy": -5.0 }]);
    let s: Scenario = serde_json::from_value(json).unwrap();
    assert_eq!(s.single_bot().mouse_motion.len(), 1);
    assert_eq!(s.single_bot().mouse_motion[0].frame, 3);
    assert_eq!(s.single_bot().mouse_motion[0].dx, Some(10.0));
    assert_eq!(s.single_bot().mouse_motion[0].dy, Some(-5.0));
    assert_eq!(s.single_bot().mouse_motion[0].repeat_frames, 1);
    validate_scenario(&s).expect("motion-only synthetic bot is valid");
}

#[test]
fn mouse_motion_rejects_zero_repeat() {
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_motion"] =
        serde_json::json!([{ "frame": 0, "dx": 1.0, "dy": 0.0, "repeat_frames": 0 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("repeat_frames"), "{err}");
}

#[test]
fn mouse_motion_rejects_non_finite_deltas() {
    // serde_json::json! cannot express NaN literally, but arbitrary
    // precision / non-standard sources can deliver huge exponents
    // that overflow f32 to infinity — the finiteness guard is what
    // stands between them and poisoned cursor arithmetic.
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_motion"] =
        serde_json::json!([{ "frame": 0, "dx": 1.0e40, "dy": 0.0, "repeat_frames": 5 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("finite"), "{err}");
}

#[test]
fn mouse_motion_rejects_entry_past_run_end() {
    // duration_s 1.0 at the default tps 60 → 60 ticks, so frame 60
    // starts at/past the run end and would apply on no frame — the
    // same silent no-op zero-repeat guards against. Also covers the
    // driver's window-bound arithmetic with huge frames: the
    // rejection keeps author-controlled u64s out of it entirely.
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_motion"] = serde_json::json!([{ "frame": 60, "dx": 1.0, "dy": 0.0 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("silent"), "{err}");

    // The extreme end of the same class: u64::MAX would have
    // overflowed the driver's `frame + repeat_frames` bound before
    // the saturating_add fix; the validation now keeps such entries
    // out of the driver entirely.
    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_motion"] =
        serde_json::json!([{ "frame": u64::MAX, "dx": 1.0, "dy": 0.0, "repeat_frames": u64::MAX }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("silent"), "{err}");
}

#[test]
fn scripted_inputs_reject_frames_past_run_end_and_release_overflow() {
    let mut json = minimal_scenario("scripted");
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 60, "key": "Space" }]);
    let err = validate_scenario(&parse(json)).unwrap_err().to_string();
    assert!(err.contains("run end") && err.contains("silent"), "{err}");

    let mut json = minimal_scenario("scripted");
    json["bot"]["mouse_clicks"] = serde_json::json!([{ "frame": 60 }]);
    let err = validate_scenario(&parse(json)).unwrap_err().to_string();
    assert!(err.contains("run end") && err.contains("silent"), "{err}");

    for (field, value) in [
        (
            "key_presses",
            serde_json::json!([{ "frame": 5, "key": "Space", "hold_frames": u64::MAX }]),
        ),
        (
            "mouse_clicks",
            serde_json::json!([{ "frame": 5, "hold_frames": u64::MAX }]),
        ),
        (
            "gamepad_buttons",
            serde_json::json!([{ "frame": 5, "button": "south", "hold_frames": u64::MAX }]),
        ),
    ] {
        let mut json = minimal_scenario("scripted");
        if field == "gamepad_buttons" {
            json["bot"]["gamepad_connects"] = serde_json::json!([{ "frame": 0 }]);
        }
        json["bot"][field] = value;
        let err = validate_scenario(&parse(json)).unwrap_err().to_string();
        assert!(err.contains("release frame overflows"), "{field}: {err}");
    }

    // A hold crossing the exclusive run end is legal (held until end),
    // while a press on the final frame with the default hold loads.
    let mut json = minimal_scenario("scripted");
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 59, "key": "Space" }]);
    json["bot"]["mouse_clicks"] = serde_json::json!([{ "frame": 59 }]);
    validate_scenario(&parse(json)).expect("final-frame press with hold 1 is valid");
}

#[test]
fn multi_bot_key_press_frames_are_validated_for_every_member() {
    let mut json = minimal_scenario("scripted");
    json.as_object_mut().unwrap().remove("bot");
    json["bots"] = serde_json::json!([
        { "type": "scripted", "key_presses": [{ "frame": 5, "key": "KeyW" }] },
        { "type": "scripted", "key_presses": [{ "frame": 60, "key": "KeyD" }] }
    ]);
    let err = validate_scenario(&parse(json)).unwrap_err().to_string();
    assert!(err.contains("bots entry 1"), "{err}");
    assert!(err.contains("run end"), "{err}");
}

#[test]
fn explorer_surface_checks() {
    // Unknown key rejected.
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": ["qwerty"] });
    let s = parse(json);
    match validate_scenario(&s) {
        Err(ScenarioError::Rejected(msg)) => assert!(msg.contains("key"), "{msg}"),
        other => panic!("unknown explorer key must reject: {other:?}"),
    }
    // All-empty surface rejected (unless passive).
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": [], "mouse_buttons": [] });
    let s = parse(json);
    assert!(
        matches!(validate_scenario(&s), Err(ScenarioError::Rejected(_))),
        "an empty explorer surface is a vacuous run"
    );
    // Unknown mouse button rejected too.
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": ["w"], "mouse_buttons": ["midle"] });
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("midle"), "{err}");
}

#[test]
fn raw_surface_pads_validate_and_round_trip() {
    // Explicit pads accepted (buttons and axes).
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({
        "keys": ["KeyN"], "mouse_buttons": [], "pads": ["south", "left_stick_x"]
    });
    let s: Scenario = serde_json::from_value(json).unwrap();
    let surface = s.single_bot().raw_surface.clone().unwrap();
    assert_eq!(
        surface.pads.as_deref(),
        Some(&["south".to_string(), "left_stick_x".to_string()][..])
    );
    validate_scenario(&s).unwrap();
    let json = serde_json::to_string(&surface).unwrap();
    assert!(json.contains("pads"), "{json}");
    // Unknown pad name rejects with a suggestion.
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({
        "keys": ["KeyN"], "mouse_buttons": [], "pads": ["suth"]
    });
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("suth"), "{err}");
    // Omitted pads stays omitted when written back out.
    let surface: bevy_playtest::scenario::RawSurface =
        serde_json::from_str(r#"{"keys": ["KeyN"]}"#).unwrap();
    assert!(surface.pads.is_none());
    let json = serde_json::to_string(&surface).unwrap();
    assert!(!json.contains("pads"), "{json}");
}

#[test]
fn explorer_bot_rejects_scripted_input_lists() {
    let mut json = minimal_scenario("explorer");
    json["bot"]["key_presses"] = serde_json::json!([{ "frame": 0, "key": "w", "hold_frames": 1 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(
        err.contains("explorer") && err.contains("scripted"),
        "the explorer rejection must be clear: {err}"
    );
}

#[test]
fn explorer_surface_mouse_buttons_must_be_known() {
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] =
        serde_json::json!({ "keys": ["w", "space"], "mouse_buttons": ["left", "midle"] });
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("midle"), "{err}");
    assert!(err.contains("did you mean"), "{err}");
}

#[test]
fn raw_surface_defaults_include_mouse_buttons() {
    // An explicit-but-empty raw_surface object takes the serde field
    // defaults: default key set + all three primary buttons (both halves
    // of the explorer bot default on).
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({});
    let s: Scenario = serde_json::from_value(json).unwrap();
    let surface = s
        .single_bot()
        .raw_surface
        .clone()
        .expect("raw_surface present");
    assert!(surface.keys.is_none(), "omitted keys stay undeclared");
    assert_eq!(
        surface.mouse_buttons,
        vec![
            "Left".to_string(),
            "Right".to_string(),
            "Middle".to_string()
        ]
    );
    validate_scenario(&s).unwrap();
}

/// Mouse-only explorer: an explicitly empty `keys` list opts out of explorer
/// keys while keeping explorer clicks — the inverse of the documented
/// `mouse_buttons: []` click opt-out.
#[test]
fn mouse_only_explorer_surface_is_valid() {
    let mut json = minimal_scenario("explorer");
    json["bot"]["raw_surface"] = serde_json::json!({ "keys": [] });
    let s: Scenario = serde_json::from_value(json).unwrap();
    let surface = s
        .single_bot()
        .raw_surface
        .clone()
        .expect("raw_surface present");
    assert_eq!(
        surface.keys.as_deref(),
        Some(&[][..]),
        "keys explicitly emptied"
    );
    assert_eq!(surface.mouse_buttons.len(), 3, "mouse defaults retained");
    validate_scenario(&s).unwrap();
}

#[test]
fn check_op_boundary_semantics() {
    // "overall<0 iff fail" must hold at exact boundaries.
    assert!(CheckOp::Le.holds(10.0, 10.0));
    assert!(!CheckOp::Lt.holds(10.0, 10.0));
    assert!(CheckOp::Ge.holds(10.0, 10.0));
    assert!(!CheckOp::Gt.holds(10.0, 10.0));
    assert!(CheckOp::Equals.holds(10.0, 10.0));
    // Approx equality: large finite floats.
    assert!(CheckOp::Equals.holds(1e15, 1e15 + 1.0));
    // Non-finite values never compare equal to a finite threshold.
    assert!(!CheckOp::Equals.holds(f64::INFINITY, 42.0));
    assert!(!CheckOp::Equals.holds(f64::NAN, f64::NAN));
}

#[test]
fn roundtrips_through_serde() {
    let json = serde_json::json!({
        "name": "basic-suite",
        "bot": { "type": "explorer", "seed": 7 },
        "tps": 30,
        "duration_s": 5.0,
        "invariants": [
            { "name": "bounds", "rule": "nodes_in_bounds", "min_x": -100.0, "max_x": 100.0 }
        ]
    });
    let s: Scenario = serde_json::from_value(json).unwrap();
    let out = serde_json::to_value(&s).unwrap();
    let s2: Scenario = serde_json::from_value(out).unwrap();
    assert_eq!(s.single_bot().seed, s2.single_bot().seed);
    assert_eq!(s.invariants.len(), s2.invariants.len());
}

#[test]
fn target_selector_all_parses() {
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "bounds", "rule": "nodes_in_bounds", "target_selector": "all",
          "min_x": -1.0, "max_x": 1.0 }
    ]);
    let s = parse(json);
    assert_eq!(
        s.invariants[0].target_selector,
        Some(bevy_playtest::report::TargetSelector::All)
    );
}

#[test]
fn target_selector_unknown_rejects() {
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "b", "rule": "nodes_in_bounds", "target_selector": "al" }
    ]);
    let err = serde_json::from_value::<Scenario>(json).unwrap_err();
    assert!(err.to_string().contains("al"), "{err}");
}

#[test]
fn target_selector_gameplay_now_rejects() {
    // The `gameplay` selector was removed with the Gameplay marker:
    // scenarios using it must fail loudly rather than silently degrade.
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "b", "rule": "nodes_in_bounds", "target_selector": "gameplay" }
    ]);
    let err = serde_json::from_value::<Scenario>(json).unwrap_err();
    assert!(err.to_string().contains("gameplay"), "{err}");
}

#[test]
fn legacy_targets_field_now_rejects() {
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "b", "rule": "nodes_in_bounds", "targets": ["a"] }
    ]);
    let err = serde_json::from_value::<Scenario>(json).unwrap_err();
    assert!(err.to_string().contains("unknown field"), "{err}");
}

#[test]
fn target_selector_named_rejects_at_parse() {
    // named targets are roadmap: not a variant, so any form of it fails
    // deserialization loudly rather than silently degrading.
    let mut json = minimal_scenario("explorer");
    json["invariants"] = serde_json::json!([
        { "name": "b", "rule": "nodes_in_bounds", "target_selector": "named" }
    ]);
    let err = serde_json::from_value::<Scenario>(json).unwrap_err();
    assert!(err.to_string().contains("named"), "{err}");
}

#[test]
fn verify_replay_defaults_false_and_parses() {
    let s: Scenario =
        serde_json::from_str(r#"{"bot":{"type":"explorer","seed":1},"duration_s":1.0,"tps":60}"#)
            .unwrap();
    assert!(!s.verify_replay);

    let s: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":1},"duration_s":1.0,"tps":60,
            "verify_replay":true}"#,
    )
    .unwrap();
    assert!(s.verify_replay);
}

// ---------------------------------------------------------------------------
// derived_transform_consistency — the authoring grammar (slice 2, part 1)
// ---------------------------------------------------------------------------

#[test]
fn pairwise_frame_clock_window_must_fit_the_run() {
    // Same hole, same fix, for the sibling episode-fold rule.
    let errs = lint_errors(pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(20.0),
    ));
    assert!(
        errs.iter().any(|e| e.contains("exceeds the run duration")),
        "20s soak against a 10s run: {errs:?}"
    );
    let errs = lint_errors(pairwise_json(
        Some("Enemy"),
        serde_json::json!(0.5),
        serde_json::json!(10.0),
    ));
    assert!(errs.is_empty(), "window == duration is judgeable: {errs:?}");
}

#[test]
fn rejects_liveness_timeout_beyond_duration_or_overflow() {
    // Explicitly the 1e30 hazard: rejected before any seconds->ticks cast.
    let mut s = parse(minimal_scenario("explorer"));
    s.liveness.timeout_s = 1e30;
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(
        err.contains("liveness.timeout_s") || err.contains("duration_s"),
        "1e30 timeout must reject: {err}"
    );

    // A finite timeout larger than duration_s is rejected.
    let mut json = minimal_scenario("explorer");
    json["duration_s"] = serde_json::json!(1.0);
    json["liveness"] = serde_json::json!({ "timeout_s": 2.0 });
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("exceeds duration_s"), "{err}");

    // Overflow boundaries for checked seconds->ticks conversion.
    for timeout in [f32::MAX, 1e30] {
        let mut s = parse(minimal_scenario("explorer"));
        s.duration_s = 3_600.0;
        s.tps = 1_000;
        s.liveness.timeout_s = timeout;
        let err = validate_scenario(&s).unwrap_err().to_string();
        assert!(
            err.contains("liveness.timeout_s") || err.contains("ticks"),
            "overflow boundary {timeout} must reject: {err}"
        );
    }
}

#[test]
fn schedule_shuffle_seed_requires_single_threaded() {
    let mut json = minimal_scenario("explorer");
    json["single_threaded"] = serde_json::json!(false);
    json["schedule_shuffle_seed"] = serde_json::json!(7);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("single_threaded"), "{err}");

    // Default single_threaded: true accepts it.
    let mut json = minimal_scenario("explorer");
    json["schedule_shuffle_seed"] = serde_json::json!(7);
    let s = parse(json);
    validate_scenario(&s).expect("shuffle with single_threaded true is valid");
}

#[test]
fn rejects_subframe_liveness_timeout() {
    let mut json = minimal_scenario("explorer");
    json["duration_s"] = serde_json::json!(1.0);
    json["tps"] = serde_json::json!(60);
    json["liveness"] = serde_json::json!({ "timeout_s": 0.001 });
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(
        err.contains("shorter than one frame"),
        "sub-frame timeout must reject: {err}"
    );
}

#[test]
fn timeout_bound_applies_unconditionally_and_roundtrips() {
    // Programmatic field assignment must be rejected even after parsing.
    let s = parse(minimal_scenario("explorer"));
    assert!(validate_scenario(&s).is_ok());
    let mut mutated = s;
    mutated.liveness.timeout_s = 10.0;
    let err = validate_scenario(&mutated).unwrap_err().to_string();
    assert!(err.contains("exceeds duration_s"), "{err}");

    // Default timeout is normalized to the run duration when omitted, so
    // serialization round-trips remain valid and effective <= duration.
    let mut json = minimal_scenario("explorer");
    json["duration_s"] = serde_json::json!(0.2);
    let s = parse(json);
    assert!(s.liveness.timeout_s <= s.duration_s);
    validate_scenario(&s).expect("normalized default valid");
    let wire = serde_json::to_string(&s).unwrap();
    let round: Scenario = serde_json::from_str(&wire).unwrap();
    assert_eq!(round.liveness.timeout_s, s.liveness.timeout_s);
    validate_scenario(&round).expect("round-trip valid");

    // Lengthening duration keeps the historical 2.0 default.
    let mut json = minimal_scenario("explorer");
    json["duration_s"] = serde_json::json!(5.0);
    let s = parse(json);
    assert_eq!(s.liveness.timeout_s, 2.0);
    validate_scenario(&s).expect("default valid on long run");
}

#[cfg(not(feature = "ensure"))]
#[test]
fn ensure_section_rejects_when_quarantined_feature_is_off() {
    let mut json = minimal_scenario("explorer");
    json["ensure"] = serde_json::json!({"entries":[{"name":"x","op":{"resource":{
        "resource":"Whatever","value":{}}}}]});
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(
        err.contains("`ensure` feature") && err.contains("quarantined"),
        "default build must reject ensure with the opt-in feature reason: {err}"
    );
}

#[cfg(not(feature = "screen"))]
#[test]
fn captures_reject_when_quarantined_screen_feature_is_off() {
    let mut json = minimal_scenario("explorer");
    json["captures"] = serde_json::json!([{"tag":"shot","frame":0}]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(
        err.contains("`screen` feature"),
        "default build must reject captures with the opt-in feature reason: {err}"
    );
}
