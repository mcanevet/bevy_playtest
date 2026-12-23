//! Controllable battery child: writes a valid report with a chosen
//! status, then terminates with a chosen exit code or aborts. Used by
//! the battery exit-status/report-status consistency tests.
//!
//! Test-only knobs (not `BEVY_PLAYTEST_*`, so the battery's env strip
//! leaves them intact):
//! - `BATTERY_TEST_REPORT_KIND`: pass | game_failure | crash |
//!   inconclusive | config_rejected | none (default pass)
//! - `BATTERY_TEST_EXIT_CODE`: override the process exit code
//! - `BATTERY_TEST_ABORT`: nonempty => abort after writing the report
fn main() {
    use bevy_playtest::report::{PlaytestReport, PlaytestStatus};

    let kind = std::env::var("BATTERY_TEST_REPORT_KIND").unwrap_or_else(|_| "pass".to_string());
    let status = match kind.as_str() {
        "pass" => PlaytestStatus::Pass,
        "game_failure" => PlaytestStatus::GameFailure {
            first_unmet: None,
            tick: None,
            observed: None,
            last_input: None,
        },
        "crash" => PlaytestStatus::Crash {
            phase: "run".to_string(),
            message: Some("fixture crash".to_string()),
            location: None,
        },
        "inconclusive" => PlaytestStatus::Inconclusive {
            reason: "fixture inconclusive".to_string(),
        },
        "config_rejected" => PlaytestStatus::ConfigRejected {
            errors: vec!["fixture config rejection".to_string()],
        },
        "none" => {
            let code = std::env::var("BATTERY_TEST_EXIT_CODE")
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(0);
            if std::env::var_os("BATTERY_TEST_ABORT").is_some() {
                std::process::abort();
            }
            std::process::exit(code);
        }
        other => {
            eprintln!("unknown BATTERY_TEST_REPORT_KIND: {other}");
            std::process::exit(64);
        }
    };

    let report_path =
        std::env::var("BEVY_PLAYTEST_REPORT").expect("battery always sets BEVY_PLAYTEST_REPORT");
    let mut report = PlaytestReport::crashed_empty();
    report.status = status.clone();
    if kind == "config_rejected" {
        report.harness_mode = "takeover_config".to_string();
        report.error = Some("fixture config rejection".to_string());
    } else {
        report.harness_mode = "in_process".to_string();
    }
    let json = serde_json::to_vec(&report).expect("serialize fixture report");
    std::fs::write(report_path, json).expect("write fixture report");

    if std::env::var_os("BATTERY_TEST_ABORT").is_some() {
        std::process::abort();
    }
    let code = std::env::var("BATTERY_TEST_EXIT_CODE")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or_else(|| status.exit_code());
    std::process::exit(code);
}
