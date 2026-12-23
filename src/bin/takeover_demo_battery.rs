//! Test harness parent for the battery rerun integration tests.
//!
//! Runs one failing game through `battery::run_with_config` in its own
//! process so the test can capture the battery's forwarded stderr
//! (including the exact rerun command), let the battery clean up its
//! throwaway run directory, and then execute the captured command.
fn main() {
    let binary = std::env::var("BATTERY_TEST_GAME_BINARY").expect("game binary path");
    let scenario = std::env::var("BATTERY_TEST_SCENARIO_PATH").expect("scenario path");
    let config = bevy_playtest::battery::BatteryConfig {
        binary,
        scenario,
        timeout_secs: 60,
        seed_override: None,
        params_override: None,
    };
    #[cfg(feature = "tooling")]
    let result = match std::env::var("BATTERY_TEST_DURATION_S") {
        Ok(raw) => {
            let duration_s: f32 = raw.parse().expect("numeric duration");
            bevy_playtest::battery::__tooling::run_with_duration(&config, Some(duration_s))
        }
        Err(_) => bevy_playtest::battery::run_with_config(&config),
    };
    #[cfg(not(feature = "tooling"))]
    let result = bevy_playtest::battery::run_with_config(&config);
    match result {
        Ok(report) => {
            println!("battery status: {}", report.status);
            if report.status.is_pass() {
                std::process::exit(2);
            }
        }
        Err(err) => {
            eprintln!("battery error: {err}");
            std::process::exit(3);
        }
    }
}
