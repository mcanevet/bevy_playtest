//! End-to-end takeover tests for `PlaytestPlugin`.
//!
//! The "game" is `examples/takeover_demo.rs` (a tiny headless Bevy app
//! with PlaytestPlugin and a moving entity), spawned as a child
//! process per case.
//!
//! Cases:
//! - happy path: scenario env set -> exit 0 (Pass), report written
//! - fail path: invariant violation -> exit 1
//! - missing scenario file / invalid JSON / schema-rejected /
//!   unknown env var -> exit 3 with stderr diagnostics
//! - inert: no env var -> normal exit 0, no report written
//! - hard-fail: winit present alongside takeover -> exit 3 (covered by
//!   `takeover_demo_winit` under the takeover feature)

#![cfg(feature = "takeover")]

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_playtest::plugin::{exit_code, ENV_REPORT, ENV_SCENARIO};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

fn unique_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_takeover_e2e_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn game_binary() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo"));
    assert!(path.is_file(), "example binary missing: {path:?}");
    path
}

fn spawn_game(
    scenario: Option<&str>,
    report: Option<&str>,
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    let mut cmd = Command::new(game_binary());
    cmd.env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env_remove("BEVY_PLAYTEST_HEADLESS");

    if let Some(scenario) = scenario {
        cmd.env(ENV_SCENARIO, scenario);
    }
    if let Some(report) = report {
        cmd.env(ENV_REPORT, report);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn example")
}

fn assert_stderr_contains(out: &std::process::Output, needle: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(needle), "stderr: {stderr}");
}

#[test]
fn takeover_end_to_end_pass_and_fail() {
    let _slot = common::run_slot();
    let dir = unique_dir("outcome");

    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60}"#,
    )
    .unwrap();
    let out = spawn_game(
        Some(scenario_path.to_str().unwrap()),
        Some(report_path.to_str().unwrap()),
        &[],
    );
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("report written to"),
        "child must print the report path: {stdout}"
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
    assert!(report["frame_count"].as_u64().unwrap() >= 1, "{report}");

    let scenario_path = dir.join("fail.json");
    let report_path = dir.join("fail.report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds",
                          "min_x":-1.0,"max_x":1.0}]}"#,
    )
    .unwrap();
    let out = spawn_game(
        Some(scenario_path.to_str().unwrap()),
        Some(report_path.to_str().unwrap()),
        &[],
    );
    assert_eq!(out.status.code(), Some(exit_code::FAIL));
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "fail", "{report}");
    // The fail must come from THE declared invariant (bounds), not from
    // an unrelated violation (e.g. a stray error log) — otherwise the
    // test proves nothing about invariant evaluation itself.
    let rules = all_rules(&report);
    assert!(
        rules.contains(&"nodes_in_bounds"),
        "expected nodes_in_bounds among {rules:?}: {report}"
    );
}

#[test]
fn takeover_config_errors() {
    let _slot = common::run_slot();
    let dir = unique_dir("errors");

    let out = spawn_game(Some("/nonexistent/scenario.json"), None, &[]);
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    assert_stderr_contains(&out, "cannot read scenario");

    let bad = dir.join("bad.json");
    std::fs::write(&bad, "{not json").unwrap();
    let out = spawn_game(Some(bad.to_str().unwrap()), None, &[]);
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    assert_stderr_contains(&out, "invalid scenario");

    let bad = dir.join("rejected.json");
    let mut f = std::fs::File::create(&bad).unwrap();
    writeln!(
        f,
        r#"{{"bot":{{"type":"explorer","seed":1}},"duration_s":-1.0,"tps":60}}"#
    )
    .unwrap();
    let out = spawn_game(Some(bad.to_str().unwrap()), None, &[]);
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    assert_stderr_contains(&out, "scenario");

    let out = spawn_game(
        Some("/nonexistent/scenario.json"),
        None,
        &[("BEVY_PLAYTEST_TURBO", "1")],
    );
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    assert_stderr_contains(&out, "BEVY_PLAYTEST_TURBO");
}

