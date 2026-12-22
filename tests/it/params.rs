//! Integration tests for the parameterized-scenario axis (params,
//! presets, bot_overrides): the raw-JSON substitution seam, the
//! external-layer env contract, and the report's anti-false-
//! confidence provenance stamp.
//!
//! The battery-driven test exercises the FULL chain: parent
//! `params_override` → child `BEVY_PLAYTEST_PARAMS` → load-time
//! substitution → strict deserialization → `effective_params` on
//! the report — one member of a parameterized fleet is
//! reproducible from its own report.

use crate::common;
use bevy_playtest::battery::{run_with_config, BatteryConfig, BatteryError};
use bevy_playtest::scenario::{
    parse_env_params, prepare, register_preset, Preset, ScenarioOverrides,
};

/// A minimal scenario file that substitutes: the bot seed is a
/// parameterized slot.
const PARAMETERIZED_SCENARIO: &str = r#"{
    "bot": {"type": "explorer", "seed": "{{member_seed}}"},
    "duration_s": 0.1,
    "tps": 60,
    "name": "fleet-member-{{index}}",
    "params": {"member_seed": 11, "index": 3}
}"#;

#[test]
fn battery_params_override_flows_to_report_effective_params() {
    // The external layer (a battery parent overriding one fleet
    // member's seed without touching the scenario file) tops the
    // document params, and the report discloses the full merged
    // picture with per-key provenance.
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(&scenario, PARAMETERIZED_SCENARIO).unwrap();

    let overrides: ScenarioOverrides =
        serde_json::from_str(r#"{"params":{"member_seed": 99}}"#).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .expect("parameterized run completes");

    let eff = report.effective_params.expect("run was parameterized");
    assert_eq!(eff.preset, None);
    // The external layer won the member_seed key...
    assert_eq!(
        eff.sources["member_seed"],
        bevy_playtest::scenario::ParamSource::External
    );
    assert_eq!(eff.params["member_seed"], serde_json::json!(99));
    // ...while the document's own index key stayed scenario-sourced.
    assert_eq!(
        eff.sources["index"],
        bevy_playtest::scenario::ParamSource::Scenario
    );
}

#[test]
fn battery_bot_overrides_stamp_the_report() {
    // bot_overrides travel in the same external payload, apply
    // after deserialization, and are recorded verbatim.
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(&scenario, PARAMETERIZED_SCENARIO).unwrap();

    let overrides: ScenarioOverrides =
        serde_json::from_str(r#"{"bot_overrides":{"passive": true}}"#).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .expect("parameterized run completes");

    let eff = report.effective_params.expect("run was parameterized");
    let bot = eff.bot_overrides.expect("bot_overrides recorded");
    assert_eq!(bot.passive, Some(true));
}

#[test]
fn builtin_scenario_applies_external_bot_overrides_seed_in_child_and_summary() {
    let _slot = common::run_slot();
    struct RestoreDetrng;
    impl Drop for RestoreDetrng {
        fn drop(&mut self) {
            // SAFETY: test env mutation, serialized by the run slot.
            unsafe { std::env::remove_var(bevy_playtest::battery::ENV_DETRNG_ENABLE) };
        }
    }
    let _restore_detrng = RestoreDetrng;
    // The determinism shim is opt-in; enable it for this seed-stamping pin.
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_DETRNG_ENABLE, "1") };
    let overrides = parse_env_params(r#"{"bot_overrides":{"seed":77}}"#).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "smoke".to_string(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .expect("builtin smoke with bot_overrides completes");
    assert_eq!(report.effective_seeds, vec![77]);
    let randomness = report.randomness.as_deref().unwrap_or("");
    assert!(
        randomness.contains("seed 77"),
        "detrng must use the effective override seed: {randomness}"
    );
    let eff = report.effective_params.expect("override stamped");
    assert_eq!(eff.bot_overrides.and_then(|b| b.seed), Some(77));
    let report_path = std::path::PathBuf::from(
        report
            .battery_report_path
            .as_deref()
            .expect("summary artifact path present"),
    );
    let summary_path = report_path.with_file_name("summary.md");
    let summary = std::fs::read_to_string(&summary_path).unwrap();
    assert!(summary.contains("seeds: 77"), "{summary}");

    // Control: the same effective seed supplied through ENV_SEED must
    // produce the same bot draws; a child that ignored bot_overrides
    // would still run the builtin default seed 42 and diverge here.
    let control = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "smoke".to_string(),
        timeout_secs: 60,
        seed_override: Some(77),
        params_override: None,
    })
    .expect("builtin smoke with seed_override completes");
    assert_eq!(report.effective_seeds, control.effective_seeds);
    assert_eq!(
        serde_json::to_value(&report.action_log).unwrap(),
        serde_json::to_value(&control.action_log).unwrap()
    );
    for path in [
        report_path,
        std::path::PathBuf::from(control.battery_report_path.unwrap()),
    ] {
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn parameterized_scenario_file_reports_effective_seed_through_loader_seam() {
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_seed_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(
        &scenario,
        r#"{
            "preset": "spatial_bracket",
            "params": {"member_seed": 13, "index": 2},
            "bot": {"type": "explorer", "seed": "{{member_seed}}"},
            "duration_s": 0.1,
            "tps": 60,
            "name": "fleet-{{index}}"
        }"#,
    )
    .unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: None,
    })
    .expect("parameterized scenario completes");
    assert_eq!(report.effective_seeds, vec![13]);
    let report_path = std::path::PathBuf::from(report.battery_report_path.unwrap());
    let summary = std::fs::read_to_string(report_path.with_file_name("summary.md")).unwrap();
    assert!(summary.contains("seeds: 13"), "{summary}");
    if let Some(dir) = report_path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn battery_rejects_unknown_preset_in_layer() {
    // The external layer naming a nonexistent preset is a loud
    // CONFIG_ERROR (exit 3) in the child: no report is written,
    // the battery surfaces NoReport/Spawn-style failure. Strict
    // contract: a typo'd preset believed to have run is the worst
    // repro failure mode.
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(&scenario, PARAMETERIZED_SCENARIO).unwrap();

    let overrides: ScenarioOverrides =
        serde_json::from_str(r#"{"preset":"no_such_preset"}"#).unwrap();
    let err = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .unwrap_err();
    // Since the rejection-skeleton slice (B3, roundtable v0.25) the
    // exit-3 child WRITES its rejection to a report artifact, and
    // the battery classifies it as the distinct `ConfigRejected`
    // infrastructure error carrying the skeleton's reason — strictly
    // stronger than the old `NoReport` (which inferred from a
    // missing file). The strict doctrine is unchanged: a typo'd
    // preset believed to have run is the worst repro failure mode,
    // so `Ok(report)` continues to mean "the game ran".
    match err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(reason.contains("no_such_preset"), "{reason}");
        }
        other => panic!("expected ConfigRejected, got {other}"),
    }
}

