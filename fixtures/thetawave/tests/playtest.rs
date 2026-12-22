//! Seeded by hand-porting upstream thetawave (see fixture README NOTICE)
//! — COMMITTED, edit freely. Plain `cargo test` runs the default
//! playtest battery against the game binary (compiled with the
//! playtest feature via the self-dev-dependency). Per-game assertions
//! belong here.
//!
//! This is the REAL-WORLD fixture: no ground-truth file, no numeric
//! accuracy claims. Assertions are honest-demo level: the game boots
//! headless under takeover, and declared actions drive real gameplay.

/// Deterministic menu-idle exhibit: a passive scripted bot types and
/// clicks nothing, so the bot cannot wander out of the menu. The game's
/// menu idle animation churns transforms (frozen_world stays silent)
/// while no verifiable game state changes; the scenario declares
/// progress (require_surface) so the stall gates as stalled_progress —
/// deterministically, independent of where an explorer would have gone.
/// The 12s run covers exactly one complete 8s window.
const MENU_IDLE_SCENARIO: &str = r#"{
  "name": "menu_idle",
  "bot": {
    "type": "scripted",
    "passive": true
  },
  "tps": 60,
  "duration_s": 12.0,
  "liveness": {
    "progress": {
      "require_surface": true
    }
  }
}"#;

/// Write a scenario to a fresh temp file (RAII-removed on every exit
/// path, panic included) and return its path.
fn scenario_file(tag: &str, scenario: &str) -> (std::path::PathBuf, impl Drop) {
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_thetawave_{}_{}_{}",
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

#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    // Golden verdict: a REAL game whose only watched state is
    // the game's reflected action-state component counts, while the
    // menu idle animation churns transforms. The battery declares no
    // progress, so the rules audit's demote keeps the oracle silent
    // about the stall (an undeclared scenario cannot tell it from the
    // bot simply not finding its way out of the menu). The stock demo
    // logs one camera dithering warning (informational) — pinned;
    // anything else is a regression.
    bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_fixture_thetawave"),
        bevy_playtest::battery::BUILTIN_BATTERY,
        &[("log_warn", "bevy_core_pipeline::tonemapping", "dithering")],
    );
}

/// Deterministic stalled-progress exhibit: a passive scripted bot idles
/// in the main menu, the menu idle animation keeps the frame loop
/// churning, and the declared progress surface stays unchanged — one
/// complete window, pinned at frame 0 with exact count 1.
#[cfg(feature = "playtest")]
#[test]
fn menu_idle_stall_is_deterministic() {
    let (scenario, _cleanup) = scenario_file("menu_idle", MENU_IDLE_SCENARIO);
    let report = bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_fixture_thetawave"),
        &scenario.to_string_lossy(),
        &[("stalled_progress", "world", "churning-but-dead")],
    );
    assert!(report.status.is_game_failure());
    let stalled = report
        .violations
        .iter()
        .find(|v| v.rule == "stalled_progress")
        .expect("pinned stalled_progress finding");
    assert_eq!(stalled.first_frame, 0, "window starts at frame 0");
    assert_eq!(stalled.count, 1, "12s covers exactly one 8s window");
}

// `cargo package` strips `[dev-dependencies]`, so the self-dev-dependency
// that auto-activates `playtest` is gone in an unpacked archive. Rather
// than fail to compile (missing `bevy_playtest`) or silently run zero
// playtests, surface it as an ignored test pointing at the fix.
#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn playtest_battery() {}

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn menu_idle_stall_is_deterministic() {}

/// JOURNEY CONTRACT on thetawave's REAL entry and movement systems
/// (not a synthetic fixture extension): the menu is entered with the
/// game's own declared `MenuAction` bindings (ArrowDown selects the
/// first button, Enter confirms; Enter joins and readies the keyboard
/// player), then the real `player_movement_system` consumes held KeyD.
/// `PlaytestProgress.stage` is game-owned and advanced only by the real
/// `OnEnter(AppStates::Game)` spawn path and movement system.
#[cfg(feature = "playtest")]
#[allow(dead_code)]
mod thetawave_journey {
    use bevy_playtest::battery::{BatteryConfig, run_with_config};
    use bevy_playtest::report::{PlaytestReport, PlaytestStatus};

