//! Seeded by hand-porting upstream thetawave (see fixture README NOTICE)
//! — COMMITTED, edit freely. Plain `cargo test` runs the default
//! playtest battery against the game binary (compiled with the
//! playtest feature via the self-dev-dependency). Per-game assertions
//! belong here.
//!
//! This is the REAL-WORLD fixture: no ground-truth file, no numeric
//! accuracy claims. Assertions are honest-demo level: the game boots
//! headless under takeover, a declared Leafwing action drives real
//! gameplay, and the discovery reader enumerates the game's actual
//! InputMaps.

/// Scenario that walks the main menu with the game's own declared
/// Leafwing actions: Enter confirms the selected entry (idx 0 =
/// `EnterCharacterSelection`), arrows/WASD drive the menu's
/// `NavigateXxxKeyboard` actions. Deterministic input script; the
/// game itself remains free to run (background picking uses
/// thread-local RNG, so NO determinism claim is made about the
/// world — the claims below are all per-run-derivable).
///
/// Frames anchor to SIMULATED time (tps=60) while the game's
/// `bevy_asset_loader` states advance in WALL time — on a loaded CI
/// runner the first scripted press could land while
/// `LoadingAssets` is still active and get swallowed. The first
/// press therefore sits at frame 270 (4.5 s lead-in) so loading
/// completes well before any input; keep this margin when editing.
const MENU_DRIVE_SCENARIO: &str = r#"{
  "bot": {
    "type": "scripted",
    "key_presses": [
      {"frame": 270, "key": "Enter", "hold_frames": 3},
      {"frame": 330, "key": "Enter", "hold_frames": 3},
      {"frame": 390, "key": "ArrowDown", "hold_frames": 2},
      {"frame": 450, "key": "KeyS", "hold_frames": 2},
      {"frame": 510, "key": "ArrowLeft", "hold_frames": 2},
      {"frame": 570, "key": "ArrowRight", "hold_frames": 2},
      {"frame": 630, "key": "ArrowUp", "hold_frames": 2},
      {"frame": 690, "key": "KeyW", "hold_frames": 2},
      {"frame": 750, "key": "Enter", "hold_frames": 3},
      {"frame": 840, "key": "Escape", "hold_frames": 3}
    ]
  },
  "tps": 60,
  "duration_s": 16.0,
  "liveness": {
    "progress": {
      "mode": "off"
    }
  }
}"#;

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

/// Write [`MENU_DRIVE_SCENARIO`] to a fresh temp file.
fn menu_drive_scenario_file(tag: &str) -> (std::path::PathBuf, impl Drop) {
    scenario_file(tag, MENU_DRIVE_SCENARIO)
}

/// Run the fixture under the deterministic menu-drive scenario
/// (headless, via the battery runner) and return the parsed report —
/// the LW declared rows and tap stats ride the report out of the
/// child process.
fn run_menu_drive(tag: &str) -> bevy_playtest::report::PlaytestReport {
    let (scenario, _cleanup) = menu_drive_scenario_file(tag);
    let config = bevy_playtest::battery::BatteryConfig {
        seed_override: None,
        params_override: None,
        binary: env!("CARGO_BIN_EXE_fixture_thetawave").to_string(),
        scenario: scenario.to_string_lossy().into_owned(),
        timeout_secs: 300,
    };
    let report = bevy_playtest::battery::run_with_config(&config)
        .expect("menu-drive run completes and reports");
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "the real game must run clean under a scenario that drives its \
         own declared menu actions — this is the real-world fixture's \
         basic health claim"
    );
    report
}

#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    // Golden verdict: a REAL game whose only watched state is
    // Leafwing's reflected ActionState component counts, while the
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

