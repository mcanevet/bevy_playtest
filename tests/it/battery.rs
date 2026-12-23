#![cfg(feature = "takeover")]

//! Battery-runner regressions: child cwd/HOME isolation and
//! no-report death diagnosis. These pin two behaviors: the
//! cwd/HOME treatment the probe pool already guarantees its own
//! children (#74 — the battery spawns children the same way and
//! deserves the same guarantee), and the diagnosis of a child that
//! dies without a report — a GPU-adapter panic at startup gets a
//! NAMED failure with host-side remediation instead of an opaque
//! exit code.
//!
//! The battery runner spawns the game as a REAL subprocess
//! (`crate::battery::run_with_config`), so these tests exercise
//! actual OS process spawn/exit — no `run_scenario` exclusivity
//! involved. Each test still takes the run slot: the battery reads
//! `BEVY_PLAYTEST_*` source-scan knobs from the PARENT environment
//! and walks the whole environment to strip `BEVY_PLAYTEST_*` from
//! its child, while sibling suites in this binary may
//! mutate the environment while holding the slot. Under
//! plain `cargo test` they share one process.

use crate::common;

use bevy_playtest::battery::{run_with_config, BatteryConfig, BatteryError, BUILTIN_BATTERY};

#[test]
fn battery_child_runs_in_its_own_cwd_and_home() {
    let _slot = common::run_slot();
    // Isolation regression: battery children used to inherit the
    // PARENT's working directory, so a game writing anything
    // `./`-relative (auto-saves, config, logs) scribbled into
    // wherever `cargo test` happened to run — the repo tree in CI.
    // The battery must run every child in its own throwaway
    // directory and repoint HOME there. Unlike the probe pool
    // (whose per-job workspace survives long enough for the test to
    // inspect markers), the battery's temp dir is RAII-removed on
    // every return path, so the child self-checks and the test
    // asserts on its exit code relayed through the no-report
    // failure.
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_cwd_check").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("marker child writes no report, so the run must fail");
    // The child exits 0 after its self-checks — that refusal to
    // report is itself proof it really ran to completion, and the
    // exit code relays the self-check verdict: exit 0 means the cwd
    // was isolated, HOME repointed, and ./-relative reads still
    // resolve through the symlink tree.
    match &err {
        BatteryError::NoReport { exit_code } => assert_eq!(
            exit_code,
            &Some(0),
            "child must have completed its self-checks (exit 0), got {err}"
        ),
        other => panic!("marker-writing child must yield the no-report refusal, got: {other:?}"),
    }
    // Self-checks passed => cwd was NOT the parent's directory and
    // HOME WAS the isolated cwd; markers were written INSIDE the
    // throwaway dir, which the RAII guard has since removed. Belt
    // and braces: nothing leaked into THIS process's cwd either.
    let parent_cwd = std::env::current_dir().expect("parent cwd");
    assert!(
        !parent_cwd.join("cwd_marker.txt").exists(),
        "isolation failed: the child wrote into the PARENT's cwd"
    );
    assert!(
        !parent_cwd.join("home_marker.txt").exists(),
        "isolation failed: the child's HOME-resolved write landed in the PARENT's cwd"
    );
}

#[test]
fn gpu_panic_gets_named_failure_with_remediation() {
    let _slot = common::run_slot();
    // A child dying with bevy_render's GPU_NOT_FOUND_ERROR_MESSAGE
    // on its stderr (exact Linux-arm string, with URL suffix) and
    // no report must yield the NAMED GpuMissing failure whose
    // Display names the cause (renderer still needs an adapter
    // headless) and the fix (mesa-vulkan-drivers / the how-to doc).
    // Tests the parser against a copied sample; does not detect
    // upstream message drift.
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_gpu_panic").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("GPU-panic child writes no report, so the run must fail");
    match &err {
        BatteryError::GpuMissing { .. } => {}
        other => panic!("GPU-panic child must yield GpuMissing, got: {other:?}"),
    }
    let msg = err.to_string();
    assert!(
        msg.contains("GPU adapter"),
        "remediation must name the cause (missing GPU adapter): {msg}"
    );
    assert!(
        msg.contains("mesa-vulkan-drivers"),
        "remediation must name the CI-host fix: {msg}"
    );
    assert!(
        msg.contains("docs/how-to/headless-ci-gpu.md"),
        "remediation must point at the how-to doc: {msg}"
    );
}