/// B3 (roundtable v0.25): the report-always contract holds on the
/// exit-3 path too. A load-rejected takeover must leave a
/// machine-readable rejection skeleton at the derived report path
/// — one `config_error` violation carrying the reason — so a
/// battery parent distinguishes "config rejected" from "crashed
/// with no report" without parsing stderr. Litmus pair: the
/// rejection fires the skeleton, the clean load does not (its
/// report is the ordinary run report, no `config_error` entry).
#[test]
fn takeover_rejection_writes_skeleton_report() {
    let _slot = common::run_slot();
    let dir = unique_dir("skeleton");

    // RED side: schema-rejected scenario → exit 3 + skeleton report.
    let bad = dir.join("rejected.json");
    let mut f = std::fs::File::create(&bad).unwrap();
    writeln!(
        f,
        r#"{{"bot":{{"type":"explorer","seed":1}},"duration_s":-1.0,"tps":60}}"#
    )
    .unwrap();
    let report_path = dir.join("rejected.json.report.json");
    let out = spawn_game(Some(bad.to_str().unwrap()), None, &[]);
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    let text = std::fs::read_to_string(&report_path)
        .unwrap_or_else(|_| panic!("no rejection skeleton at {report_path:?}"));
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["status"], "fail", "skeleton status: {text}");
    assert_eq!(report["harness_mode"], "takeover_config");
    let violations = report["violations"].as_array().unwrap();
    assert!(
        violations
            .iter()
            .any(|v| v["rule"] == "config_error" && !v["detail"].as_str().unwrap().is_empty()),
        "skeleton must carry a config_error entry with the reason: {text}"
    );

    // GREEN side (negative control): an explicit ENV_REPORT must be
    // honored by the skeleton path — the parent chooses the path.
    let bad2 = dir.join("rejected2.json");
    std::fs::write(&bad2, "{not json").unwrap();
    let explicit = dir.join("explicit-skeleton.json");
    let out = spawn_game(
        Some(bad2.to_str().unwrap()),
        Some(explicit.to_str().unwrap()),
        &[],
    );
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    let text = std::fs::read_to_string(&explicit)
        .unwrap_or_else(|_| panic!("no skeleton at explicit {explicit:?}"));
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["violations"][0]["rule"], "config_error");

    // Discriminating control: a PASSING run's report never carries a
    // config_error entry (the skeleton fires on rejection only).
    let good = dir.join("good.json");
    std::fs::write(
        &good,
        r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.5,"tps":60}"#,
    )
    .unwrap();
    let good_report = dir.join("good.json.report.json");
    spawn_game(Some(good.to_str().unwrap()), None, &[]);
    let text = std::fs::read_to_string(&good_report).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let violations = report["violations"].as_array().cloned().unwrap_or_default();
    assert!(
        !violations.iter().any(|v| v["rule"] == "config_error"),
        "a passing run must never carry config_error: {text}"
    );
}

#[test]
fn takeover_inert_without_env() {
    let _slot = common::run_slot();
    let dir = unique_dir("inert");
    let sentinel = dir.join("sentinel");
    std::fs::write(&sentinel, b"x").unwrap();
    let out = spawn_game(None, Some(sentinel.to_str().unwrap()), &[]);
    assert_eq!(out.status.code(), Some(0), "inert run must exit normally");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("report written to"),
        "inert run must not write a report: {stdout}"
    );
}

#[test]
fn takeover_default_plugins_headless_succeeds() {
    let _slot = common::run_slot();
    if !cfg!(feature = "takeover") {
        return;
    }
    let dir = unique_dir("winit_ok");
    let report_path = dir.join("report.json");
    let path = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_winit"));
    let out = Command::new(&path)
        .env(ENV_SCENARIO, "smoke")
        .env(ENV_REPORT, report_path.to_str().unwrap())
        .output()
        .expect("spawn winit demo");
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
}