#[test]
fn battery_rejects_legacy_bot_overrides_explore_with_migration_message() {
    // Legacy `{"bot_overrides":{"explore":true}}` must reach the
    // ConfigRejected path (exit 3) with the migration pointer, not a
    // bare serde unknown-field error.
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_explore_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(&scenario, PARAMETERIZED_SCENARIO).unwrap();

    let overrides = parse_env_params(r#"{"bot_overrides":{"explore":true}}"#).unwrap();
    let err = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .unwrap_err();
    match err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(reason.contains("bot_overrides.explore"), "{reason}");
            assert!(reason.contains("\"explorer\""), "{reason}");
        }
        other => panic!("expected ConfigRejected, got {other}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn battery_builtin_literal_rejects_legacy_bot_overrides_explore() {
    // Builtin scenario literals (smoke/battery) must validate
    // bot_overrides too: legacy explore rejects with the migration
    // message and config error (exit 3) before running anything.
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_builtin_explore_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let overrides = parse_env_params(r#"{"bot_overrides":{"explore":true}}"#).unwrap();
    let err = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "battery".to_string(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
    })
    .unwrap_err();
    match err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(reason.contains("bot_overrides.explore"), "{reason}");
            assert!(reason.contains("\"explorer\""), "{reason}");
        }
        other => panic!("expected ConfigRejected, got {other}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_env_layer_is_strict_about_unknown_fields() {
    // deny_unknown_fields on the wire shape: a typo'd key rejects,
    // never silently ignored.
    let err = parse_env_params(r#"{"seeds": [1]}"#).unwrap_err();
    assert!(err.contains("unknown field"), "{err}");
}

#[test]
fn registered_preset_via_api_contributates_lowest_layer() {
    // register_preset + prepare: a game-registered bundle seeds
    // keys below the document's own params.
    bevy_playtest::scenario::clear_registered_presets();
    register_preset(Preset {
        name: "it_game_preset".into(),
        meaning: "integration-test bundle".into(),
        params: [("hp_target".to_string(), serde_json::json!(120))]
            .into_iter()
            .collect(),
    });
    // Params VALUES are not themselves substituted (the map is
    // extracted before substitution runs) — the doc body is the
    // only token surface.
    let doc = serde_json::json!({
        "x": "{{hp_target}}",
        "y": "{{own}}",
        "preset": "it_game_preset",
        "params": {"own": 7}
    });
    let prepared = prepare(doc, &ScenarioOverrides::default()).expect("prepares");
    assert_eq!(prepared.document["x"], serde_json::json!(120));
    let eff = prepared.effective.unwrap();
    assert_eq!(
        eff.sources["hp_target"],
        bevy_playtest::scenario::ParamSource::Preset
    );
    bevy_playtest::scenario::clear_registered_presets();
}

// The two battery-driven tests spawn real game binaries; in the
// it-suite they share the serial run-slot machinery with the
// other subprocess tests via `common::run_slot()` where present.
// (Kept off here: params tests use distinct temp dirs and env
// payloads, and the harness strips stray env vars per child.)

// ---------------------------------------------------------------------------
// battery_explore_captures: the free-walkthrough knob's external
// parameter channel (the scenario-free activation path).
// ---------------------------------------------------------------------------

#[test]
fn battery_explore_captures_env_flows_to_report_provenance() {
    // The full chain for the knob: parent env -> child ENV_PARAMS ->
    // builtin battery literal applies it -> effective_params stamps
    // the provenance so the run is reproducible from its own report.
    // (Landing actual PNGs is GPU territory — the captures_runtime
    // suite owns that; this twin pins the WIRING and provenance.)
    let _slot = common::run_slot();
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: test env mutation, serialized by the run slot.
            unsafe { std::env::remove_var(bevy_playtest::battery::ENV_EXPLORE_CAPTURES) };
        }
    }
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_EXPLORE_CAPTURES, "2") };
    let _restore = Restore;
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_explore_env_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "battery".to_string(),
        timeout_secs: 120,
        seed_override: None,
        params_override: None,
    })
    .expect("battery run with the knob completes");
    let eff = report.effective_params.expect("run was parameterized");
    assert_eq!(
        eff.sources.get("battery_explore_captures"),
        Some(&bevy_playtest::scenario::ParamSource::External),
        "the knob must stamp External provenance: {:?}",
        eff.sources
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn battery_rejects_unknown_builtin_param_and_bad_knob_values() {
    // The builtin battery literal accepts ONLY
    // battery_explore_captures as an external param: anything
    // else would substitute nowhere (silently doing nothing),
    // and a non-integer/out-of-range knob value rejects loudly —
    // the unused-param guard's rationale applied to the builtin
    // path. Pure seams, no child process needed: the parent
    // serializes, the takeover parses strictly at config time.
    let _slot = common::run_slot();

    // Unknown key via the parent -> child path.
    let overrides = parse_env_params(r#"{"params":{"battery_some_other_thing": 1}}"#).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_explore_unknown_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let err = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "battery".to_string(),
        timeout_secs: 120,
        seed_override: None,
        params_override: Some(overrides),
    })
    .unwrap_err();
    match &err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(reason.contains("battery_some_other_thing"), "{reason}");
            assert!(reason.contains("battery_explore_captures"), "{reason}");
        }
        other => panic!("expected ConfigRejected, got {other}"),
    }

    // Bad values straight through the scenario builder seam
    // (no process spawn: the parse+validate of the builtin with
    // params is pure).
    for raw in [
        "{\"params\":{\"battery_explore_captures\": 0}}",
        "{\"params\":{\"battery_explore_captures\": 513}}",
        "{\"params\":{\"battery_explore_captures\": \"eight\"}}",
    ] {
        let overrides = parse_env_params(raw).unwrap();
        let err = bevy_playtest::plugin::battery_scenario_with_params(&overrides).unwrap_err();
        assert!(
            err.contains("battery_explore_captures"),
            "value rejection must name the key ({raw}): {err}"
        );
    }

    // The good value parses and re-validates clean.
    let overrides = parse_env_params(r#"{"params":{"battery_explore_captures": 8}}"#).unwrap();
    let (scenario, provenance) = bevy_playtest::plugin::battery_scenario_with_params(&overrides)
        .expect("8 is a legal knob value");
    assert_eq!(scenario.explore_captures, Some(8));
    let provenance = provenance.expect("applied knob stamps provenance");
    assert_eq!(
        provenance.sources.get("battery_explore_captures"),
        Some(&bevy_playtest::scenario::ParamSource::External)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// r1 BLOCKER 2 fold: when the battery knob AND an external
/// bot_overrides layer are BOTH present, the report must carry
/// BOTH in effective_params — the overrides provenance can no
/// longer be clobbered by the knob's stamp (a member with a seed
/// override plus captures stays reproducible from its own
/// report). Runs the takeover path end-to-end.
#[test]
fn battery_knob_and_bot_overrides_both_stamp_provenance() {
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_explore_merge_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let overrides = parse_env_params(
        r#"{"bot_overrides":{"seed":1234},"params":{"battery_explore_captures":2}}"#,
    )
    .unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "battery".to_string(),
        timeout_secs: 120,
        seed_override: None,
        params_override: Some(overrides),
    })
    .expect("battery run with knob+overrides completes");
    let eff = report.effective_params.expect("run was parameterized");
    assert_eq!(
        eff.sources.get("battery_explore_captures"),
        Some(&bevy_playtest::scenario::ParamSource::External),
        "the knob must stamp External provenance: {:?}",
        eff.sources
    );
    let bot = eff
        .bot_overrides
        .as_ref()
        .expect("bot_overrides must ride the SAME stamp (r1 BLOCKER 2): the seed override applied and must be reproducible from the report");
    assert_eq!(bot.seed, Some(1234), "the override layer survived intact");
    let _ = std::fs::remove_dir_all(&dir);
}