#[test]
fn setup_panic_child_reports_setup_crash() {
    let _slot = common::run_slot();
    let report = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_setup_panic").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect("setup panic is controlled by takeover and writes a report");
    match &report.status {
        bevy_playtest::report::PlaytestStatus::Crash { phase, message, .. } => {
            assert_eq!(phase, "setup");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("setup finish bomb")),
                "{message:?}"
            );
        }
        other => panic!("expected setup Crash report, got {other:?}"),
    }
}

#[test]
fn build_panic_text_reaches_battery_gpu_diagnosis() {
    let _slot = common::run_slot();
    // A panic BEFORE takeover setup (plugin build) cannot write a report;
    // its stderr text must still drive the battery's GPU diagnosis.
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_build_panic").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("pre-setup panic child writes no report, so the run must fail");
    match &err {
        BatteryError::GpuMissing { exit_code } => assert_eq!(exit_code, &Some(101)),
        other => panic!("pre-setup panic text must preserve the GPU diagnosis, got: {other:?}"),
    }
}

#[test]
fn generic_panic_keeps_plain_no_report_failure() {
    let _slot = common::run_slot();
    // Negative control: a generic panic (no GPU marker substring)
    // with no report must keep the plain Crashed verdict —
    // detection must never mask or rewrite other failures.
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_panic_generic").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("generic-panic child writes no report, so the run must fail");
    match &err {
        BatteryError::Crashed { exit_code, signal } => {
            assert_eq!(exit_code, &Some(101));
            assert_eq!(signal, &None);
        }
        other => panic!("generic-panic child must yield Crashed, got: {other:?}"),
    }
}

#[test]
fn bounded_drain_survives_a_held_pipe() {
    let _slot = common::run_slot();
    // Grandchild-holds-the-pipe regression (timeout path): the child
    // parks forever, so the watchdog trips; its parked GRANDCHILD
    // inherits the stderr pipe and keeps the write end open, so the
    // tee never sees EOF. The old unbounded join() blocked FOREVER
    // on exactly this shape — turning the watchdog's bounded kill
    // into a whole-job hang. The drain must be BOUNDED: the run
    // returns the Timeout verdict within the timeout plus the drain
    // grace, never hanging. The process-group kill must ALSO reap the
    // parked grandchild.
    let pid_file = std::env::temp_dir().join(format!(
        "bevy_playtest_grandchild_pid_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&pid_file);
    std::env::set_var("BATTERY_TEST_PID_FILE", &pid_file);
    let started = std::time::Instant::now();
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_stderr_grandchild").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 3,
        params_override: None,
    })
    .expect_err("parking child writes no report, so the run must fail");
    std::env::remove_var("BATTERY_TEST_PID_FILE");
    match &err {
        BatteryError::Timeout { timeout_secs } => assert_eq!(timeout_secs, &3),
        other => panic!("parking child must trip the watchdog, got: {other:?}"),
    }
    #[cfg(unix)]
    {
        let pid_text = std::fs::read_to_string(&pid_file).expect("grandchild recorded its pid");
        let pid: i32 = pid_text.trim().parse().expect("numeric pid");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            // SAFETY: signal 0 checks liveness of the recorded grandchild pid.
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            if !alive {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "stalled grandchild {pid} must be reaped by the process-group kill"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let _ = std::fs::remove_file(&pid_file);
    // The bound must FAIL against an unbounded (or absurdly
    // lenient) drain, not merely pass on a fast machine: the
    // expected run time is ~3s (watchdog) and a generous drain
    // window would still land near 6s, so 10s leaves room for CI
    // scheduling while keeping a sloppy drain (e.g. a grace in the
    // minutes) a visible FAILURE, not a green run. The parked
    // grandchild (60s) outlives this bound, so the pipe is held
    // for the WHOLE run — the test cannot pass by racing the
    // grandchild's death.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the run hung: watchdog tripped at 3s but the run took \
         {:.1}s — the stderr tee drain must be bounded",
        started.elapsed().as_secs_f32()
    );
}

#[test]
fn held_pipe_does_not_block_exit_diagnosis() {
    let _slot = common::run_slot();
    // Grandchild-holds-the-pipe regression (NORMAL path): the child
    // exits promptly (with 101, no report) while its parked
    // grandchild keeps the stderr pipe open — the tee never sees
    // EOF even though the direct child is reaped. The verdict must
    // still arrive bounded, as plain Crashed (the child's stderr
    // carries no GPU marker), with the grandchild's pipe-holding
    // unable to stall it. Same 10s-bound rationale as the
    // timeout-path sibling above.
    let started = std::time::Instant::now();
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_stderr_grandchild_exit").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 3,
        params_override: None,
    })
    .expect_err("grandchild-spawning child writes no report, so the run must fail");
    match &err {
        BatteryError::Crashed { exit_code, .. } => assert_eq!(exit_code, &Some(101)),
        other => panic!("exit-101 child must yield Crashed, got: {other:?}"),
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the run hung: the child exited promptly but the stderr tee \
         drain must not block on the parked grandchild's pipe \
         ({:.1}s)",
        started.elapsed().as_secs_f32()
    );
}