#[test]
fn headless_env_with_winit_hard_fails() {
    let _slot = common::run_slot();
    // Doc contract: BEVY_PLAYTEST_HEADLESS alone (no scenario, so no
    // runner swap) must refuse loudly if WinitPlugin is present —
    // a window would open otherwise. Uses the RAW-winit demo (stock
    // DefaultPlugins), not the PlaytestDefaultPlugins demos, which
    // drop WinitPlugin themselves and thus never hit this assert.
    //
    // Two loud outcomes are acceptable depending on host:
    //  - display-ful host (macOS dev machines): our assert_headless
    //    fires at PlaytestPlugin::build -> exit 3 with an explanatory
    //    message, before winit opens a window.
    //  - display-less host (Linux CI): bevy_winit 0.20 builds its
    //    event loop eagerly at DefaultPlugins-build time, BEFORE
    //    PlaytestPlugin builds, and panics (exit 101) with "Failed to
    //    build event loop". We never reach assert_headless. That is
    //    still a loud, non-window failure, so we accept it.
    if !cfg!(feature = "takeover") {
        return;
    }
    let path = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_raw_winit"));
    let out = Command::new(&path)
        .env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env("BEVY_PLAYTEST_HEADLESS", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code();
    match code {
        Some(exit_code::CONFIG_ERROR) => assert!(
            stderr.contains("WinitPlugin") || stderr.contains("window"),
            "exit-3 stderr must explain the headless refusal: {stderr}"
        ),
        // bevy_winit's eager event-loop panic on display-less hosts
        // (see comment above); happens before our assert can fire.
        Some(101) => assert!(
            stderr.contains("Failed to build event loop"),
            "exit-101 must be the winit event-loop panic: {stderr}"
        ),
        other => panic!(
            "expected exit 3 (assert_headless) or 101 (winit event-loop \
             panic on display-less hosts), got {other:?}; \
             stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            stderr
        ),
    }
}

#[test]
fn headless_env_alone_asserts_and_exits_normally() {
    let _slot = common::run_slot();
    let dir = unique_dir("headless");
    let out = Command::new(game_binary())
        .env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env("BEVY_PLAYTEST_HEADLESS", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("report written to"),
        "headless-assert must not run a scenario: {stdout}"
    );
    let _ = dir;
}

#[test]
fn headless_env_with_winit_works() {
    let _slot = common::run_slot();
    let path = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_winit"));
    let dir = unique_dir("headless_winit");
    let report_path = dir.join("report.json");
    let out = Command::new(&path)
        .env(ENV_SCENARIO, "smoke")
        .env(ENV_REPORT, report_path.to_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
}

#[test]
fn smoke_literal_runs_builtin_and_marks_provenance() {
    let _slot = common::run_slot();
    let dir = unique_dir("smoke");
    let report_path = dir.join("smoke.report.json");
    let out = Command::new(game_binary())
        .env(ENV_SCENARIO, "smoke")
        .env(ENV_REPORT, report_path.to_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout: {}
stderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
    assert_eq!(report["scenario_source"], "builtin_smoke", "{report}");
    assert_eq!(report["frame_count"].as_u64().unwrap(), 300, "{report}");
}

#[test]
fn smoke_report_defaults_to_cwd() {
    let _slot = common::run_slot();
    let dir = unique_dir("smoke_cwd");
    let out = Command::new(game_binary())
        .env(ENV_SCENARIO, "smoke")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit_code::PASS));
    let default_report = dir.join("bevy_playtest-smoke.report.json");
    assert!(default_report.is_file(), "smoke default report missing");
}

#[test]
fn smoke_typo_is_treated_as_a_file_path() {
    let _slot = common::run_slot();
    // Since the exit-3 rejection-skeleton slice, a rejected load
    // WRITES a report artifact (the report-always contract) — so the
    // child gets its own cwd, keeping the derived SMOKE.report.json
    // out of the repo root.
    let dir = unique_dir("smoke_typo");
    for wrong in ["SMOKE", "Smoke"] {
        let out = Command::new(game_binary())
            .env(ENV_SCENARIO, wrong)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(exit_code::CONFIG_ERROR),
            "'{wrong}' must be file-path treated"
        );
        assert_stderr_contains(&out, "cannot read scenario");
    }
}