/// READER DEMO (honest claims only — thetawave is NOT a planted
/// oracle and there is NO ground-truth file):
///
/// - The pure-reflection Leafwing reader enumerates the real game's
///   RON-loaded `MenuAction` map (bound in
///   `src/options/input.ron`, loaded at startup) — recognized action
///   names and inputs straight from the real game, not from us.
/// - The intent-tap correlates the scenario's scripted presses with
///   the game's own `ActionState`s (presses of Enter/WASD/arrows are
///   observed firing the declared actions they are bound to).
/// - The reconcile composition grades at least one really-driven
///   action `manager_pipeline_ok` (declared ∧ tap-fired) and keeps
///   the whole run free of `DeclaredButDead` alarms (a redundant-
///   by-design tripwire — see the assertion comment).
/// - NO numeric precision/recall bar: this asserts presence, not
///   completeness (the map population changes with game state; the
///   reader snapshots the first non-empty frame).
#[cfg(feature = "playtest")]
#[test]
fn reader_demo_enumerates_real_input_maps() {
    let report = run_menu_drive("reader_demo");

    // READER ENUMERATION: declared rows exist and carry the real
    // game's action labels. Spot the map by its reflected type
    // path; the action names are thetawave's own enum variants.
    let declared = &report.lw_declared;
    assert!(
        !declared.is_empty(),
        "the LW reader must find at least one InputMap in the real game"
    );
    let menu_rows: Vec<_> = declared
        .iter()
        .filter(|d| d.action_map.contains("MenuAction"))
        .collect();
    assert!(
        !menu_rows.is_empty(),
        "the reader must enumerate thetawave's real MenuAction InputMap"
    );
    for (action, input) in [
        ("Confirm", "Enter"),
        ("NavigateUpKeyboard", "ArrowUp"),
        ("NavigateDownKeyboard", "ArrowDown"),
        ("NavigateLeftKeyboard", "ArrowLeft"),
        ("NavigateRightKeyboard", "ArrowRight"),
        ("Back", "Escape"),
    ] {
        assert!(
            menu_rows
                .iter()
                .any(|d| d.action == action && d.input == input),
            "reader missed the real game's declared binding {action} <- \
             {input} (from thetawave's own input.ron)"
        );
    }

    // INTENT-TAP: the scenario pressed these keys and the tap
    // observed them firing the very actions they are bound to.
    for action in [
        "Confirm",
        "NavigateUpKeyboard",
        "NavigateDownKeyboard",
        "NavigateLeftKeyboard",
        "NavigateRightKeyboard",
    ] {
        let fired = report.lw_tap_stats.iter().any(|s| {
            s.action_map.contains("MenuAction") && s.action == action && s.fired_frames > 0
        });
        assert!(
            fired,
            "intent-tap must observe {action} firing under the scripted \
             press of its declared key (manager pipeline live)"
        );
    }

    // RECONCILE: declared ∧ fired earns `manager_pipeline_ok`; and
    // no driven menu action is reported dead. `retracted_residue`
    // must cover every declared input (all are declared, hence any
    // draft DiscoveredButUndeclared residue on them retracts).
    let reconciled = bevy_playtest::report::__internal::lw_reconcile(
        &bevy_playtest::discovery::LwRunEvidence {
            declared: report.lw_declared.clone(),
            stats: report.lw_tap_stats.clone(),
        },
        &Default::default(),
    );
    assert!(
        reconciled.entries.iter().any(|e| matches!(
            e.grade,
            bevy_playtest::discovery::ProvenanceGrade::ManagerPipelineOk
        ) && e.action_label.as_deref() == Some("Confirm")),
        "reconcile must grade the really-driven Confirm action \
         manager_pipeline_ok"
    );
    // Whole-run dead-wiring tripwire: DeclaredButDead fires only for
    // declared bindings the scenario PRESSED that never fired
    // (pressed-never-fired arm), or for disabled-and-never-fired
    // actions. For the five driven actions asserted `fired_frames > 0`
    // above this is subsumed by construction — but the scenario also
    // presses Enter/Escape, whose OTHER menu bindings
    // (`Back`/`ExitPauseMenu`/`PauseGame`, `JoinKeyboard`/
    // `PlayerReadyKeyboard`) are not individually asserted, and those
    // rows keep real signal here. It is a redundant-by-design safety
    // net, not an independent demonstration.
    assert!(
        !reconciled
            .findings
            .iter()
            .any(|f| f.kind == bevy_playtest::discovery::DiscoveryFindingKind::DeclaredButDead),
        "no DeclaredButDead alarm may fire anywhere in the menu-drive \
         run — pressed bindings must fire, disabled ones are expected \
         to re-enable, not die"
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

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn reader_demo_enumerates_real_input_maps() {}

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
/// `OnEnter(AppStates::Game)` spawn path and movement system. Build the
/// clean trio with `--features playtest` and the broken-movement control
/// with `--features playtest,journey_nomove` (only the displacement is
/// disabled; consumption/witness observation stays intact).
#[cfg(feature = "playtest")]
#[allow(dead_code)]
mod thetawave_journey {
    use bevy_playtest::battery::{run_with_config, BatteryConfig};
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
            params_override: None,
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
        for v in report.gating_violations() {
            if v.rule != "resource_check" || !expected_names.contains(&v.target.as_str()) {
                return Some(format!(
                    "unrelated gating finding: {} @ {}",
                    v.rule, v.target
                ));
            }
            gating += 1;
        }
        let expected_gating = if expected_first == "entered" { 2 } else { 1 };
        if gating != expected_gating {
            return Some(format!(
                "expected {expected_gating} independent gating expectation(s), got {gating}"
            ));
        }
        None
    }

    #[cfg(not(feature = "journey_nomove"))]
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

    #[cfg(not(feature = "journey_nomove"))]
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

    #[cfg(not(feature = "journey_nomove"))]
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

    /// BROKEN-MOVEMENT CONTROL (fixture feature `journey_nomove`,
    /// off in the stock fixture): the real movement system's velocity
    /// application is disabled — the consumption witness and
    /// `observe_consumed_movement` observation stay intact — so the
    /// clean journey's own scenario must now fail FIRST on `moved`
    /// with `entered` witnessed, no unrelated gating findings, and
    /// evidence available. Mirrors the synthetic game_menu fixture's
    /// `journey_nomove` control.
    #[cfg(feature = "journey_nomove")]
    #[test]
    fn thetawave_journey_nomove_control_fails_first_on_moved() {
        let report = run("nomove", JOURNEY_SCENARIO);
        if let Some(problem) = control_problem(&report, "moved") {
            panic!("nomove control invalid: {problem}\n{report:?}");
        }
        assert!(
            witness_held(&report, "entered"),
            "entered must be witnessed before the movement miss: {report:?}"
        );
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

#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest,journey_nomove`."]
fn thetawave_journey_nomove_control_fails_first_on_moved() {}