/// Deterministic OS randomness (Linux): the battery shim is OPT-IN
/// (default off). When enabled it preloads a shim so the game's
/// `getrandom()` is seeded from the scenario seed; two runs of a game
/// that places an entity from OS randomness then build the same world
/// (same digests). Without opt-in (or with disable set) runs must not
/// match (the value is drawn from 997 positions, so a chance match is
/// ~0.1%).
#[cfg(target_os = "linux")]
#[test]
fn os_randomness_is_deterministic_per_seed() {
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!("bevy_playtest_detrng_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario = dir.join("scenario.json");
    std::fs::write(
        &scenario,
        r#"{"bot":{"type":"explorer","seed":5},"duration_s":0.2,"tps":60,"record_digest":true}"#,
    )
    .unwrap();
    let run_seeded = |seed_override: Option<u64>| {
        run_with_config(&BatteryConfig {
            binary: env!("CARGO_BIN_EXE_takeover_demo_rng").to_string(),
            scenario: scenario.to_string_lossy().into_owned(),
            timeout_secs: 60,
            seed_override,
            params_override: None,
        })
        .expect("demo run completes")
    };
    let run = || run_seeded(None);
    let last = |r: &bevy_playtest::report::PlaytestReport| {
        r.state_digest
            .last()
            .map(|d| d.hash)
            .expect("digest recorded")
    };

    // Restore the process env even if an assertion panics, so later
    // tests see the default (shim off).
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: test env mutation, serialized by the run slot.
            unsafe {
                std::env::remove_var(bevy_playtest::battery::ENV_DETRNG_ENABLE);
                std::env::remove_var(bevy_playtest::battery::ENV_DETRNG_DISABLE);
            }
        }
    }
    let _restore = Restore;
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe {
        std::env::remove_var(bevy_playtest::battery::ENV_DETRNG_ENABLE);
        std::env::remove_var(bevy_playtest::battery::ENV_DETRNG_DISABLE);
    }

    // Default: opt-in off, no shim, no interception claim.
    let default_run = run();
    assert!(
        default_run
            .randomness
            .as_deref()
            .unwrap_or("")
            .starts_with("not intercepted: opt-in disabled"),
        "default must be opt-in off: {:?}",
        default_run.randomness
    );

    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_DETRNG_ENABLE, "1") };
    let (a, b) = (run(), run());
    assert_eq!(
        a.randomness.as_deref(),
        Some("intercepted getrandom() (LD_PRELOAD), seed 5"),
        "the battery must say it intercepted randomness"
    );
    assert_eq!(last(&a), last(&b), "same seed must give the same world");

    // A seed sweep's override reseeds the OS randomness too: each member
    // must get its own world, not seed 5's with only the bot changed.
    let swept = run_seeded(Some(6));
    assert_eq!(
        swept.randomness.as_deref(),
        Some("intercepted getrandom() (LD_PRELOAD), seed 6"),
        "the randomness seed must follow seed_override"
    );
    assert_ne!(
        last(&a),
        last(&swept),
        "seed 6 must build a different world"
    );

    // Disable wins over enable.
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_DETRNG_DISABLE, "1") };
    let (c, d) = (run(), run());
    assert!(
        c.randomness
            .as_deref()
            .unwrap_or("")
            .starts_with("not intercepted: disabled"),
        "{:?}",
        c.randomness
    );
    assert_ne!(
        last(&c),
        last(&d),
        "without the shim, OS randomness must differ between runs (else the test proves nothing)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Default parent-side summary: every battery run writes the compact
/// summary + report JSON to stable paths and prints a short line with
/// the summary path. `BEVY_PLAYTEST_SUMMARY=0` is the opt-out.
#[test]
fn summary_is_written_by_default_with_stable_files() {
    let _slot = common::run_slot();
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::remove_var(bevy_playtest::report::__internal::ENV_SUMMARY) };
    assert!(
        bevy_playtest::report::__internal::emit(&dummy_pass_report(), "battery", None).is_some(),
        "emit must render by default (no env needed)"
    );
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo_stock").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 60,
        seed_override: None,
        params_override: None,
    })
    .expect("demo run completes");
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "summary writing must not disturb the verdict"
    );
    let report_path = std::path::PathBuf::from(
        report
            .battery_report_path
            .as_deref()
            .expect("battery stamps its per-run report path"),
    );
    let summary_path = report_path.with_file_name("summary.md");
    assert!(report_path.is_file(), "{}", report_path.display());
    let summary = std::fs::read_to_string(&summary_path).expect("summary written by default");
    assert!(summary.contains("Explored:"), "{summary}");
    assert!(summary.contains("Oracles:"), "{summary}");
    assert!(summary.contains("Verdict: PASS"), "{summary}");
    assert!(summary.contains("seeds: 42"), "{summary}");
    assert!(
        summary.contains(&format!("report: {}", report_path.display())),
        "{summary}"
    );
    let json = std::fs::read_to_string(&report_path).expect("report JSON written by default");
    let parsed: bevy_playtest::report::PlaytestReport =
        serde_json::from_str(&json).expect("stable report JSON parses");
    assert_eq!(parsed.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert_eq!(parsed.effective_seeds, vec![42]);
    let text = bevy_playtest::report::__internal::render_summary(&report, BUILTIN_BATTERY, None);
    assert!(text.contains("Verdict: PASS"), "{text}");
    assert!(
        text.contains(&format!("report: {}", report_path.display())),
        "{text}"
    );
    if let Some(dir) = report_path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn summary_opt_out_writes_no_artifacts_and_cleans_legacy_paths() {
    let _slot = common::run_slot();
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: test env mutation, serialized by the run slot.
            unsafe { std::env::remove_var(bevy_playtest::report::__internal::ENV_SUMMARY) };
        }
    }
    let legacy_dir = std::path::Path::new(bevy_playtest::report::__internal::ARTIFACT_DIR);
    std::fs::create_dir_all(legacy_dir).unwrap();
    let stale_summary = legacy_dir.join("summary.md");
    let stale_report = legacy_dir.join("report.json");
    std::fs::write(&stale_summary, "stale PASS").unwrap();
    std::fs::write(&stale_report, "{}").unwrap();
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::report::__internal::ENV_SUMMARY, "0") };
    let restore = Restore;
    let report = run_with_config(&BatteryConfig {
        binary: env!("CARGO_BIN_EXE_takeover_demo_stock").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 60,
        seed_override: None,
        params_override: None,
    })
    .expect("demo run completes");
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    assert!(report.battery_report_path.is_none());
    assert_eq!(report.effective_seeds, vec![42]);
    assert!(!stale_summary.exists());
    assert!(!stale_report.exists());
    drop(restore);
}