#[test]
fn all_selector_runs_on_stock_game_without_annotations() {
    let _slot = common::run_slot();
    let stock = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_stock"));
    let dir = unique_dir("stock");

    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds",
                          "target_selector":"all",
                          "min_x":-5.0,"max_x":5.0}]}"#,
    )
    .unwrap();
    let out = Command::new(&stock)
        .env(ENV_SCENARIO, &scenario_path)
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stock game with all-selector must pass: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");

    let tight = dir.join("tight.json");
    let tight_report = dir.join("tight.report.json");
    std::fs::write(
        &tight,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds",
                          "target_selector":"all",
                          "min_x":-0.5,"max_x":0.5}]}"#,
    )
    .unwrap();
    let out = Command::new(&stock)
        .env(ENV_SCENARIO, &tight)
        .env(ENV_REPORT, &tight_report)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit_code::FAIL));
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&tight_report).unwrap()).unwrap();
    assert_eq!(report["status"], "fail", "{report}");
}

#[test]
fn invariant_with_zero_entities_fires_vacuous_invariant() {
    let _slot = common::run_slot();
    let empty = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_empty"));
    let dir = unique_dir("empty_vacuous");

    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "invariants":[{"name":"bounds","rule":"nodes_in_bounds"}]}"#,
    )
    .unwrap();
    let out = Command::new(&empty)
        .env(ENV_SCENARIO, &scenario_path)
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::FAIL),
        "invariant matching zero entities must Fail loudly"
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let violations = report["violations"].as_array().unwrap();
    assert!(
        violations.iter().any(|v| v["rule"] == "vacuous_invariant"),
        "must flag vacuous_invariant: {report}"
    );
}

#[test]
fn replay_verification_passes_on_deterministic_stock_game() {
    let _slot = common::run_slot();
    let stock = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_stock"));
    let dir = unique_dir("replay_ok");
    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "verify_replay":true}"#,
    )
    .unwrap();
    let out = Command::new(&stock)
        .env(ENV_SCENARIO, &scenario_path)
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
    // Wire pin: the subprocess two-pass mechanism attests performance
    // through the takeover path too.
    assert_eq!(report["replay_verified"], true, "{report}");
}

#[test]
fn replay_divergence_fails_on_nondeterministic_stock_game() {
    let _slot = common::run_slot();
    let nondet = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_nondet"));
    let dir = unique_dir("replay_div");
    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "verify_replay":true}"#,
    )
    .unwrap();
    let out = Command::new(&nondet)
        .env(ENV_SCENARIO, &scenario_path)
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::FAIL),
        "wall-clock nondeterminism must fail: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "fail", "{report}");
    let rules: Vec<&str> = report["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["rule"].as_str().unwrap())
        .collect();
    assert!(
        rules.contains(&"replay_divergence"),
        "expected replay_divergence among {rules:?}"
    );
    // Wire pin: a divergence finding means the mechanism RAN — the
    // attestation stays true (performance, never outcome).
    assert_eq!(report["replay_verified"], true, "{report}");
}