    const JOURNEY_SCENARIO: &str = r#"{
      "name": "thetawave_journey",
      "required": true,
      "bot": {
        "type": "scripted",
        "key_presses": [
          {"frame": 270, "key": "ArrowDown", "hold_frames": 2},
          {"frame": 330, "key": "Enter", "hold_frames": 3},
          {"frame": 400, "key": "Enter", "hold_frames": 3},
          {"frame": 460, "key": "Enter", "hold_frames": 3},
          {"frame": 540, "key": "KeyD", "hold_frames": 60}
        ]
      },
      "tps": 60,
      "duration_s": 11.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.5,
      "liveness": {"timeout_s": 11.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 9.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 10.5}
      ]
    }"#;

    const PASSIVE_SCENARIO: &str = r#"{
      "name": "thetawave_journey_passive",
      "required": true,
      "bot": {"type": "scripted", "passive": true},
      "tps": 60,
      "duration_s": 11.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.0,
      "liveness": {"timeout_s": 11.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 9.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 10.5}
      ]
    }"#;

    // KeyQ is unbound in thetawave's committed input.ron: a known-ignored
    // menu action substituted for the real entry sequence.
    const WRONG_KEY_SCENARIO: &str = r#"{
      "name": "thetawave_journey_wrongkey",
      "required": true,
      "bot": {
        "type": "scripted",
        "key_presses": [
          {"frame": 270, "key": "KeyQ", "hold_frames": 3},
          {"frame": 540, "key": "KeyD", "hold_frames": 60}
        ]
      },
      "tps": 60,
      "duration_s": 11.0,
      "end_when_all_witnessed": true,
      "observation_window_s": 0.0,
      "liveness": {"timeout_s": 11.0},
      "invariants": [
        {"name": "entered", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 1, "eventually_s": 9.0},
        {"name": "moved", "rule": "resource_check", "resource": "PlaytestProgress",
         "path": "stage", "check": "ge", "value": 2, "eventually_s": 10.5}
      ]
    }"#;

    fn scenario_file(tag: &str, scenario: &str) -> (std::path::PathBuf, impl Drop) {
        let dir = std::env::temp_dir().join(format!(
            "bevy_playtest_thetawave_{}_{}_{}",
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
            binary: env!("CARGO_BIN_EXE_fixture_thetawave").to_string(),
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

    #[test]
    fn thetawave_journey_clean_reaches_stage_two() {
        let report = run("journey", JOURNEY_SCENARIO);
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
            "the real movement system must witness command consumption: {moved_press:?}"
        );
        assert!(
            moved_press.consumed_frame >= moved_press.translated_frame,
            "consumption cannot predate translation: {moved_press:?}"
        );
        assert!(
            report.frame_count < 660,
            "early completion must stop before the 11s duration: {}",
            report.frame_count
        );
    }

    #[test]
    fn thetawave_journey_passive_control_fails_first_on_entered() {
        let report = run("passive", PASSIVE_SCENARIO);
        if let Some(problem) = control_problem(&report, "entered") {
            panic!("passive control invalid: {problem}\n{report:?}");
        }
        assert!(
            report.frame_count >= 660,
            "expected-failure run must reach the last deadline: {}",
            report.frame_count
        );
    }

    #[test]
    fn thetawave_journey_wrong_key_control_fails_first_on_entered() {
        let report = run("wrongkey", WRONG_KEY_SCENARIO);
        if let Some(problem) = control_problem(&report, "entered") {
            panic!("wrong-key control invalid: {problem}\n{report:?}");
        }
        assert!(
            report.frame_count >= 660,
            "expected-failure run must reach the last deadline: {}",
            report.frame_count
        );
    }
}

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn thetawave_journey_clean_reaches_stage_two() {}

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn thetawave_journey_passive_control_fails_first_on_entered() {}

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn thetawave_journey_wrong_key_control_fails_first_on_entered() {}