#[test]
fn early_failure_cleans_stale_legacy_artifacts_without_writing_pass_summary() {
    let _slot = common::run_slot();
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::remove_var(bevy_playtest::report::__internal::ENV_SUMMARY) };
    let dir = std::path::Path::new(bevy_playtest::report::__internal::ARTIFACT_DIR);
    std::fs::create_dir_all(dir).unwrap();
    let stale_summary = dir.join("summary.md");
    let stale_report = dir.join("report.json");
    std::fs::write(&stale_summary, "Verdict: PASS").unwrap();
    std::fs::write(&stale_report, "{}").unwrap();
    let err = run_with_config(&BatteryConfig {
        binary: "/definitely/not/a/game/binary".to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 1,
        seed_override: None,
        params_override: None,
    })
    .expect_err("missing binary is an infrastructure error");
    assert!(matches!(
        err,
        bevy_playtest::battery::BatteryError::Spawn(_)
    ));
    assert!(!stale_summary.exists(), "stale PASS summary must be gone");
    assert!(!stale_report.exists(), "stale report must be gone");
}

/// Minimal hand-built passing report for the `emit` seam pin: the
/// seam needs a report-shaped value, not a game run — the renderer
/// itself is unit-tested in `summary::tests`.
fn dummy_pass_report() -> bevy_playtest::report::PlaytestReport {
    serde_json::from_str(
        r#"{
            "schema_version": 1,
            "status": "pass",
            "violations": [],
            "metrics": {"input_count": 0, "frame_count": 0,
                        "worst_frame_ms": 0.0, "crash_detected": false},
            "frame_count": 0,
            "tps": 60,
            "simulated_duration_s": 0.0,
            "wall_time_s": 0.0,
            "action_log": [],
            "input_trace": [],
            "harness_mode": "in_process"
        }"#,
    )
    .expect("dummy report parses")
}