/// Takeover-mode digest handoff, end to end: a game whose only
/// nondeterminism is a wall-clock-driven REFLECTED RESOURCE must be
/// flagged when `record_digest: true` (pass-B child writes the digest
/// series, parent reads and compares it) — while the narrow
/// fingerprint-only run of the same game stays blind and passes.
/// Guards the child->parent digest file handoff; a regression there
/// would leave takeover reports blind while in-process tests stay
/// green.
#[test]
fn digest_divergence_fires_on_resource_nondeterminism_in_takeover() {
    let _slot = common::run_slot();
    let nondet_resource = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_nondet_resource"));
    let dir = unique_dir("replay_digest_div");

    // Control: without record_digest, the narrow fingerprint is blind
    // to resource-only nondeterminism, so the run passes.
    let scenario_control = dir.join("scenario_control.json");
    let report_control = dir.join("report_control.json");
    std::fs::write(
        &scenario_control,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "verify_replay":true,"record_digest":false}"#,
    )
    .unwrap();
    let out = Command::new(&nondet_resource)
        .env(ENV_SCENARIO, &scenario_control)
        .env(ENV_REPORT, &report_control)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "control: fingerprint-only replay must stay blind to resource-only \
         nondeterminism: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );

    // With record_digest, the digest series comparison must catch the
    // divergence the fingerprint missed.
    let scenario_digest = dir.join("scenario_digest.json");
    let report_digest = dir.join("report_digest.json");
    std::fs::write(
        &scenario_digest,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "verify_replay":true,"record_digest":true}"#,
    )
    .unwrap();
    let out = Command::new(&nondet_resource)
        .env(ENV_SCENARIO, &scenario_digest)
        .env(ENV_REPORT, &report_digest)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::FAIL),
        "record_digest must flag resource-only nondeterminism in takeover: \
         stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_digest).unwrap()).unwrap();
    assert_eq!(report["status"], "fail", "{report}");
    let rules: Vec<&str> = report["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["rule"].as_str().unwrap())
        .collect();
    assert!(
        rules.contains(&"replay_divergence"),
        "expected replay_divergence among {rules:?}"
    );
    // The digest series must be attached to the report (handoff worked
    // end to end, and the failure evidence cites the digest, not just
    // the fingerprint).
    let has_digest = report["state_digest"]
        .as_array()
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    assert!(has_digest, "state_digest series missing from report");
}

/// A game whose only entity despawns just before the run ends is NOT
/// vacuous: the oracles observed it during the run. Regression test
/// for the post-hoc world-query vacuity guard (false positive).
#[test]
fn transient_entities_are_not_vacuous() {
    let _slot = common::run_slot();
    let dir = unique_dir("transient");
    let report_path = dir.join("report.json");
    let out = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_transient")))
        .env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env(ENV_SCENARIO, "smoke")
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "transient-entity game must pass: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
    let rules = all_rules(&report);
    assert!(
        !rules.contains(&"vacuous_run"),
        "entities observed during the run — must not be vacuous: {report}"
    );
    assert!(
        !rules.contains(&"frozen_world"),
        "entity moved while alive — frozen_world must not fire: {report}"
    );
}

/// A game with NO entities at all is vacuous: a Pass on an empty world
/// proves nothing. The vacuity guard must turn it into a loud failure.
#[test]
fn empty_world_game_is_flagged_vacuous() {
    let _slot = common::run_slot();
    let dir = unique_dir("empty");
    let report_path = dir.join("report.json");
    let out = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_empty")))
        .env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env(ENV_SCENARIO, "smoke")
        .env(ENV_REPORT, &report_path)
        .output()
        .unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let rules = all_rules(&report);
    assert!(
        rules.contains(&"vacuous_run") || rules.contains(&"frozen_world"),
        "empty game must fail loudly (vacuous_run or frozen_world): {report}"
    );
    assert_ne!(report["status"], "pass", "{report}");
    assert_eq!(out.status.code(), Some(exit_code::FAIL));
}

fn all_rules(report: &serde_json::Value) -> Vec<&str> {
    report["violations"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| v["rule"].as_str().unwrap_or("?"))
                .collect()
        })
        .unwrap_or_default()
}

