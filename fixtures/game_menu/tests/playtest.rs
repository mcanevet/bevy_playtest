//! Seeded by scripts/fetch_bevy_examples.sh — COMMITTED, edit freely.
//! Plain `cargo test` runs the default playtest battery against the
//! game binary (compiled with the playtest feature via the
//! self-dev-dependency). Per-game assertions belong here.
//!
//! Golden verdict: this stock demo exposes no verifiable progress
//! surface (its state types derive no `Reflect`, and engine types
//! are excluded from the surface by doctrine). The rules audit
//! demoted the progress advisories — an undeclared scenario is
//! silent — so the battery's verdict is CLEAN: any new finding is a
//! real regression or an oracle misfire.
//!
//! The journey tests below exercise the SYNTHETIC journey extension
//! (`src/journey_extension.rs`, feature `journey_actor`). They prove the
//! harness journey contract on a fixture, not that stock game_menu is
//! playable. Build the clean variant with `--features playtest,journey_actor`
//! and the broken-movement variant with
//! `--features playtest,journey_actor,journey_nomove`.
#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    bevy_playtest::battery::run_and_expect_clean(
        env!("CARGO_BIN_EXE_fixture_game_menu"),
        bevy_playtest::battery::BUILTIN_BATTERY,
    );
}

// `cargo package` strips `[dev-dependencies]`, so the self-dev-dependency
// that auto-activates `playtest` is gone in an unpacked archive. Rather
// than fail to compile (missing `bevy_playtest`) or silently run zero
// playtests, surface it as an ignored test pointing at the fix.
#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn playtest_battery() {}

#[cfg(feature = "journey_actor")]
#[allow(dead_code)]
mod synthetic_journey {
    use bevy_playtest::battery::{run_with_config, BatteryConfig};
    use bevy_playtest::report::{PlaytestReport, PlaytestStatus};