/// An env knob and a `params_override` carrying
/// `battery_explore_captures` COMPETE for the same key. Ambiguity is
/// a config error, never a silent winner.
#[test]
fn battery_knob_colliding_with_params_override_key_rejects() {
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
    let overrides =
        bevy_playtest::scenario::parse_env_params(r#"{"params":{"battery_explore_captures": 3}}"#)
            .unwrap();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_battery_knob_collision_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: Some(overrides),
    })
    .expect_err("two owners for one key must fail the run");
    match &err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(
                reason.contains("battery_explore_captures") && reason.contains("compete"),
                "collision rejection must name the competing key: {reason}"
            );
        }
        other => panic!("collision must be a config error, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// r1 NIT 2 + NIT 5 folds: a typo'd `BEVY_PLAYTEST_EXPLORE_CAPTURES`
/// is a CONFIG error (never a spawn-shaped claim), and a knob set
/// with a NON-battery scenario path (a file) is likewise a config
/// error — the key would substitute nowhere (the duration-variant
/// battery is a file from the child's perspective too).
#[test]
fn battery_knob_misconfigurations_fail_as_config_errors() {
    let _slot = common::run_slot();
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: test env mutation, serialized by the run slot.
            unsafe { std::env::remove_var(bevy_playtest::battery::ENV_EXPLORE_CAPTURES) };
        }
    }

    // Typo'd env value -> ConfigRejected naming the env var.
    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_EXPLORE_CAPTURES, "many") };
    let restore = Restore;
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("typo'd knob must fail the run");
    match &err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(
                reason.contains(bevy_playtest::battery::ENV_EXPLORE_CAPTURES),
                "rejection must name the env var: {reason}"
            );
        }
        other => panic!("typo'd knob must be a config error, got {other:?}"),
    }
    drop(restore);

    // SAFETY: test env mutation, serialized by the run slot.
    unsafe { std::env::set_var(bevy_playtest::battery::ENV_EXPLORE_CAPTURES, "2") };
    let restore = Restore;

    // Legal value + NON-battery scenario -> ConfigRejected: the
    // knob has no landing zone on a file scenario. A tiny file
    // scenario suffices — the parent rejects BEFORE any spawn.
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_battery_knob_route_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("scenario.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60}"#,
    )
    .unwrap();
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo").to_string(),
        scenario: scenario_path.to_string_lossy().into_owned(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("knob on a file scenario has no landing zone");
    match &err {
        BatteryError::ConfigRejected { reason, .. } => {
            assert!(
                reason.contains("builtin"),
                "routing rejection must name the builtin-battery restriction: {reason}"
            );
        }
        other => panic!("routing must be a config error, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    drop(restore);
}

#[test]
fn stderr_capture_is_capped_to_tail() {
    let _slot = common::run_slot();
    // Child writes the GPU marker FIRST then >64KiB of stderr. The retained
    // tail is capped, so the marker is evicted and classification stays a
    // plain crash (never GpuMissing from unbounded head retention).
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_output_spam").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("spam child writes no report, so the run must fail");
    match &err {
        BatteryError::Crashed { exit_code, .. } => assert_eq!(exit_code, &Some(101)),
        other => panic!("head marker must be evicted by capped tail capture, got: {other:?}"),
    }
}

#[test]
fn child_outcomes_distinguish_crash_report_from_no_report() {
    let _slot = common::run_slot();
    // A child whose panic is caught by the takeover writes a Crash report:
    // returned as Ok(report), distinct from a no-report death below.
    let report = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_crash").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect("crash-report child completes with a report");
    assert!(
        report.status.is_crash(),
        "expected Crash report: {:?}",
        report.status
    );
    // No-report clean exit stays NoReport (cwd_check exits 0).
    let no_report = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_cwd_check").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
    .expect_err("clean no-report child is an infrastructure failure");
    match &no_report {
        BatteryError::NoReport { exit_code } => assert_eq!(exit_code, &Some(0)),
        other => panic!("expected NoReport, got {other:?}"),
    }
}

#[test]
fn unrepresentable_battery_timeout_is_rejected_not_disabled() {
    let _slot = common::run_slot();
    let err = run_with_config(&BatteryConfig {
        seed_override: None,
        binary: "does-not-matter".to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: u64::MAX,
        params_override: None,
    })
    .expect_err("unrepresentable watchdog timeout must fail closed");
    match &err {
        BatteryError::InvalidTimeout { timeout_secs } => assert_eq!(timeout_secs, &u64::MAX),
        other => panic!("expected InvalidTimeout, got {other:?}"),
    }
}

struct FixtureEnv;

impl FixtureEnv {
    fn set(kind: &str, exit_code: Option<i32>, abort: bool) -> Self {
        // SAFETY: test env mutation, serialized by the run slot.
        unsafe {
            std::env::set_var("BATTERY_TEST_REPORT_KIND", kind);
            match exit_code {
                Some(code) => std::env::set_var("BATTERY_TEST_EXIT_CODE", code.to_string()),
                None => std::env::remove_var("BATTERY_TEST_EXIT_CODE"),
            }
            if abort {
                std::env::set_var("BATTERY_TEST_ABORT", "1");
            } else {
                std::env::remove_var("BATTERY_TEST_ABORT");
            }
        }
        Self
    }
}

impl Drop for FixtureEnv {
    fn drop(&mut self) {
        // SAFETY: test env mutation, serialized by the run slot.
        unsafe {
            std::env::remove_var("BATTERY_TEST_REPORT_KIND");
            std::env::remove_var("BATTERY_TEST_EXIT_CODE");
            std::env::remove_var("BATTERY_TEST_ABORT");
        }
    }
}

fn run_fixture(
    kind: &str,
    exit_code: Option<i32>,
    abort: bool,
) -> Result<bevy_playtest::report::PlaytestReport, BatteryError> {
    let _env = FixtureEnv::set(kind, exit_code, abort);
    run_with_config(&BatteryConfig {
        seed_override: None,
        binary: env!("CARGO_BIN_EXE_takeover_demo_report_exit").to_string(),
        scenario: BUILTIN_BATTERY.to_string(),
        timeout_secs: 30,
        params_override: None,
    })
}

#[test]
fn report_exit_consistency_accepts_matching_outcomes() {
    let _slot = common::run_slot();
    use bevy_playtest::report::PlaytestStatus;

    let pass = run_fixture("pass", None, false).expect("pass report with exit 0 is consistent");
    assert_eq!(pass.status, PlaytestStatus::Pass);

    let failure = run_fixture("game_failure", None, false)
        .expect("game_failure report with exit 1 is consistent");
    assert!(failure.status.is_game_failure());

    let crash = run_fixture("crash", None, false).expect("crash report with exit 2 is consistent");
    assert!(crash.status.is_crash());

    let inconclusive = run_fixture("inconclusive", None, false)
        .expect("inconclusive report with exit 4 is consistent");
    assert!(inconclusive.status.is_inconclusive());

    let err = run_fixture("config_rejected", None, false)
        .expect_err("config rejection stays a distinct infrastructure error");
    match err {
        BatteryError::ConfigRejected { reason, exit_code } => {
            assert_eq!(exit_code, Some(3));
            assert!(reason.contains("fixture config rejection"), "{reason}");
        }
        other => panic!("expected ConfigRejected, got {other:?}"),
    }
}

#[test]
fn report_exit_consistency_rejects_mismatches_and_retains_report() {
    let _slot = common::run_slot();
    use bevy_playtest::report::PlaytestStatus;

    let cases = [
        ("pass", 1, PlaytestStatus::Pass, 0),
        ("pass", 3, PlaytestStatus::Pass, 0),
        (
            "game_failure",
            0,
            PlaytestStatus::GameFailure {
                first_unmet: None,
                tick: None,
                observed: None,
                last_input: None,
            },
            1,
        ),
        (
            "crash",
            0,
            PlaytestStatus::Crash {
                phase: "run".to_string(),
                message: Some("fixture crash".to_string()),
                location: None,
            },
            2,
        ),
        (
            "inconclusive",
            0,
            PlaytestStatus::Inconclusive {
                reason: "fixture inconclusive".to_string(),
            },
            4,
        ),
        (
            "config_rejected",
            0,
            PlaytestStatus::ConfigRejected {
                errors: vec!["fixture config rejection".to_string()],
            },
            3,
        ),
    ];
    for (kind, actual_exit, expected_status, expected_code) in cases {
        let err = run_fixture(kind, Some(actual_exit), false)
            .expect_err("inconsistent report/exit pair must be rejected");
        match &err {
            BatteryError::ReportExitMismatch {
                expected_exit_code,
                exit_code,
                signal,
                report,
            } => {
                assert_eq!(*expected_exit_code, expected_code, "{kind}");
                assert_eq!(*exit_code, Some(actual_exit), "{kind}");
                assert_eq!(*signal, None, "{kind}");
                assert_eq!(report.status, expected_status, "{kind}");
            }
            other => panic!("{kind}: expected ReportExitMismatch, got {other:?}"),
        }
        assert_eq!(
            err.report().map(|r| &r.status),
            Some(&expected_status),
            "{kind}: parsed report must be retained as evidence"
        );
    }

    // A passing report followed by an abort/fatal signal is never clean.
    let err = run_fixture("pass", None, true)
        .expect_err("passing report followed by abort must be rejected");
    match &err {
        BatteryError::ReportExitMismatch {
            expected_exit_code,
            exit_code,
            signal,
            report,
        } => {
            assert_eq!(*expected_exit_code, 0);
            assert_eq!(*exit_code, None);
            #[cfg(unix)]
            assert!(signal.is_some(), "abort must surface as a fatal signal");
            let _ = (signal, exit_code);
            assert_eq!(report.status, PlaytestStatus::Pass);
        }
        other => panic!("expected ReportExitMismatch, got {other:?}"),
    }
    assert_eq!(err.report().map(|r| &r.status), Some(&PlaytestStatus::Pass));
}

#[test]
fn run_and_expect_clean_rejects_inconsistent_report_exit() {
    let _slot = common::run_slot();
    let _env = FixtureEnv::set("pass", Some(1), false);
    let result = std::panic::catch_unwind(|| {
        bevy_playtest::battery::run_and_expect_clean(
            env!("CARGO_BIN_EXE_takeover_demo_report_exit"),
            BUILTIN_BATTERY,
        );
    });
    let panic = result.expect_err("clean assertion must not accept a mismatch");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("<non-string panic>");
    assert!(msg.contains("terminated inconsistently"), "{msg}");
    assert!(msg.contains("retained as evidence"), "{msg}");
}

#[test]
fn no_report_outcomes_are_preserved_for_fixture_child() {
    let _slot = common::run_slot();
    let clean =
        run_fixture("none", Some(0), false).expect_err("clean exit without report stays NoReport");
    match clean {
        BatteryError::NoReport { exit_code } => assert_eq!(exit_code, Some(0)),
        other => panic!("expected NoReport, got {other:?}"),
    }
    let crashed =
        run_fixture("none", Some(7), false).expect_err("nonzero exit without report stays Crashed");
    match crashed {
        BatteryError::Crashed { exit_code, signal } => {
            assert_eq!(exit_code, Some(7));
            assert_eq!(signal, None);
        }
        other => panic!("expected Crashed, got {other:?}"),
    }
    let aborted =
        run_fixture("none", None, true).expect_err("signal death without report stays Crashed");
    match aborted {
        BatteryError::Crashed { exit_code, signal } => {
            assert_eq!(exit_code, None);
            #[cfg(unix)]
            assert!(signal.is_some());
            #[cfg(not(unix))]
            let _ = signal;
        }
        other => panic!("expected Crashed, got {other:?}"),
    }
}

fn parse_rerun_env(rerun: &str, key: &str) -> String {
    let marker = format!("{key}='");
    let start = rerun
        .find(&marker)
        .unwrap_or_else(|| panic!("rerun missing {key}: {rerun}"))
        + marker.len();
    let end = rerun[start..]
        .find('\'')
        .map(|i| start + i)
        .expect("quoted env value");
    rerun[start..end].to_string()
}

fn assert_no_ancestor_symlink(cwd: &std::path::Path) {
    let cwd_real = std::fs::canonicalize(cwd).expect("canonicalize rerun cwd");
    let entries = std::fs::read_dir(cwd).expect("read rerun cwd");
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(target) = std::fs::canonicalize(&path) else {
            continue;
        };
        assert!(
            !cwd_real.starts_with(&target),
            "rerun cwd symlink {} resolves to ancestor {} (self-referential loop)",
            path.display(),
            target.display()
        );
    }
}

/// The rerun command printed during a battery run must remain
/// executable after the battery removes its throwaway workdir: it
/// points at durable scenario/report paths and recreates the battery's
/// isolated working-directory/environment arrangement.
#[cfg(unix)]
#[test]
fn battery_rerun_command_is_executable_after_cleanup() {
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_durable_rerun_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("fail.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"scripted","key_presses":[{"key":"KeyW","frame":1}]},
            "duration_s":0.1,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds",
                          "min_x":-1.0,"max_x":1.0}]}"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_takeover_demo_battery"))
        .env(
            "BATTERY_TEST_GAME_BINARY",
            env!("CARGO_BIN_EXE_takeover_demo"),
        )
        .env("BATTERY_TEST_SCENARIO_PATH", &scenario_path)
        .output()
        .expect("spawn battery harness parent");
    assert!(
        out.status.success(),
        "battery harness failed: status {:?}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let rerun = stderr
        .lines()
        .find_map(|line| line.strip_prefix("bevy_playtest: rerun: "))
        .unwrap_or_else(|| panic!("missing printed rerun command in stderr:\n{stderr}"))
        .to_string();
    assert!(
        !rerun.contains("bevy_playtest_battery_"),
        "rerun must not reference the deleted throwaway run directory: {rerun}"
    );
    assert!(
        rerun.contains("HOME="),
        "rerun must recreate env isolation: {rerun}"
    );
    assert!(
        rerun.contains("BEVY_PLAYTEST_SCENARIO="),
        "rerun must restore the scenario: {rerun}"
    );

    let rerun_out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&rerun)
        .output()
        .expect("execute captured rerun command");
    assert_eq!(
        rerun_out.status.code(),
        Some(1),
        "rerun must reproduce game_failure exit 1\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&rerun_out.stdout),
        String::from_utf8_lossy(&rerun_out.stderr),
    );

    let rerun_cwd = std::path::PathBuf::from(parse_rerun_env(&rerun, "HOME"));
    assert_no_ancestor_symlink(&rerun_cwd);
    let report_path = std::path::PathBuf::from(parse_rerun_env(&rerun, "BEVY_PLAYTEST_REPORT"));
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).expect("rerun report written"))
            .expect("rerun report parses");
    assert!(
        report["status"].get("game_failure").is_some(),
        "rerun must reproduce the expected failure: {report}"
    );
    assert!(
        report["violations"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|v| v["rule"] == "nodes_in_bounds")),
        "rerun report must carry the expected violation: {report}"
    );
    if let Some(parent) = report_path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Duration-overridden battery runs materialize a resolved scenario
