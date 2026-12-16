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
use bevy_playtest::params::{
    parse_env_params, prepare, register_preset, Preset, ScenarioOverrides,
};

/// A minimal scenario file that substitutes: the bot seed is a
/// parameterized slot.
const PARAMETERIZED_SCENARIO: &str = r#"{
    "bot": {"type": "chaos", "seed": "{{member_seed}}"},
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
        explore_captures: None,
    })
    .expect("parameterized run completes");

    let eff = report.effective_params.expect("run was parameterized");
    assert_eq!(eff.preset, None);
    // The external layer won the member_seed key...
    assert_eq!(
        eff.sources["member_seed"],
        bevy_playtest::params::ParamSource::External
    );
    assert_eq!(eff.params["member_seed"], serde_json::json!(99));
    // ...while the document's own index key stayed scenario-sourced.
    assert_eq!(
        eff.sources["index"],
        bevy_playtest::params::ParamSource::Scenario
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
        serde_json::from_str(r#"{"bot_overrides":{"input_rate_hz": 7}}"#).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
        explore_captures: None,
    })
    .expect("parameterized run completes");

    let eff = report.effective_params.expect("run was parameterized");
    let bot = eff.bot_overrides.expect("bot_overrides recorded");
    assert_eq!(bot.input_rate_hz, Some(7));
}

#[test]
fn builtin_scenario_applies_external_bot_overrides_seed_in_child_and_summary() {
    let _slot = common::run_slot();
    let overrides = parse_env_params(r#"{"bot_overrides":{"seed":77}}"#).unwrap();
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: "smoke".to_string(),
        timeout_secs: 60,
        seed_override: None,
        params_override: Some(overrides),
        explore_captures: None,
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
        explore_captures: None,
    })
    .expect("builtin smoke with seed_override completes");
    assert_eq!(report.effective_seeds, control.effective_seeds);
    assert_eq!(report.choices, control.choices);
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
            "bot": {"type": "chaos", "seed": "{{member_seed}}"},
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
        explore_captures: None,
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
        explore_captures: None,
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
        explore_captures: None,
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
        explore_captures: None,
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
    bevy_playtest::params::clear_registered_presets();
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
        bevy_playtest::params::ParamSource::Preset
    );
    bevy_playtest::params::clear_registered_presets();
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
fn battery_explore_captures_field_flows_to_report_provenance() {
    // The full chain for the knob: BatteryConfig field -> child
    // ENV_PARAMS -> builtin battery literal applies it ->
    // effective_params stamps the provenance so the run is
    // reproducible from its own report. (Landing actual PNGs is
    // GPU territory — the captures_runtime suite owns that; this
    // twin pins the WIRING and the provenance.)
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_params_explore_field_{}_{}",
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
        explore_captures: Some(2),
    })
    .expect("battery run with the knob completes");
    let eff = report.effective_params.expect("run was parameterized");
    assert_eq!(
        eff.sources.get("battery_explore_captures"),
        Some(&bevy_playtest::params::ParamSource::External),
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
        explore_captures: None,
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
        Some(&bevy_playtest::params::ParamSource::External)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