/// r2 NIT 2 fold: the takeover re-lint-after-bot_overrides, pinned
/// END-TO-END through the real process — not just the pure seam.
/// The battery knob (`battery_explore_captures`) validates against
/// the UNTOUCHED literal (an active explorer), but the external
/// `bot_overrides` layer flips the bot passive afterwards; without
/// the post-override re-lint the run would proceed and silently
/// produce zero captures (the r1 BLOCKER 1 battery reach). The
/// takeover must reject at config load: exit 3 with a config_error
/// naming the ACTIVE-explorer requirement.
#[test]
fn takeover_rejects_knob_passivized_after_override_application() {
    let _slot = common::run_slot();
    let dir = unique_dir("knob-passive");
    let report_path = dir.join("report.json");
    let out = spawn_game(
        Some("battery"),
        Some(report_path.to_str().unwrap()),
        &[(
            "BEVY_PLAYTEST_PARAMS",
            r#"{"bot_overrides":{"passive":true},"params":{"battery_explore_captures":8}}"#,
        )],
    );
    assert_eq!(
        out.status.code(),
        Some(exit_code::CONFIG_ERROR),
        "the passivizing override must invalidate the knob at config load"
    );
    let text = std::fs::read_to_string(&report_path)
        .unwrap_or_else(|_| panic!("no rejection skeleton at {report_path:?}"));
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let details: Vec<String> = report["violations"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v["detail"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        details.iter().any(|d| d.contains("ACTIVE")),
        "the rejection must name the active-explorer requirement: {details:?}"
    );
    // Control: the SAME override layer WITHOUT the knob is legal
    // (a passive battery run is a designed capability, untouched
    // by this feature) — proves the re-lint fires on the knob's
    // vacuity, not on passivity itself.
    let control_path = dir.join("control.json");
    let out = spawn_game(
        Some("battery"),
        Some(control_path.to_str().unwrap()),
        &[(
            "BEVY_PLAYTEST_PARAMS",
            r#"{"bot_overrides":{"passive":true}}"#,
        )],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "passivity without the knob must stay a legal run"
    );
}

#[test]
fn takeover_order_fragility_validation_matches_in_process() {
    let _slot = common::run_slot();
    let dir = unique_dir("order_fragility_validation");
    let too_many = (0..33).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    let cases = [
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"order_fragility":{"seeds":[]}}"#.to_string(),
            "at least one",
        ),
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"order_fragility":{"seeds":[3,3]}}"#.to_string(),
            "duplicate",
        ),
        (
            format!(r#"{{"bot":{{"type":"explorer","seed":1}},"duration_s":0.05,"tps":60,"order_fragility":{{"seeds":[{too_many}]}}}}"#),
            "maximum is 32",
        ),
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"simulated_time":false,"order_fragility":{}}"#.to_string(),
            "simulated_time",
        ),
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"single_threaded":false,"order_fragility":{}}"#.to_string(),
            "single_threaded",
        ),
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"verify_replay":true,"order_fragility":{}}"#.to_string(),
            "verify_replay",
        ),
        (
            r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"schedule_shuffle_seed":1,"order_fragility":{}}"#.to_string(),
            "schedule_shuffle_seed",
        ),
    ];
    for (idx, (body, needle)) in cases.iter().enumerate() {
        let scenario_path = dir.join(format!("invalid_{idx}.json"));
        let report_path = dir.join(format!("invalid_{idx}.report.json"));
        std::fs::write(&scenario_path, body).unwrap();
        let out = spawn_game(
            Some(scenario_path.to_str().unwrap()),
            Some(report_path.to_str().unwrap()),
            &[],
        );
        assert_eq!(
            out.status.code(),
            Some(exit_code::CONFIG_ERROR),
            "case {idx} must reject: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_stderr_contains(&out, needle);
    }

    // A child marker must not bypass validation of the ORIGINAL
    // scenario before order_fragility is cleared.
    let scenario_path = dir.join("marker_bypass.json");
    let report_path = dir.join("marker_bypass.report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"single_threaded":false,"order_fragility":{}}"#,
    )
    .unwrap();
    let out = spawn_game(
        Some(scenario_path.to_str().unwrap()),
        Some(report_path.to_str().unwrap()),
        &[("BEVY_PLAYTEST_ORDER_SHUFFLE_SEED", "1")],
    );
    assert_eq!(out.status.code(), Some(exit_code::CONFIG_ERROR));
    assert_stderr_contains(&out, "single_threaded");
}