/// variant. That durable copy must survive battery cleanup and the
/// captured rerun must execute against it and reproduce the failure.
#[cfg(all(unix, feature = "tooling"))]
#[test]
fn battery_duration_rerun_uses_persisted_variant_after_cleanup() {
    let _slot = common::run_slot();
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_duration_rerun_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("fail.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"scripted","key_presses":[{"key":"KeyW","frame":1}]},
            "duration_s":10.0,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds",
                          "min_x":-1.0,"max_x":1.0}]}"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_takeover_demo_battery"))
        .env(
            "BATTERY_TEST_GAME_BINARY",
            env!("CARGO_BIN_EXE_takeover_demo"),
        )
        .env("BATTERY_TEST_SCENARIO_PATH", &scenario_path)
        .env("BATTERY_TEST_DURATION_S", "0.1")
        .output()
        .expect("spawn battery harness parent");
    assert!(
        out.status.success(),
        "battery harness failed: status {:?}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let rerun = stderr
        .lines()
        .find_map(|line| line.strip_prefix("bevy_playtest: rerun: "))
        .unwrap_or_else(|| panic!("missing printed rerun command in stderr:\n{stderr}"))
        .to_string();
    assert!(
        !rerun.contains("bevy_playtest_battery_"),
        "rerun must not reference the deleted throwaway run directory: {rerun}"
    );
    let rerun_cwd = std::path::PathBuf::from(parse_rerun_env(&rerun, "HOME"));
    assert_no_ancestor_symlink(&rerun_cwd);
    let rerun_scenario =
        std::path::PathBuf::from(parse_rerun_env(&rerun, "BEVY_PLAYTEST_SCENARIO"));
    // Delete the caller's original scenario before rerunning: the rerun
    // must depend only on the persisted resolved variant.
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        rerun_scenario.is_file(),
        "persisted duration scenario must survive cleanup: {}",
        rerun_scenario.display()
    );
    assert_ne!(
        rerun_scenario, scenario_path,
        "duration rerun must target the persisted resolved variant"
    );

    let rerun_out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&rerun)
        .output()
        .expect("execute captured rerun command");
    assert_eq!(
        rerun_out.status.code(),
        Some(1),
        "duration rerun must reproduce game_failure exit 1\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&rerun_out.stdout),
        String::from_utf8_lossy(&rerun_out.stderr),
    );
    let report_path = std::path::PathBuf::from(parse_rerun_env(&rerun, "BEVY_PLAYTEST_REPORT"));
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).expect("rerun report written"))
            .expect("rerun report parses");
    assert!(
        report["status"].get("game_failure").is_some(),
        "duration rerun must reproduce the expected failure: {report}"
    );
    assert!(
        report["violations"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|v| v["rule"] == "nodes_in_bounds")),
        "duration rerun report must carry the expected violation: {report}"
    );
    if let Some(parent) = report_path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}