    const JOURNEY_SCENARIO: &str = r#"{
      "name": "synthetic_journey",
      "required": true,
      "bot": {
        "type": "scripted",
        "key_presses": [
          {"frame": 90, "key": "Enter", "hold_frames": 2},
          {"frame": 120, "key": "KeyD", "hold_frames": 60}
        ]
      },
      "tps": 60,
      "duration_s": 7.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.5,
      "liveness": {"timeout_s": 9.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 3.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 6.0}
      ]
    }"#;

    const PASSIVE_SCENARIO: &str = r#"{
      "name": "synthetic_journey_passive",
      "required": true,
      "bot": {"type": "scripted", "passive": true},
      "tps": 60,
      "duration_s": 7.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.0,
      "liveness": {"timeout_s": 9.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 3.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 6.0}
      ]
    }"#;

    const WRONG_KEY_SCENARIO: &str = r#"{
      "name": "synthetic_journey_wrongkey",
      "required": true,
      "bot": {
        "type": "scripted",
        "key_presses": [
          {"frame": 90, "key": "KeyQ", "hold_frames": 2},
          {"frame": 120, "key": "KeyD", "hold_frames": 60}
        ]
      },
      "tps": 60,
      "duration_s": 7.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.0,
      "liveness": {"timeout_s": 9.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 3.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 6.0}
      ]
    }"#;

    fn scenario_file(tag: &str, scenario: &str) -> (std::path::PathBuf, impl Drop) {
        let dir = std::env::temp_dir().join(format!(
            "bevy_playtest_game_menu_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp scenario dir creatable");
        let path = dir.join("scenario.json");
        std::fs::write(&path, scenario).expect("scenario file writable");
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        (path, Cleanup(dir))
    }

    fn run(tag: &str, scenario: &str) -> PlaytestReport {
        let (path, _cleanup) = scenario_file(tag, scenario);
        run_with_config(&BatteryConfig {
            seed_override: None,
            params_override: None,
            binary: env!("CARGO_BIN_EXE_fixture_game_menu").to_string(),
            scenario: path.to_string_lossy().into_owned(),
            timeout_secs: 120,
        })
        .unwrap_or_else(|err| panic!("journey run failed to produce a report: {err}"))
    }

    fn witness_held(report: &PlaytestReport, name: &str) -> bool {
        report
            .held_invariants
            .iter()
            .any(|h| h.name == name && h.met_at_frame.is_some())
    }

    fn assert_evidence_available(report: &PlaytestReport) {
        assert_eq!(report.capture_lost, 0, "capture lost: {report:?}");
        assert_eq!(
            report.log_capture_available,
            Some(true),
            "log capture unavailable: {report:?}"
        );
    }

    fn control_problem(report: &PlaytestReport, expected_first: &str) -> Option<String> {
        match &report.status {
            PlaytestStatus::GameFailure { first_unmet, .. } => {
                let expected = format!("resource_check @ {expected_first}");
                if first_unmet.as_deref() != Some(expected.as_str()) {
                    return Some(format!("first_unmet {first_unmet:?} != {expected:?}"));
                }
            }
            other => return Some(format!("expected GameFailure, got {other:?}")),
        }
        if report.capture_lost != 0 || report.log_capture_available != Some(true) {
            return Some("evidence unavailable".into());
        }
        let expected_names: &[&str] = if expected_first == "entered" {
            &["entered", "moved"]
        } else {
            &["moved"]
        };
        let mut gating = 0;
        for v in &report.violations {
            if v.suppressed_by.is_some() {
                continue;
            }
            if v.rule != "resource_check" || !expected_names.contains(&v.target.as_str()) {
                let ctx = report.escalation_context;
                if !bevy_playtest::report::__internal::is_violation_informational_public(
                    v.rule.as_str(),
                    v.phase.as_deref(),
                    ctx.strict_warnings,
                    ctx.require_surface,
                    ctx.prelude_errors_gate,
                ) {
                    return Some(format!(
                        "unrelated gating finding: {} @ {}",
                        v.rule, v.target
                    ));
                }
            } else {
                gating += 1;
            }
        }
        if gating != 1 {
            return Some(format!(
                "expected exactly one independent gating expectation, got {gating}"
            ));
        }
        if expected_first == "entered" {
            let moved = report
                .violations
                .iter()
                .find(|v| v.rule == "resource_check" && v.target == "moved");
            if moved.and_then(|v| v.suppressed_by.as_deref()) != Some("entered") {
                return Some("moved miss must be suppressed_by entered".into());
            }
        }
        None
    }

    #[cfg(not(any(feature = "journey_nomove", feature = "journey_error")))]
    #[test]
    fn synthetic_journey_clean_reaches_stage_two() {
        let report = run("clean", JOURNEY_SCENARIO);
        assert_eq!(report.status, PlaytestStatus::Pass, "{report:?}");
        assert!(witness_held(&report, "entered"), "{report:?}");
        assert!(witness_held(&report, "moved"), "{report:?}");
        assert_evidence_available(&report);
        let moved_press = report
            .input_trace
            .iter()
            .find(|t| t.code == "KeyD")
            .expect("movement key press traced");
        assert!(
            moved_press.consumed_frame.is_some(),
            "the synthetic mover must witness command consumption: {moved_press:?}"
        );
        assert!(
            moved_press.consumed_frame >= moved_press.translated_frame,
            "consumption cannot predate translation: {moved_press:?}"
        );
        assert!(
            report.frame_count < 400,
            "early completion must stop well before the 7s duration: {}",
            report.frame_count
        );
    }

    #[cfg(not(any(feature = "journey_nomove", feature = "journey_error")))]
    #[test]
    fn synthetic_journey_passive_control_fails_first_on_entered() {
        let report = run("passive", PASSIVE_SCENARIO);
        if let Some(problem) = control_problem(&report, "entered") {
            panic!("passive control invalid: {problem}\n{report:?}");
        }
    }

    #[cfg(not(any(feature = "journey_nomove", feature = "journey_error")))]
    #[test]
    fn synthetic_journey_wrong_key_control_fails_first_on_entered() {
        let report = run("wrongkey", WRONG_KEY_SCENARIO);
        if let Some(problem) = control_problem(&report, "entered") {
            panic!("wrong-key control invalid: {problem}\n{report:?}");
        }
    }

    #[cfg(all(feature = "journey_nomove", not(feature = "journey_error")))]
    #[test]
    fn synthetic_journey_nomove_stops_at_stage_one() {
        let report = run("nomove", JOURNEY_SCENARIO);
        if let Some(problem) = control_problem(&report, "moved") {
            panic!("nomove twin invalid: {problem}\n{report:?}");
        }
        assert!(
            witness_held(&report, "entered"),
            "entered must be witnessed before the movement miss: {report:?}"
        );
    }

    #[cfg(feature = "journey_error")]
    #[test]
    fn synthetic_journey_unrelated_error_makes_twin_fail() {
        let report = run("error", PASSIVE_SCENARIO);
        assert!(
            control_problem(&report, "entered").is_some(),
            "an unrelated ERROR must invalidate the expected-failure twin: {report:?}"
        );
        assert!(report.violations.iter().any(|v| v.rule == "log_error"));
    }
}