#[test]
fn takeover_order_fragility_crash_is_exempt_without_child_runs() {
    let _slot = common::run_slot();
    let dir = unique_dir("order_fragility_crash");
    let scenario_path = dir.join("crash.json");
    let report_path = dir.join("crash.report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":1},"duration_s":0.05,"tps":60,"order_fragility":{"seeds":[1,2]}}"#,
    )
    .unwrap();
    let crash_bin = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_crash"));
    let out = Command::new(crash_bin)
        .env(ENV_SCENARIO, scenario_path.to_str().unwrap())
        .env(ENV_REPORT, report_path.to_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::CRASH),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "crash", "{report}");
    assert_eq!(report["order_fragility_checked"], false, "{report}");
    assert!(
        !all_rules(&report).contains(&"order_fragility")
            && !all_rules(&report).contains(&"order_fragility_inconclusive"),
        "{report}"
    );
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.contains(".order-series-"),
            "crash-exempt run spawned a seed/control child: {name}"
        );
    }
}

#[test]
fn takeover_order_fragility_subprocess_path_passes_and_stamps_checked() {
    let _slot = common::run_slot();
    let dir = unique_dir("order_fragility_pass");
    let scenario_path = dir.join("order.json");
    let report_path = dir.join("order.report.json");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,"order_fragility":{"seeds":[1]}}"#,
    )
    .unwrap();
    let out = spawn_game(
        Some(scenario_path.to_str().unwrap()),
        Some(report_path.to_str().unwrap()),
        &[],
    );
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "pass", "{report}");
    assert_eq!(report["order_fragility_checked"], true, "{report}");
    assert!(
        !all_rules(&report).contains(&"order_fragility_inconclusive"),
        "{report}"
    );
}

// ---------------------------------------------------------------------------
// Takeover-child ReplayPass twin (issue #299, r2 R6 + impl-review NIT 1a)
// ---------------------------------------------------------------------------

/// The verify_replay CHILD must observe `ReplayPass(Pass::B)` BEFORE its
/// first update: the takeover child derives the label from
/// `BEVY_PLAYTEST_REPLAY_PASS_B_SERIES` before any pass code runs (the
/// pre-fix bug shape was detection AFTER running the pass-A code). The
/// fixture binary writes its Startup-phase observation — the resource
/// value plus whether the driver frame was still 0 — to a file; the
/// parent asserts the CHILD's file (both passes write it; the child
/// overwrites last).
///
/// RED proof (impl-review fold): neuter = the env-derived pass in
/// `verify_replay_subprocess` pinned to `Pass::A` (one clause) — the
/// child then labeled itself A, its observation said `pass=A`, and this
/// twin FAILED at the pass=B assertion. Restored: GREEN.
#[test]
fn takeover_child_observes_pass_b_before_first_update() {
    let _slot = common::run_slot();
    let dir = unique_dir("passb");
    let scenario_path = dir.join("scenario.json");
    let report_path = dir.join("report.json");
    let obs_path = dir.join("obs.txt");
    std::fs::write(
        &scenario_path,
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":0.05,"tps":60,
            "verify_replay":true}"#,
    )
    .unwrap();
    let passb = PathBuf::from(env!("CARGO_BIN_EXE_takeover_demo_passb"));
    let out = Command::new(&passb)
        .env(ENV_SCENARIO, &scenario_path)
        .env(ENV_REPORT, &report_path)
        .env("BEVY_PLAYTEST_PASSB_OBS", &obs_path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit_code::PASS),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let obs = std::fs::read_to_string(&obs_path).expect("child wrote its observation");
    assert!(
        obs.contains("pass=B"),
        "the verify_replay child must be labeled Pass::B before its first \
         update: {obs}"
    );
    assert!(
        obs.contains("before_first_update=true"),
        "the observation must happen before the first update: {obs}"
    );
    // And the mechanism attests through the takeover path as usual.
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["replay_verified"], true, "{report}");
}