/// r1 BLOCKER 1 fold (battery reach): a bot_overrides layer that
/// flips the battery's explorer PASSIVE while the knob asks for
/// captures must REJECT at child config load — the re-lint-after-
/// overrides. The unmodified literal validates; only the EFFECTIVE
/// (passive) bot makes the knob vacuous, so only the combined
/// check catches it. Pure seam: apply + validate.
#[test]
fn battery_knob_with_passivizing_overrides_rejects_at_lint() {
    let overrides = parse_env_params(
        r#"{"bot_overrides":{"passive":true},"params":{"battery_explore_captures":8}}"#,
    )
    .unwrap();
    // The knob's own application seam (params first — it sets the
    // field), THEN the passivizing overrides — the exact order the
    // takeover uses (apply-params, re-lint, apply-bot-overrides,
    // re-lint). Only the SECOND lint can see the vacuous combo.
    let (mut scenario, _) = bevy_playtest::plugin::battery_scenario_with_params(&overrides)
        .expect("knob-applied literal validates while the bot is still active");
    bevy_playtest::scenario::apply_bot_overrides(&mut scenario, overrides.bot_overrides.as_ref());
    let err = bevy_playtest::scenario::validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("ACTIVE"),
        "post-override re-lint must reject the vacuous knob, got: {msg}"
    );
}

/// r1 NIT 4 fold: an external PRESET on the battery literal can
/// substitute nowhere (the literal declares no tokens) — the same
/// honesty rule as an unknown param key. Must reject, never
/// silently drop.
#[test]
fn battery_literal_rejects_external_preset() {
    let overrides =
        parse_env_params(r#"{"preset":"some_preset","params":{"battery_explore_captures":8}}"#)
            .unwrap();
    let err = bevy_playtest::plugin::battery_scenario_with_params(&overrides).unwrap_err();
    assert!(
        err.contains("preset") && err.contains("token"),
        "preset rejection must name the offense: {err}"
    );
}
