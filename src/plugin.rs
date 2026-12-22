//! One-line game integration: `PlaytestPlugin`.
//!
//! Add the plugin to your `App` (AFTER any plugin group such as
//! `DefaultPlugins`). When `BEVY_PLAYTEST_SCENARIO=<path>` is set at
//! process start, the plugin replaces the app's runner: the scenario
//! JSON is loaded, `run_scenario` drives the (already-built) app to
//! completion, the report is written to `BEVY_PLAYTEST_REPORT`
//! (default: scenario path + `.report.json`), the path is printed, and
//! the process exits with:
//!
//! - 0: Pass
//! - 1: GameFailure (gating violations, missed deadline)
//! - 2: Crash (panic or abnormal child death)
//! - 3: ConfigRejected (unreadable scenario, invalid env value)
//! - 4: Inconclusive (currently: missing readiness / settle prelude timeout)
//!
//! A report is written on every exit path the takeover controls; a
//! child that dies without one is classified by the parent.
//!
//! When the env var is absent the plugin is inert: no runner swap, no
//! resources, no systems, no env reads past the one `var_os` check.
//!
//! With [`ENV_LINT`] also set, the takeover
//! LINTS the scenario instead of running it: every config error is
//! collected and reported at once (never first-error-only), the
//! report is written, and the process exits 0 (coherent config) or
//! 1 (findings) — see [`ENV_LINT`] for the mode's honest scope.
//!
//! # Headless by construction
//!
//! Use `PlaytestDefaultPlugins`: bevy_winit builds its event loop at
//! plugin build and otherwise needs a display. `RenderPlugin` needs a
//! GPU adapter (hardware or lavapipe). `set_runner` takeover alone is
//! too late to avoid winit's build-time requirement.
//!
//! # Ordering responsibility (no runtime guard)
//!
//! Plugin ordering is the user's responsibility, enforced by contract
//! rather than runtime detection: if `PlaytestPlugin` is added BEFORE
//! a group that sets a runner (e.g. `DefaultPlugins`), the group's
//! runner wins and the takeover is silently inert. No cheap reliable
//! runtime detection exists at plugin-build time (the competing runner
//! is not yet installed), so we document the requirement instead of
//! shipping a phantom guard. [`PlaytestDefaultPlugins`] remains as
//! optional sugar for an explicitly headless plugin graph.
//!
//! Unknown `BEVY_PLAYTEST_*` variables are rejected with exit code 3:
//! the scenario schema is strict (`deny_unknown_fields`), and env
//! strictness follows the same doctrine — a typo'd variable must never
//! be mistaken for a configured option.

use bevy_app::prelude::*;

/// Env var holding the scenario path. Absent => plugin inert.
/// Special literals: `"smoke"` (built-in smoke scenario) and
/// `"battery"` (built-in default battery — the zero-config verdict
/// run: single-seed explorer + all oracles).
pub const ENV_SCENARIO: &str = "BEVY_PLAYTEST_SCENARIO";
/// Optional report output path (default: `<scenario>.report.json`).
pub const ENV_REPORT: &str = "BEVY_PLAYTEST_REPORT";
/// Set: assert headlessness even without a scenario. When set, the
/// plugin (added after DefaultPlugins) replaces winit's runner with a
/// schedule loop so no window opens and no display is needed.
pub const ENV_HEADLESS: &str = "BEVY_PLAYTEST_HEADLESS";
/// Optional seed override (takeover runs): when set, overrides the
/// loaded scenario's `bot.seed` — including the built-in literals —
/// AFTER loading, so it composes with duration-injected scenario
/// variants. Set by the battery parent
/// ([`crate::battery::BatteryConfig::seed_override`], driven by the
/// seed sweep) and by hand for a quick single-run approximation:
/// `BEVY_PLAYTEST_SCENARIO=battery BEVY_PLAYTEST_SEED=<seed> cargo
/// run --features playtest --bin <game>` (without the battery's
/// deterministic OS randomness; the seed var alone is inert — the
/// takeover needs its scenario).
pub const ENV_SEED: &str = "BEVY_PLAYTEST_SEED";
/// Lint mode (takeover): when set alongside [`ENV_SCENARIO`], the
/// takeover runs the scenario linter INSTEAD of driving the game:
/// every config error is collected and reported at once (aggregate,
/// never first-error-only), followed by a type-registry probe of the
/// booted App (one warm-up frame) that catches definite resolution
/// errors — typo'd resource/component names, paths that cannot reach
/// a numeric leaf — before the process exits without running the
/// frame loop. The probe is silent about what it cannot confirm
/// (a component with no instances yet). A clean lint means "the
/// config is coherent", never "the game will pass": frame-level
/// judgments are out of scope. Alone (no scenario) the variable is
/// inert, like [`ENV_SEED`].
pub const ENV_LINT: &str = "BEVY_PLAYTEST_LINT";
pub use crate::sinks::ENV_ALLOW_MISSING_LOG_CAPTURE;
/// Seed for the deterministic-randomness shim the battery preloads into
/// the game process (Linux). Set by the battery parent; read by the shim
/// (`detrng/shim.rs`), never by the takeover itself.
pub const ENV_DETRNG_SEED: &str = "BEVY_PLAYTEST_DETRNG_SEED";

/// Opt-in for the deterministic-randomness shim, read by the battery
/// parent. The shim is OFF by default; set this (any non-empty value)
/// to preload it on Linux. Listed as known so the child env contract
/// accepts it if present.
pub const ENV_DETRNG_ENABLE: &str = "BEVY_PLAYTEST_DETRNG_ENABLE";

/// Opt-out for the deterministic-randomness shim, read by the battery
/// parent (overrides the opt-in). Kept for explicit disabling and
/// backwards compatibility; listed as known so an inherited value is
/// never rejected.
pub const ENV_DETRNG_DISABLE: &str = "BEVY_PLAYTEST_DETRNG_DISABLE";

/// Internal marker path passed to the shim by the battery parent. The
/// shim creates this file on its first `getrandom()` call, proving it
/// was actually loaded and called (not merely preloaded).
pub const ENV_DETRNG_MARKER: &str = "BEVY_PLAYTEST_DETRNG_MARKER";

const KNOWN_ENV_VARS: [&str; 16] = [
    ENV_SCENARIO,
    ENV_REPORT,
    ENV_HEADLESS,
    ENV_ALLOW_MISSING_LOG_CAPTURE,
    ENV_DETRNG_SEED,
    // Battery-parent opt-in and opt-out for the shim; harmless if inherited.
    ENV_DETRNG_ENABLE,
    ENV_DETRNG_DISABLE,
    // Battery-parent shim-called marker path; harmless if inherited.
    ENV_DETRNG_MARKER,
    // Test-selection var (set by the acceptance suite / CI matrix to
    // pick one fixture); inherited by the game process harmlessly.
    "BEVY_PLAYTEST_FIXTURE",
    ENV_SEED,
    // Lint mode; inert without ENV_SCENARIO.
    ENV_LINT,
    // Issue-DB file override + mint opt-in (issues module).
    crate::issues::ENV_ISSUES_FILE,
    crate::issues::ENV_UPDATE_ISSUES,
    // External parameter layer for parameterized scenarios
    // (params/preset/bot_overrides; see the params module).
    crate::params::ENV_PARAMS,
    // Explorer source-scan knobs: read by the driver in the process
    // that runs the explorer (forwarded by the battery parent).
    crate::discovery::source_scan::ENV_SOURCE_ROOT,
    crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE,
];

/// Exit codes for the takeover process contract.
pub mod exit_code {
    pub const PASS: i32 = 0;
    pub const GAME_FAILURE: i32 = 1;
    /// Back-compat alias for [`GAME_FAILURE`].
    pub const FAIL: i32 = GAME_FAILURE;
    pub const CRASH: i32 = 2;
    pub const CONFIG_REJECTED: i32 = 3;
    /// Back-compat alias for [`CONFIG_REJECTED`].
    pub const CONFIG_ERROR: i32 = CONFIG_REJECTED;
    pub const INCONCLUSIVE: i32 = 4;
}

/// One-line integration plugin.
///
/// Inert unless [`ENV_SCENARIO`] is set; see the module docs.
#[derive(Default)]
pub struct PlaytestPlugin;

impl Plugin for PlaytestPlugin {
    fn build(&self, app: &mut App) {
        // Log-capture preflight: this plugin is contracted to be added
        // AFTER DefaultPlugins, so if the game uses DefaultPlugins its
        // LogPlugin has already claimed the write-once global tracing
        // default — log_error/log_warn findings would be silently
        // under-reported for the whole process. Detect NOW (plugin
        // presence is reliably queryable at this point) and warn with
        // remediation. Not fatal: headless games never capture
        // logs anyway, and ENV_ALLOW_MISSING_LOG_CAPTURE acknowledges
        // the loss deliberately.
        if std::env::var_os(ENV_SCENARIO).is_some()
            && app.is_plugin_added::<bevy::log::LogPlugin>()
            && std::env::var_os(ENV_ALLOW_MISSING_LOG_CAPTURE).is_none()
        {
            eprintln!(
                "bevy_playtest: LogPlugin was added before PlaytestPlugin — its \
                 tracing subscriber wins the global default and log capture will \
                 be OFF for this process. Use PlaytestDefaultPlugins (drops \
                 LogPlugin under a scenario run) or acknowledge with \
                 {}=1.",
                ENV_ALLOW_MISSING_LOG_CAPTURE
            );
        }

        match read_env_config() {
            Ok(Takeover::Inert) => {}
            Ok(Takeover::HeadlessAssert) => assert_headless(app),
            Ok(Takeover::Run(config)) => take_over(app, config),
            Err(err) => {
                // Rejection skeleton: the report-always contract
                // extends to the earliest config failures too. The
                // report path is derived exactly as read_env_config
                // would have derived it (the env-derived default or
                // the explicit BEVY_PLAYTEST_REPORT), so a parent
                // that knows where to look always finds the record.
                // When even ENV_SCENARIO is unusable there may be no
                // derivable path at all — the skeleton write is
                // best-effort and stderr stays authoritative.
                write_rejection_skeleton(&err);
                let scenario =
                    std::env::var_os(ENV_SCENARIO).map(|s| s.to_string_lossy().into_owned());
                let report_path = rejection_report_path();
                let report = rejection_report(&err);
                let rerun = rerun_command(scenario.as_deref(), report_path.as_deref());
                emit_stderr_summary(&report, rerun.as_deref());
                std::process::exit(exit_code::CONFIG_REJECTED);
            }
        }
    }
}

/// Best-effort rejection-skeleton report on a pre-run config error:
/// a minimal `PlaytestReport` with status `ConfigRejected` carrying
/// the rejection reason, written wherever the takeover would have
/// written its run report. Nothing about the game — the game never
/// ran. Best-effort only: if the report path cannot even be derived
/// (no usable ENV_SCENARIO/ENV_REPORT), the write is skipped and
/// stderr remains the sole record, matching the pre-contract status
/// quo for truly unaddressable invocations.
pub(crate) fn write_rejection_skeleton(reason: &str) {
    let Some(path) = rejection_report_path() else {
        return;
    };
    let _ = write_rejection_report_to(&path, reason);
}

/// Derive the rejection report's path: the explicit ENV_REPORT if
/// set, else the env-derived default convention (beside the scenario
/// for files, the well-known literals' own files otherwise).
/// Returns None when no scenario value can yield a path.
fn rejection_report_path() -> Option<String> {
    if let Some(report) = std::env::var_os(ENV_REPORT) {
        return Some(report.to_string_lossy().into_owned());
    }
    let scenario = std::env::var_os(ENV_SCENARIO)?;
    let scenario = scenario.to_string_lossy().trim().to_string();
    if scenario.is_empty() {
        return None;
    }
    Some(if scenario == SMOKE_LITERAL {
        "bevy_playtest-smoke.report.json".to_string()
    } else if scenario == BATTERY_LITERAL {
        "bevy_playtest-battery.report.json".to_string()
    } else {
        format!("{scenario}.report.json")
    })
}

/// Build the rejection report: status `ConfigRejected`, harness_mode
/// `takeover_config`, one error carrying the rejection reason,
/// `scenario_source` when derivable. No `config_error` violation row:
/// the outcome itself carries the rejection.
pub(crate) fn rejection_report(reason: &str) -> crate::state::PlaytestReport {
    let mut report = crate::state::PlaytestReport::crashed_empty();
    report.schema_version = 2;
    report.harness_mode = "takeover_config".to_string();
    if let Some(scenario) = std::env::var_os(ENV_SCENARIO) {
        let scenario = scenario.to_string_lossy().trim().to_string();
        let source = if scenario == SMOKE_LITERAL {
            "builtin_smoke"
        } else if scenario == BATTERY_LITERAL {
            "builtin_battery"
        } else if scenario.is_empty() {
            ""
        } else {
            "file"
        };
        if !source.is_empty() {
            report.scenario_source = Some(source.to_string());
        }
    }
    report.error = Some(reason.to_string());
    report.status = crate::enums::PlaytestStatus::ConfigRejected {
        errors: vec![reason.to_string()],
    };
    report.violations.clear();
    report.compute_finding_summary(false, false);
    report
}

fn write_rejection_report_to(path: &str, reason: &str) -> Result<(), String> {
    let report = rejection_report(reason);
    write_report(path, &report)
}

/// Build one exact rerun command from the takeover invocation where
/// available: the current executable plus the scenario/report and any
/// takeover env knobs that were set.
fn rerun_command(scenario_path: Option<&str>, report_path: Option<&str>) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut envs: Vec<String> = Vec::new();
    if let Some(scenario) = scenario_path {
        envs.push(format!("{ENV_SCENARIO}={}", quote(scenario)));
    }
    if let Some(report) = report_path {
        envs.push(format!("{ENV_REPORT}={}", quote(report)));
    }
    for key in [
        ENV_HEADLESS,
        ENV_ALLOW_MISSING_LOG_CAPTURE,
        ENV_SEED,
        ENV_LINT,
        ENV_DETRNG_SEED,
        ENV_DETRNG_ENABLE,
        ENV_DETRNG_DISABLE,
        "BEVY_PLAYTEST_FIXTURE",
        crate::issues::ENV_ISSUES_FILE,
        crate::issues::ENV_UPDATE_ISSUES,
        crate::params::ENV_PARAMS,
        crate::discovery::source_scan::ENV_SOURCE_ROOT,
        crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE,
        "LD_PRELOAD",
    ] {
        if let Some(value) = std::env::var_os(key) {
            let value = value.to_string_lossy();
            if !value.is_empty() {
                envs.push(format!("{key}={}", quote(&value)));
            }
        }
    }
    let mut cmd = envs.join(" ");
    if !cmd.is_empty() {
        cmd.push(' ');
    }
    cmd.push_str(&quote(&exe.to_string_lossy()));
    Some(cmd)
}

fn emit_stderr_summary(report: &crate::state::PlaytestReport, rerun: Option<&str>) {
    for line in crate::summary::render_outcome_stderr(report, rerun) {
        eprintln!("{line}");
    }
}

/// Env-derived takeover decision.
/// `Eq` dropped: `Takeover::Run` now carries the parsed external
/// parameter layer (serde_json values are ordered-but-not-Eq);
/// PartialEq keeps the test comparisons intact.
#[derive(Debug, Clone, PartialEq)]
pub enum Takeover {
    /// No env vars set: the plugin does nothing.
    Inert,
    /// Only [`ENV_HEADLESS`] set: assert headlessness, then run the app
    /// normally. The assertion must not degrade to a silent windowed
    /// run, and must not hijack the app either.
    HeadlessAssert,
    /// [`ENV_SCENARIO`] set: full takeover.
    Run(TakeoverConfig),
}

/// Env-derived takeover configuration (full takeover only).
#[derive(Debug, Clone, PartialEq)]
pub struct TakeoverConfig {
    pub scenario_path: String,
    pub report_path: String,
    /// Parsed external parameter layer (`BEVY_PLAYTEST_PARAMS`),
    /// default-empty; consulted by the file-scenario loader and
    /// stamped on the report when it contributes anything.
    pub params: crate::params::ScenarioOverrides,
}

fn read_env_config() -> Result<Takeover, String> {
    for (key, _) in std::env::vars_os() {
        let Some(key) = key.to_str() else { continue };
        if key.starts_with("BEVY_PLAYTEST_") && !KNOWN_ENV_VARS.contains(&key) {
            return Err(format!(
                "unknown environment variable '{key}' (known: {KNOWN_ENV_VARS:?})"
            ));
        }
    }
    let scenario_path = match std::env::var_os(ENV_SCENARIO) {
        Some(path) => path.to_string_lossy().into_owned(),
        None => {
            return Ok(if std::env::var_os(ENV_HEADLESS).is_some() {
                Takeover::HeadlessAssert
            } else {
                Takeover::Inert
            })
        }
    };
    if scenario_path.trim().is_empty() {
        return Err(format!("{ENV_SCENARIO} is empty"));
    }
    let report_path = std::env::var_os(ENV_REPORT)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            if scenario_path == SMOKE_LITERAL {
                "bevy_playtest-smoke.report.json".to_string()
            } else if scenario_path == BATTERY_LITERAL {
                "bevy_playtest-battery.report.json".to_string()
            } else {
                format!("{scenario_path}.report.json")
            }
        });
    // External parameter layer (BEVY_PLAYTEST_PARAMS): parsed here,
    // strictly — a malformed value is a config error before any
    // scenario is touched, matching the seed contract (a typo'd
    // parameter set believed to have run is the worst repro failure
    // mode there is).
    let params = match std::env::var_os(crate::params::ENV_PARAMS) {
        None => crate::params::ScenarioOverrides::default(),
        Some(raw) => crate::params::parse_env_params(&raw.to_string_lossy())?,
    };
    Ok(Takeover::Run(TakeoverConfig {
        scenario_path,
        report_path,
        params,
    }))
}

/// Replace the app's runner with the playtest takeover.
///
/// [`run_scenario`] owns the tick loop, so the takeover replaces
/// `App::run` semantics entirely rather than running as a system
/// inside the app's own schedule: winit's (or any other) runner is
/// swapped out before it can drive a single frame, the scenario drains
/// to completion under `run_scenario`'s loop, then the process exits.
/// Headless-assert contract: with only [`ENV_HEADLESS`] set there is
/// no runner swap, so a `WinitPlugin` present at build time means the
/// app WILL open a window. Refuse loudly instead (the documented
/// correct plugin order — groups before PlaytestPlugin — is exactly
/// when this detection is reliable).
#[cfg(feature = "takeover")]
fn assert_headless(app: &App) {
    if app.is_plugin_added::<bevy_winit::WinitPlugin>() {
        let reason = format!(
            "{} is set but WinitPlugin is present and no \
             BEVY_PLAYTEST_SCENARIO is set to swap the runner — a window \
             would open. Remove WinitPlugin or set a scenario.",
            ENV_HEADLESS
        );
        let report = rejection_report(&reason);
        let report_path = rejection_report_path();
        let rerun = rerun_command(None, report_path.as_deref());
        emit_stderr_summary(&report, rerun.as_deref());
        if let Some(path) = report_path {
            if let Err(err) = write_report(&path, &report) {
                eprintln!("bevy_playtest: {err}");
            }
        }
        std::process::exit(exit_code::CONFIG_REJECTED);
    }
}

#[cfg(not(feature = "takeover"))]
fn assert_headless(_app: &App) {}

fn take_over(app: &mut App, config: TakeoverConfig) {
    // Register the derived-consistency opt-out marker: like the other
    // takeover-only mutations below, the game world only pays for
    // harness vocabulary when a harness run is actually happening —
    // the inert plugin adds no registry entries.
    // Silence game audio for the run. Audio keeps working (sinks are
    // still created and played, so games that inspect their audio
    // behave as usual); only the output volume is zero. Bevy multiplies
    // every sink's volume by `GlobalVolume` when it creates the sink, and
    // this plugin is added after DefaultPlugins, so this overrides the
    // value AudioPlugin inserted.
    app.insert_resource(bevy::audio::GlobalVolume::new(bevy::audio::Volume::SILENT));
    app.set_runner(move |mut app: App| -> AppExit {
        run_takeover(&mut app, &config);
    });
}

fn run_takeover(app: &mut App, config: &TakeoverConfig) -> ! {
    // Rejection-skeleton helper scoped to THIS takeover: the report
    // path is known (part of the takeover config), so every
    // config-error exit below writes the machine-readable record
    // first — the report-always contract holds on every exit path
    // (B3, roundtable v0.25): a config rejection must be
    // distinguishable from a crash with no report, from the parent
    // alone, without parsing stderr prose.
    fn reject(config: &TakeoverConfig, reason: &str) -> ! {
        let report = rejection_report(reason);
        let rerun = rerun_command(Some(&config.scenario_path), Some(&config.report_path));
        emit_stderr_summary(&report, rerun.as_deref());
        if let Err(err) = write_report(&config.report_path, &report) {
            eprintln!("bevy_playtest: {err}");
        }
        std::process::exit(exit_code::CONFIG_REJECTED);
    }
    // Parameterization provenance: stamped on the report below when
    // the loaded document (or the external layer) parameterized the
    // run; `None` for builtin literals and plain scenarios —
    // absence means "not parameterized", never "empty params".
    let mut effective_params: Option<crate::params::EffectiveParams> = None;
    // Validate the external bot_overrides BEFORE the scenario
    // literal/file dispatch so the legacy-explore migration rejection
    // applies to builtin smoke/battery runs too, not only files.
    if let Some(bot_overrides) = &config.params.bot_overrides {
        if let Err(err) = bot_overrides.validate() {
            reject(config, &err.to_string());
        }
    }
    let mut scenario = if config.scenario_path == SMOKE_LITERAL {
        match smoke_scenario() {
            Ok(s) => s,
            Err(err) => reject(config, &err),
        }
    } else if config.scenario_path == BATTERY_LITERAL {
        match battery_scenario_with_params(&config.params) {
            Ok((s, provenance)) => {
                // Stamp provenance only when the external layer
                // ACTED (the builder returns it exactly when it
                // applied a knob) — a run with explore-captures
                // on is reproducible from its own report (the
                // same disclosure doctrine as params_override on
                // files).
                if provenance.is_some() {
                    effective_params = provenance;
                }
                s
            }
            Err(err) => reject(config, &err),
        }
    } else {
        match load_scenario(&config.scenario_path, &config.params) {
            Ok(LoadedScenario::File {
                scenario,
                effective,
            }) => {
                effective_params = effective;
                scenario
            }
            Err(err) => reject(config, &err),
        }
    };
    let source = if config.scenario_path == SMOKE_LITERAL {
        "builtin_smoke"
    } else if config.scenario_path == BATTERY_LITERAL {
        "builtin_battery"
    } else {
        "file"
    };
    // The external layer's bot_overrides apply AFTER loading to EVERY
    // scenario — file scenarios and builtin smoke/battery literals alike
    // (typed, arm-level): an external caller flips the bot passive or
    // changes its seed without the scenario's cooperation.
    crate::params::apply_bot_overrides(&mut scenario, config.params.bot_overrides.as_ref());
    // Builtin-literal honesty re-lint (r1 BLOCKER 1 fold): the
    // battery knob's own re-lint ran on the UNTOUCHED literal,
    // BEFORE overrides flip the bot (e.g. passive). An overridden
    // bot can invalidate a promise the literal made — re-lint the
    // EFFECTIVE scenario so a configured-on knob can never ride a
    // run that silently cannot deliver it. First-error-only: the
    // strict env contract wants the rejection to name the offense.
    // Skipped when no overrides acted (the load-time lint already
    // covered the untouched scenario; no new information could
    // exist).
    if config.params.bot_overrides.is_some() {
        if let Err(err) = crate::scenario::validate_scenario(&scenario) {
            reject(config, &err.to_string());
        }
    }
    // Builtin literals have no document parameter tokens, but an
    // external bot_overrides layer DID act on them: stamp that
    // provenance so the run is reproducible from its own report.
    // MERGE, never clobber (r1 BLOCKER 2 fold): when the battery
    // knob also stamped a provenance (explore-captures applied),
    // the overrides join the SAME EffectiveParams — a member with
    // BOTH a seed override and captures on stays reproducible from
    // its own report (the fallback branch survives for the no-knob
    // case exactly as before).
    if let Some(overrides) = config.params.bot_overrides.clone() {
        match &mut effective_params {
            Some(effective) => {
                effective.bot_overrides = Some(overrides);
            }
            None => {
                effective_params = Some(crate::params::EffectiveParams {
                    preset: None,
                    params: std::collections::BTreeMap::new(),
                    sources: std::collections::BTreeMap::new(),
                    bot_overrides: Some(overrides),
                });
            }
        }
    }
    // Seed override: applied AFTER scenario loading and BEFORE the
    // run dispatch so it covers every branch the takeover can take —
    // builtin literals, file scenarios and duration variants alike.
    // A non-u64 value
    // is a config error, not a warning — this is a REPRO knob, and
    // a typo'd seed that silently runs the declared seed instead is
    // the worst possible failure mode (the operator believes they
    // reproduced a member they did not). Matches the strict env
    // contract: a typo'd setting must never be mistaken for a
    // configured option.
    if let Some(value) = std::env::var_os(ENV_SEED) {
        match value.to_string_lossy().parse::<u64>() {
            Ok(seed) => {
                // Fleet lever (R1): the seed stamps every effective
                // bot, matching the battery's override precedence.
                for bot in scenario.bots.iter_mut().chain(scenario.bot.as_mut()) {
                    bot.seed = seed;
                }
            }
            Err(_) => reject(
                config,
                &format!("{ENV_SEED} is not a u64 ('{}')", value.to_string_lossy()),
            ),
        }
    }
    // Validate the ORIGINAL scenario constraints before any dispatch
    // wrapper. Driver validation runs later, so without this the
    // takeover path could accept conflicts that in-process rejects.
    // Lint mode keeps its own aggregate walker below.
    let lint_mode = std::env::var_os(ENV_LINT).is_some();
    if !lint_mode {
        if let Err(err) = crate::scenario::validate_scenario(&scenario) {
            if crate::scenario::lint_scenario(&scenario).first() == Some(&err) {
                eprintln!(
                    "bevy_playtest: run with {}=1 to see all scenario errors at once",
                    ENV_LINT
                );
            }
            reject(config, &err.to_string());
        }
    }
    // Lint mode intercept: with BEVY_PLAYTEST_LINT set, aggregate
    // every scenario error and exit — never reaching the frame loop.
    // Intercept BEFORE run_scenario dispatch.
    if lint_mode {
        run_lint(
            app,
            &scenario,
            &config.scenario_path,
            &config.report_path,
            source,
        );
    }
    let mut report = match crate::driver::run_scenario(app, &scenario) {
        Ok(report) => report,
        Err(err) => {
            // Fail-fast is kept, but if the error was a scenario
            // VALIDATION rejection, point the author at lint mode:
            // it collects every rejection in one pass instead of
            // one per run. A validation rejection is exactly a
            // first element of the lint list (same walker), so the
            // identity check can never fire on unrelated errors
            // (run-guard, infra).
            if crate::scenario::lint_scenario(&scenario).first() == Some(&err) {
                eprintln!(
                    "bevy_playtest: run with {}=1 to see all scenario \
                     errors at once",
                    ENV_LINT
                );
            }
            reject(config, &err.to_string())
        }
    };
    report.scenario_source = Some(source.to_string());
    // Parameterization stamp: the run's effective merged
    // parameters, preset name, and applied bot overrides —
    // recorded so a parameterized run's report is reproducible
    // from its own contents. Absent when no parameterization was
    // involved (builtin literals, plain scenarios); absence means
    // "not parameterized", never "empty parameters". Lint reports
    // never reach here and never carry it (the author already
    // knows the invocation's provenance; a lint report claiming
    // params it never ran with would be the exact
    // false-provenance risk this stamp exists to prevent).
    report.effective_params = effective_params;
    match write_report(&config.report_path, &report) {
        Ok(()) => {}
        Err(err) => reject(config, &err),
    }
    println!("bevy_playtest: report written to {}", config.report_path);
    let rerun = rerun_command(Some(&config.scenario_path), Some(&config.report_path));
    emit_stderr_summary(&report, rerun.as_deref());
    std::process::exit(report.status.exit_code())
}

/// Run the scenario linter instead of the frame loop:
/// `BEVY_PLAYTEST_LINT=1 BEVY_PLAYTEST_SCENARIO=... <game>` collects
/// every scenario validation error at once (aggregate, never
/// first-error-only) and exits without running a single frame.
///
/// Exit codes: findings → [`exit_code::GAME_FAILURE`] (rejected
/// config, front-loading the same rejections a normal run would give
/// one at a time), a boot panic → [`exit_code::CRASH`], lint
/// infra/config failures (report unwritable, etc.) →
/// [`exit_code::CONFIG_REJECTED`]. A CLEAN lint exits
/// [`exit_code::PASS`] with the standard report — meaning "the
/// config is coherent", NEVER "the game will pass": frame-level
/// judgments are out of lint's scope entirely.
///
/// The report is the standard `PlaytestReport` (same schema every
/// other takeover run produces): status `{"game_failure": ...}` for
/// findings or `{"crash": ...}` for a boot panic, `harness_mode` set
/// to the lint mode marker, and each finding riding `violations` as
/// a `lint_finding` entry (mirroring `scenario_error`'s channel) —
/// the rule name is lint-specific, so findings never mix with a
/// real run's oracle entries.
fn run_lint(
    app: &mut App,
    scenario: &crate::scenario::Scenario,
    scenario_path: &str,
    report_path: &str,
    source: &str,
) -> ! {
    let mut findings = crate::scenario::lint_scenario(scenario);
    // Stage 2 — the type-registry probe: when stage 1 found nothing,
    // or when its findings are all NotImplemented gates (a rule whose
    // shape is fully validated but whose EVALUATION is gated off —
    // a gated rule's author still needs selector/exclude feedback).
    // Hard Rejected errors still suppress stage 2, because every
    // stage-2 check presupposes the stage-1 shape (a resource_check
    // with no `resource` field, say, has nothing to probe): findings
    // append to the same aggregate list, and the author fixes stage
    // 1 first when both stages fire, exactly like fixing the first
    // error before seeing the second today. A typo'd selector under
    // a gated rule surfaces at lint time instead of after the
    // recorder ships — the docs' "probe is live while gated" claim
    // is thereby true at every commit of the slice, not just after
    // the gate lifts.
    //
    // The probe runs REAL game schedules (plugin finishing plus one
    // warm-up frame) and shares the run's crash contract exactly: a
    // game that panics at boot must not turn a lint invocation into
    // an uncompilable-looking exit-101 crash with no report. The
    // panic hook, run guard, and catch_unwind mirror run_scenario's
    // doctrine — the game crashed, the config was never linted —
    // and the report says so in lint's schema (exit CRASH).
    let probe_gated_only = findings
        .iter()
        .all(|f| matches!(f, crate::scenario::ScenarioError::NotImplemented(_)));
    let mut panic_capture: Option<(String, Option<String>)> = None;
    let probe_crashed = if (findings.is_empty() || probe_gated_only) && lint_probe_wanted(scenario)
    {
        crate::driver::install_panic_hook();
        let guard = crate::sinks::try_acquire_run().ok();
        let owned = guard.is_some();
        let result = {
            let _panic_owner = owned.then(crate::sinks::own_panic_output);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                lint_registry_probe(app, scenario)
            }))
        };
        if result.is_err() && owned {
            panic_capture = crate::sinks::drain()
                .into_iter()
                .find_map(|event| match event {
                    crate::sinks::Captured::Panic {
                        message, location, ..
                    } => Some((message, location)),
                    _ => None,
                });
        }
        drop(guard);
        match result {
            Ok(found) => {
                findings.extend(found);
                false
            }
            Err(_) => true,
        }
    } else {
        false
    };
    // Ensure stage — the registry walk for scenario.ensure entries.
    // UNLIKE stage 2, this probe does NOT presuppose the stage-1
    // shape: an ensure entry's registry resolution is fully
    // independent of every other scenario section, so a duplicate
    // entry name (stage 1, offline) must not bury an unresolvable
    // component (here, online) — the author fixes both lists at
    // once (the ensure aggregate-all doctrine: sibling entries list
    // together). Belt-and-braces only up to run-start, which
    // re-resolves against the boot registry and stays authoritative
    // (R1-3/R1-8).
    #[cfg(feature = "ensure")]
    let mut ensure_crashed = false;
    #[cfg(feature = "ensure")]
    if scenario.ensure.is_some() {
        crate::driver::install_panic_hook();
        let guard = crate::sinks::try_acquire_run().ok();
        let owned = guard.is_some();
        let result = {
            let _panic_owner = owned.then(crate::sinks::own_panic_output);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ensure_lint_probe(app, scenario)
            }))
        };
        if result.is_err() && owned {
            panic_capture = crate::sinks::drain()
                .into_iter()
                .find_map(|event| match event {
                    crate::sinks::Captured::Panic {
                        message, location, ..
                    } => Some((message, location)),
                    _ => None,
                });
        }
        drop(guard);
        match result {
            Ok(found) => findings.extend(found),
            Err(_) => ensure_crashed = true,
        }
    }
    #[cfg(feature = "ensure")]
    let probe_crashed = probe_crashed || ensure_crashed;
    #[cfg(not(feature = "ensure"))]
    let probe_crashed = probe_crashed;
    let mut report = crate::state::PlaytestReport::crashed_empty();
    // Lint mode is not a run: its status is the lint verdict (a boot
    // crash, no lint finding, or lint findings), not crate::verdict.
    report.status = if probe_crashed {
        crate::enums::PlaytestStatus::Crash {
            phase: "setup".to_string(),
            message: Some(
                panic_capture
                    .as_ref()
                    .map(|(message, _)| message.clone())
                    .unwrap_or_else(|| "game panicked during the lint warm-up frame".to_string()),
            ),
            location: panic_capture.and_then(|(_, location)| location),
        }
    } else if findings.is_empty() {
        crate::enums::PlaytestStatus::Pass
    } else {
        crate::enums::PlaytestStatus::GameFailure {
            first_unmet: findings
                .first()
                .map(|f| format!("lint_finding @ scenario: {f}")),
            tick: Some(0),
            observed: findings.first().map(|f| f.to_string()),
            last_input: None,
        }
    };
    if probe_crashed {
        let message = match &report.status {
            crate::enums::PlaytestStatus::Crash { message, .. } => message
                .clone()
                .unwrap_or_else(|| "unknown panic".to_string()),
            _ => "unknown panic".to_string(),
        };
        report.error = Some(format!(
            "game panicked during the lint warm-up frame: {message}"
        ));
    }
    report.harness_mode = HARNESS_MODE_LINT.to_string();
    report.scenario_source = Some(source.to_string());
    report.violations = findings
        .iter()
        .map(|err| crate::state::ViolationEntry {
            rule: crate::rules::Rule::LintFinding.into(),
            target: "scenario".to_string(),
            first_frame: 0,
            last_frame: 0,
            count: 1,
            detail: err.to_string(),
            last_detail: err.to_string(),
            meta: None,
            phase: None,
            issue: None,
            suppressed_by: None,
        })
        .collect();
    // Same summary contract as a real run: pure function of the
    // report's own rows plus escalation context (lint findings gate
    // unconditionally — never informational, never escalated — so
    // false/false is the accurate context here; a lint run has no
    // held trace, so no near-miss rows).
    report.compute_finding_summary(false, false);
    // Mint + lint is an incompatible pairing (issues.rs refuses
    // the same combination from the other side): lint findings are
    // authoring errors, never game bugs — minting them would write
    // candidate issues from a report that never ran a frame. Refuse
    // LOUDLY (stderr + the report's minted_issues witness block,
    // never a silent ignore; the twin is lint::
    // lint_e2e_mint_opt_in_is_refused_loudly_in_lint_mode).
    let mut mint_refusal = None;
    if std::env::var_os(crate::issues::ENV_UPDATE_ISSUES).is_some_and(|v| !v.is_empty()) {
        let refusal = format!(
            "mint refused: {} is incompatible with lint mode — \
             lint findings are authoring errors, never game bugs",
            crate::issues::ENV_UPDATE_ISSUES
        );
        report.minted_issues = Some(crate::issues::MintedIssues {
            minted: vec![],
            updated: vec![],
            refused: vec![refusal.clone()],
        });
        mint_refusal = Some(refusal);
    }
    // Outcome block first (first-10-lines contract), then the verbose
    // finding/probe/refusal lines, then any report-write error.
    let rerun = rerun_command(Some(scenario_path), Some(report_path));
    emit_stderr_summary(&report, rerun.as_deref());
    for err in &findings {
        eprintln!("bevy_playtest: {err}");
    }
    if probe_crashed {
        eprintln!(
            "bevy_playtest: the game panicked during the lint warm-up frame — \
             this is a game boot crash, not a lint finding; the scenario was \
             not probed"
        );
    }
    if let Some(refusal) = mint_refusal {
        eprintln!("bevy_playtest: {refusal}");
    }
    if let Err(err) = write_report(report_path, &report) {
        eprintln!("bevy_playtest: {err}");
        std::process::exit(exit_code::CONFIG_REJECTED);
    }
    println!("bevy_playtest: report written to {report_path}");
    std::process::exit(report.status.exit_code())
}

/// Whether the scenario has anything the type-registry probe could
/// ever find a DEFINITE error for. When it does not, the probe's
/// cost and risk (plugin finishing, one real warm-up frame — asset
/// loads, saves, anything a game does at Startup) would buy
/// nothing: the probe cannot produce a finding. Skipping the boot
/// keeps linting a probe-free scenario side-effect-free.
fn lint_probe_wanted(scenario: &crate::scenario::Scenario) -> bool {
    use crate::enums::InvariantRule;
    let invariant_probe = scenario.invariants.iter().any(|inv| {
        match inv.rule {
            InvariantRule::ComponentCheck
            | InvariantRule::ResourceCheck
            | InvariantRule::StagnantResource => true,
            // The probe arm for nodes_in_bounds resolves a
            // `with_component` selector against the registry; a
            // selector-less (all-entities) declaration gives it
            // nothing to resolve, so the boot would be paid for a
            // guaranteed-empty probe.
            InvariantRule::NodesInBounds => inv.target_selector.is_some(),
            // pairwise_separation resolves its selector via the
            // same registry machinery, at both probe and run time
            // (the driver-loop episode recorder uses the same
            // resolution).
            InvariantRule::PairwiseSeparation => true,
            // tracks resolves BOTH selectors (leader and
            // follower) via the same registry machinery at probe
            // time, and the two leaf paths via the entity-path
            // probe — a typo in the leader name or either leaf
            // would otherwise masquerade as "never observed" /
            // "never agreed" for the entire run.
            InvariantRule::Tracks => true,
            // The L4 temporal operator resolves its resource,
            // watched path, and optional driver leaf via the same
            // registry machinery at probe time — the typos there
            // would otherwise masquerade as "never observed" /
            // "never armed" for the entire run.
            InvariantRule::Response => true,
            // dangling_entity_ref resolves NOTHING by name — the
            // registry is the selection (every registered game
            // component is in scope), so there is no typo to
            // front-load: a boot would buy nothing.
            InvariantRule::DanglingEntityRef => false,
        }
    });
    invariant_probe || progress_surface_probe_wanted(scenario)
}

/// Whether the progress configuration names any surface entry the
/// probe could flag: markers (every non-off mode) and exact
/// `include_paths` entries (auto mode). The recorder resolves these
/// against registered-and-currently-inserted pairs at the run's
/// first sample, so a typo in them is a DEFINITE run error — the
/// class lint exists to front-load. Prefix entries (`foo::`) and
/// mode-off need no boot.
fn progress_surface_probe_wanted(scenario: &crate::scenario::Scenario) -> bool {
    let progress = &scenario.liveness.progress;
    if progress.mode == crate::scenario::ProgressMode::Off {
        return false;
    }
    let has_markers = progress.markers.iter().any(|m| !m.trim().is_empty());
    let has_exact_include = progress.mode == crate::scenario::ProgressMode::Auto
        && progress
            .include_paths
            .iter()
            .any(|p| !p.trim().is_empty() && !p.ends_with("::"));
    has_markers || has_exact_include
}

/// Stage 2: the type-registry probe. Booted-App checks stage 1 cannot
/// do — names and reflect paths resolve against the game's ACTUAL
/// TypeRegistry, not just the config's internal coherence.
///
/// Zero-frame contract (relaxed from a strict no-frames doctrine
/// to the warm-up doctrine): exactly ONE warm-up `app.update()` runs
/// before probing, so plugin building finishes, Startup schedules
/// run, and Startup-spawned entities exist for instance-level path
/// confirmation. One frame is not a playtest: no bot input, no
/// oracle evaluation, no frame-level judgments — the probe still
/// cannot say ANYTHING about how the game behaves across a run.
///
/// Doctrine — definite errors only:
/// - Resolution failures (unknown name, ambiguous short name, wrong
///   reflection data) are findings: these errors are certain to
///   resurface as `oracle_error` config errors at run time, so lint
///   front-loads them.
/// - Absence is NEVER a finding (the `reflect_resource` Absent
///   doctrine): a registered-but-never-inserted resource may arrive
///   later; entities may spawn after the single warm-up frame.
/// - Instance-level path failures are findings ONLY when an instance
///   exists to check against (present at the warm-up frame). When no
///   instance exists, the path stays UNCONFIRMED — stage 2 is silent
///   about it rather than guessing (a "cannot confirm" line for every
///   unprovable thing would bury the definite errors in noise).
///
/// Every stage-2 finding mirrors the run's resolution machinery —
/// the probe reuses `invariant_eval`'s builders
/// (`resolve_registration`, `resolve_entity_numeric_path`,
/// `reflect_resource`, `reflect_numeric_path`) so the wording
/// cannot drift between lint and run.
/// The registry walk for `scenario.ensure` entries in lint mode:
/// finish plugin building, run ONE warm-up frame (the same crash
/// contract as the stage-2 probe — a game that panics at boot
/// crashes the lint, it is never a finding), then resolve every
/// ensure entry INDIVIDUALLY against the built binary's registry
/// so sibling findings aggregate (a duplicate name at stage 1
/// must not bury an unresolvable component here). Resolution
/// messages are the run's own (shared `resolve_entry`), so lint
/// and run-start wording cannot drift; run-start re-resolves at
/// boot and stays authoritative (R1-3/R1-8).
#[cfg(feature = "ensure")]
fn ensure_lint_probe(
    app: &mut App,
    scenario: &crate::scenario::Scenario,
) -> Vec<crate::scenario::ScenarioError> {
    use crate::scenario::ScenarioError;

    let deadline = std::time::Instant::now() + crate::driver::PLUGIN_READINESS_DEADLINE;
    if let Err(reason) = crate::driver::finish_plugins_until(app, deadline) {
        return vec![ScenarioError::Rejected(reason)];
    }
    app.update();

    let world = app.world_mut();
    let Some(atr) = world
        .get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
        .cloned()
    else {
        return scenario
            .ensure
            .as_ref()
            .map(|ensure| {
                (1..=ensure.entries.len())
                    .map(|_| {
                        ScenarioError::Rejected(crate::invariant_eval::no_atr_message(
                            "ensure entry probes",
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
    };
    let registry = atr.read();
    let Some(ensure) = scenario.ensure.as_ref() else {
        return Vec::new();
    };
    crate::ensure::lint_resolve_findings(ensure, &registry)
        .into_iter()
        .map(ScenarioError::Rejected)
        .collect()
}

fn lint_registry_probe(
    app: &mut App,
    scenario: &crate::scenario::Scenario,
) -> Vec<crate::scenario::ScenarioError> {
    use crate::enums::InvariantRule;
    use crate::scenario::ScenarioError;

    // Finish plugin building exactly like the frame loop would, then
    // run exactly ONE warm-up update: Startup schedules execute and
    // their entities exist for the instance-level checks below.
    let deadline = std::time::Instant::now() + crate::driver::PLUGIN_READINESS_DEADLINE;
    if let Err(reason) = crate::driver::finish_plugins_until(app, deadline) {
        return vec![ScenarioError::Rejected(reason)];
    }
    app.update();

    let mut findings = Vec::new();
    let world = app.world_mut();
    let Some(atr) = world
        .get_resource::<bevy_ecs::reflect::AppTypeRegistry>()
        .cloned()
    else {
        // No registry at all: the same definite infra error the run's
        // oracle raises at frame 0 — front-load it. One finding per
        // probeable invariant, each naming its own tier, mirroring
        // the run's per-invariant oracle_error wording exactly (the
        // shared builder guarantees the match).
        for inv in &scenario.invariants {
            use crate::enums::InvariantRule;
            let tier = match inv.rule {
                InvariantRule::NodesInBounds => "with_component bounds checks",
                InvariantRule::ComponentCheck => "reflected component checks",
                InvariantRule::ResourceCheck | InvariantRule::StagnantResource => {
                    "reflected resource checks"
                }
                InvariantRule::PairwiseSeparation => "pairwise separation selector probes",
                InvariantRule::Tracks => "tracks selector probes",
                InvariantRule::Response => "L4 temporal leaf probes",
                InvariantRule::DanglingEntityRef => "dangling entity ref sweeps",
            };
            findings.push(ScenarioError::Rejected(format!(
                "invariant '{}': {}",
                inv.name,
                crate::invariant_eval::no_atr_message(tier)
            )));
        }
        return findings;
    };
    let registry = atr.read();

    /// Every component name a selector names — the single form yields
    /// one name, the union form yields its members (authored order),
    /// and `all` yields none. Stage-2 probe arms iterate this so a
    /// union target gets the SAME definite-resolution probes a single
    /// name gets (union-or-nothing, the failing name in the error).
    fn probe_selector_names(selector: Option<&crate::enums::TargetSelector>) -> Vec<&str> {
        match selector {
            Some(crate::enums::TargetSelector::WithComponent { name }) => vec![name.as_str()],
            Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
                names.iter().map(|n| n.as_str()).collect()
            }
            _ => Vec::new(),
        }
    }
    for inv in &scenario.invariants {
        let inv_name = |finding: &str| format!("invariant '{}': {finding}", inv.name);
        match inv.rule {
            InvariantRule::ComponentCheck => {
                // Stage 1 already guaranteed the shape (the probe runs
                // only on a stage-1-clean scenario). Union-or-nothing:
                // EVERY named component gets the full path probe
                // (decision 10) — the union walk dedups entities at
                // eval, so the probe is per name.
                let Some(path) = inv.path.as_deref() else {
                    continue;
                };
                for name in probe_selector_names(inv.target_selector.as_ref()) {
                    probe_component_check(world, &registry, inv_name, name, path)
                        .into_iter()
                        .for_each(|f| findings.push(f));
                }
            }
            InvariantRule::NodesInBounds => {
                // Selector names resolve dynamically at run time via
                // the same machinery the component_check probe below
                // uses; nothing extra to probe here beyond it.
                for name in probe_selector_names(inv.target_selector.as_ref()) {
                    // Only the TYPE needs to resolve for bounds
                    // recording; there is no numeric path to confirm.
                    if let Err(why) =
                        crate::invariant_eval::resolve_registration(&registry, name, "component")
                    {
                        findings.push(ScenarioError::Rejected(inv_name(&why)));
                    }
                }
            }
            InvariantRule::PairwiseSeparation => {
                // Same probe doctrine as nodes_in_bounds: the
                // selector names a component TYPE that must resolve
                // at run time; there is no numeric path to confirm.
                for name in probe_selector_names(inv.target_selector.as_ref()) {
                    if let Err(why) =
                        crate::invariant_eval::resolve_registration(&registry, name, "component")
                    {
                        findings.push(ScenarioError::Rejected(inv_name(&why)));
                    }
                }
            }
            InvariantRule::ResourceCheck | InvariantRule::StagnantResource => {
                let Some(resource) = inv.resource.as_deref() else {
                    continue;
                };
                // The watched leaf lives on the primary resource.
                let primary = crate::invariant_eval::reflect_resource(world, &registry, resource);
                if let Err(why) = &primary {
                    findings.push(ScenarioError::Rejected(inv_name(why)));
                } else if let Ok(crate::invariant_eval::ResourceView::Value(value)) = &primary {
                    if let Err(why) = crate::invariant_eval::reflect_numeric_path(
                        *value,
                        inv.path.as_deref().expect("stage-1 guaranteed"),
                        "resource",
                    ) {
                        findings.push(ScenarioError::Rejected(inv_name(&why)));
                    }
                }
                // stagnant_resource: the driver leaf lives on
                // `driver_resource`, or the primary resource when the
                // field is omitted (the documented default).
                if inv.rule == InvariantRule::StagnantResource {
                    let driver_root = inv.driver_resource.as_deref().unwrap_or(resource);
                    let driver =
                        crate::invariant_eval::reflect_resource(world, &registry, driver_root);
                    if let Err(why) = &driver {
                        findings.push(ScenarioError::Rejected(inv_name(why)));
                    } else if let Ok(crate::invariant_eval::ResourceView::Value(value)) = &driver {
                        if let Err(why) = crate::invariant_eval::reflect_numeric_path(
                            *value,
                            inv.driver_path.as_deref().expect("stage-1 guaranteed"),
                            "resource",
                        ) {
                            findings.push(ScenarioError::Rejected(inv_name(&why)));
                        }
                    }
                }
            }
            InvariantRule::Tracks => {
                // The probe resolves everything the episode
                // recorder will: both selector components (the
                // leader and follower sets) and both leaf paths,
                // via the fallback-aware entity-path probe
                // (selector component first, Transform fallback —
                // the run-time doctrine mirrored at probe time).
                // A typo in any would masquerade as "never
                // observed" / "never agreed" for the whole run.
                for (selector, path) in [
                    (inv.leader_selector.as_ref(), inv.leader_path.as_deref()),
                    (inv.follower_selector.as_ref(), inv.follower_path.as_deref()),
                ] {
                    // Union-or-nothing (decision 10): every named
                    // component resolves, and a declared leaf path
                    // probes against EVERY name — the tracks
                    // fallback-aware probe per name. `all`
                    // followers have no selector component to
                    // resolve; the leaf still walks below when a
                    // component IS at hand.
                    for name in probe_selector_names(selector) {
                        if let Err(why) = crate::invariant_eval::resolve_registration(
                            &registry,
                            name,
                            "component",
                        ) {
                            findings.push(ScenarioError::Rejected(inv_name(&why)));
                            continue;
                        }
                        if let Some(p) = path {
                            if let Err(why) = crate::invariant_eval::probe_tracks_leaf_with_fallback(
                                &registry, name, p,
                            ) {
                                findings.push(ScenarioError::Rejected(inv_name(&why)));
                            }
                        }
                    }
                }
                // A declared driver leaf (the shared soak grammar)
                // resolves like containment's would; the probe
                // front-loads the definite resolution error.
                if let (Some(res_name), Some(path)) =
                    (inv.driver_resource.as_deref(), inv.driver_path.as_deref())
                {
                    let view = crate::invariant_eval::reflect_resource(world, &registry, res_name);
                    if let Err(why) = &view {
                        findings.push(ScenarioError::Rejected(inv_name(why)));
                    } else if let Ok(crate::invariant_eval::ResourceView::Value(value)) = &view {
                        if let Err(why) =
                            crate::invariant_eval::reflect_numeric_path(*value, path, "resource")
                        {
                            findings.push(ScenarioError::Rejected(inv_name(&why)));
                        }
                    }
                }
            }
            InvariantRule::Response => {
                // The L4 temporal probe mirrors the
                // stagnant_resource one: resolve the resource and
                // the watched leaf; resolve the declared driver
                // leaf when present. Absence is NEVER a finding (the
                // Absent doctrine: a late-arriving resource may
                // still resolve later) — definite resolution
                // errors only.
                let Some(resource) = inv.resource.as_deref() else {
                    continue;
                };
                let primary = crate::invariant_eval::reflect_resource(world, &registry, resource);
                if let Err(why) = &primary {
                    findings.push(ScenarioError::Rejected(inv_name(why)));
                } else if let Ok(crate::invariant_eval::ResourceView::Value(value)) = &primary {
                    if let Err(why) = crate::invariant_eval::reflect_numeric_path(
                        *value,
                        inv.path.as_deref().expect("stage-1 guaranteed"),
                        "resource",
                    ) {
                        findings.push(ScenarioError::Rejected(inv_name(&why)));
                    }
                }
                // A declared driver leaf (the stagnant grammar)
                // resolves like stagnant's would.
                if let (Some(res_name), Some(path)) =
                    (inv.driver_resource.as_deref(), inv.driver_path.as_deref())
                {
                    let view = crate::invariant_eval::reflect_resource(world, &registry, res_name);
                    if let Err(why) = &view {
                        findings.push(ScenarioError::Rejected(inv_name(why)));
                    } else if let Ok(crate::invariant_eval::ResourceView::Value(value)) = &view {
                        if let Err(why) =
                            crate::invariant_eval::reflect_numeric_path(*value, path, "resource")
                        {
                            findings.push(ScenarioError::Rejected(inv_name(&why)));
                        }
                    }
                }
            }
            InvariantRule::DanglingEntityRef => {
                // The sweep resolves NOTHING by name: the registry
                // is the selection. Nothing to probe here — the
                // arm exists because the match is exhaustive; the
                // run's own no-ATR oracle_error covers the only
                // infra failure this rule can hit.
            }
        }
    }
    // Progress-surface probe: markers and exact include_paths
    // entries resolve at the run's FIRST sampled frame, so a typo in
    // them is a definite run error (`oracle_error` at frame 0 plus
    // whatever second-order finding the missing channel causes) —
    // the exact class lint front-loads. Shared resolution with the
    // recorder (lint_probe_surface reuses initialize's flow), so the
    // message cannot drift between lint and run.
    for problem in crate::progress::lint_probe_surface(world, &scenario.liveness.progress) {
        findings.push(ScenarioError::Rejected(format!(
            "progress surface entry failed to resolve — {problem}"
        )));
    }
    findings
}

/// Probe one `component_check` invariant: the selector type must
/// resolve with component reflection data (definite errors — the run
/// would emit them as `oracle_error` at its first matched frame), and
/// the numeric `path` must resolve on every entity bearing the
/// selector at the warm-up frame (selector first, Transform
/// fallback — `eval_one`'s doctrine, mirrored word-for-word). Zero
/// matched entities: unconfirmed, no finding (the component may
/// spawn later).
fn probe_component_check(
    world: &bevy_ecs::prelude::World,
    registry: &bevy_reflect::TypeRegistry,
    inv_name: impl Fn(&str) -> String,
    name: &str,
    path: &str,
) -> Vec<crate::scenario::ScenarioError> {
    use crate::scenario::ScenarioError;
    let mut findings = Vec::new();
    let registration =
        match crate::invariant_eval::resolve_registration(registry, name, "component") {
            Err(why) => {
                findings.push(ScenarioError::Rejected(inv_name(&why)));
                return findings;
            }
            Ok(r) => r,
        };
    let Some(reflect_component) = registration.data::<bevy_ecs::reflect::ReflectComponent>() else {
        findings.push(ScenarioError::Rejected(inv_name(
            &crate::invariant_eval::not_a_reflected_component_message(name),
        )));
        return findings;
    };
    for entity_ref in world.iter_entities() {
        let Some(reflect) = reflect_component.reflect(entity_ref) else {
            continue;
        };
        // Selector first, Transform fallback — the shared resolver
        // guarantees the message matches eval_one's word-for-word,
        // including the entity annotation.
        let value = crate::invariant_eval::resolve_entity_numeric_path(reflect, &entity_ref, path);
        if let Err(why) = value {
            // One definite instance-level failure is enough: the run
            // hits it on the first matched frame.
            findings.push(ScenarioError::Rejected(inv_name(&why)));
            break;
        }
    }
    findings
}

/// Case-sensitive magic literal for the built-in smoke scenario.
pub const SMOKE_LITERAL: &str = "smoke";

/// `harness_mode` marker for lint-mode reports. Relocated to the
/// always-compiled `state` module as
/// [`crate::state::HARNESS_MODE_LINT`] (one definition — the core
/// `issues` module compares against it in every feature
/// combination); re-exported here so existing importers are
/// unchanged.
pub use crate::state::HARNESS_MODE_LINT;

/// Case-sensitive magic literal for the built-in default battery:
/// the zero-config battery run. Accepted as a `BEVY_PLAYTEST_SCENARIO`
/// value.
pub const BATTERY_LITERAL: &str = "battery";

/// The built-in smoke scenario: explorer bot (a minimal 5s check of the
/// explorer input path), no authored invariants (the global oracles still
/// run), ~5s at default tps. Constructed in code
/// through the same `validate_scenario` path as a parsed file so it can
/// never drift from the schema contract.
pub fn smoke_scenario() -> Result<crate::scenario::Scenario, String> {
    let scenario: crate::scenario::Scenario = serde_json::from_str(
        r#"{"name":"smoke","bot":{"type":"explorer","seed":42},"duration_s":5.0,"liveness":{"progress":{"mode":"off"}}}"#,
    )
    .map_err(|err| format!("built-in smoke scenario failed to parse: {err}"))?;
    crate::scenario::validate_scenario(&scenario)
        .map_err(|err| format!("built-in smoke scenario failed validation: {err}"))?;
    Ok(scenario)
}

/// The built-in default battery: the zero-config battery run. Single
/// seeded explorer pass with all oracles (20s run, 15s frozen-world
/// grace — shorter than the run so the liveness oracle CAN fire;
/// static-screen games are covered by the grace, not by an unreachable
/// oracle). Progress-liveness runs in auto mode; a game with no
/// reflected game-state types reports nothing extra (rules-audit
/// demote: an empty surface in an undeclared scenario is silent), so
/// the quick start is green on a stock game. The battery declares no
/// progress either, so a stall is silent too. A scenario file that
/// declares progress — e.g.
/// `"liveness": {"progress": {"require_surface": true}}` — opts in: a
/// stall gates under `stalled_progress`, and an empty surface is
/// reported warn-only under `progress_surface_empty`.
/// Multi-seed aggregation lands with the runner-side battery
/// API; the takeover runs one pass per process by design (replay
/// verification needs process-clean state).
pub fn battery_scenario() -> Result<crate::scenario::Scenario, String> {
    let scenario: crate::scenario::Scenario = serde_json::from_str(
        r#"{"name":"battery","bot":{"type":"explorer","seed":42},"duration_s":20.0,"liveness":{"timeout_s":15.0}}"#,
    )
    .map_err(|err| format!("built-in battery scenario failed to parse: {err}"))?;
    crate::scenario::validate_scenario(&scenario)
        .map_err(|err| format!("built-in battery scenario failed validation: {err}"))?;
    Ok(scenario)
}

/// The built-in battery scenario WITH the external explore-captures
/// override applied (see [`crate::params::ENV_PARAMS`] payloads like
/// `{"params":{"battery_explore_captures":8}}`). The override acts
/// the same way a document field would — parsed by the strict scenario
/// schema and linted — so a typo in the value rejects loudly before
/// the first tick, and the provenance is stamped on the report via
/// `effective_params` (a run with captures on is reproducible from
/// its own report). Keys other than `battery_explore_captures` reject:
/// the battery literal declares no tokens, so an external param could
/// never substitute anywhere and would otherwise silently do nothing
/// (the unused-param guard's rationale, applied to the builtin path).
pub fn battery_scenario_with_params(
    external: &crate::params::ScenarioOverrides,
) -> Result<
    (
        crate::scenario::Scenario,
        Option<crate::params::EffectiveParams>,
    ),
    String,
> {
    let mut scenario = battery_scenario()?;
    let mut sources = std::collections::BTreeMap::new();
    // Preset parity (r1 NIT 4 fold): the battery literal exposes NO
    // parameter tokens, so an external preset (like an unknown
    // parameter) could substitute nowhere. Same honesty rule,
    // same rejection: "could substitute nowhere" rejects, not
    // silently drops — a caller who PREPARED a preset for the
    // battery would otherwise believe it acted.
    if external.preset.is_some() {
        return Err("the builtin battery scenario accepts no preset — its \
             literal has no parameter tokens for a preset to substitute \
             into; remove the preset or target a file scenario"
            .to_string());
    }
    for (key, value) in &external.params {
        if key != "battery_explore_captures" {
            return Err(format!(
                "unknown battery parameter '{key}' — the builtin battery \
                 scenario accepts only battery_explore_captures (a number \
                 of explore auto-captures); other parameters would never \
                 substitute anywhere in the builtin literal"
            ));
        }
        let Some(n) = value.as_u64().filter(|n| *n <= 512) else {
            return Err(format!(
                "battery_explore_captures must be an integer in 1..=512, \
                 got {value}"
            ));
        };
        if n == 0 {
            return Err("battery_explore_captures 0 is a no-op masquerading as \
                 configuration — omit the key (off) or set >= 1"
                .into());
        }
        scenario.explore_captures = Some(n as usize);
        sources.insert(key.clone(), crate::params::ParamSource::External);
    }
    if scenario.explore_captures.is_some() {
        // Re-lint with the field set so every honesty rule runs
        // (explorer present, screen feature present) against the
        // ACTUAL effective scenario, not the untouched literal.
        crate::scenario::validate_scenario(&scenario)
            .map_err(|err| format!("built-in battery scenario failed validation: {err}"))?;
    }
    let provenance = scenario
        .explore_captures
        .map(|_| crate::params::EffectiveParams {
            preset: None,
            params: external.params.clone(),
            sources,
            bot_overrides: None,
        });
    Ok((scenario, provenance))
}

enum LoadedScenario {
    File {
        scenario: crate::scenario::Scenario,
        /// Parameterization provenance stamped on the report when
        /// the document (or the external layer) parameterized the
        /// run; `None` for a plain scenario — absence on the report
        /// means "not parameterized", never "empty params".
        effective: Option<crate::params::EffectiveParams>,
    },
}

/// Load a FILE scenario through the parameterization seam: parse
/// the raw JSON, strip + merge + substitute the parameter layers
/// (document `preset`/`params`, then the external
/// [`crate::params::ENV_PARAMS`] layer), and only THEN hand the
/// post-substitution tree to the strict schema. Substitution
/// therefore cannot widen the accepted-document boundary: every
/// strict rejection (deny_unknown_fields, validation, lint) sees
/// exactly what the author would have written by hand. Builtin
/// literals (smoke/battery) are typed Rust, not documents, and
/// bypass the seam — no parameterization axis there until asked.
fn load_scenario(
    path: &str,
    external: &crate::params::ScenarioOverrides,
) -> Result<LoadedScenario, String> {
    let bytes =
        std::fs::read(path).map_err(|err| format!("cannot read scenario '{path}': {err}"))?;
    let doc = serde_json::from_slice::<serde_json::Value>(&bytes)
        .map_err(|err| format!("invalid scenario '{path}' (not valid JSON): {err}"))?;
    let (scenario, effective) = crate::params::scenario_from_document(doc, external)
        .map_err(|err| format!("invalid scenario '{path}': {err}"))?;
    Ok(LoadedScenario::File {
        scenario,
        effective,
    })
}

fn write_report(path: &str, report: &crate::state::PlaytestReport) -> Result<(), String> {
    let json = serde_json::to_string_pretty(report)
        .map_err(|err| format!("cannot serialize report: {err}"))?;
    std::fs::write(path, json).map_err(|err| format!("cannot write report '{path}': {err}"))
}

/// `DefaultPlugins` equivalent that plays well with [`PlaytestPlugin`].
///
/// Use `PlaytestDefaultPlugins`: bevy_winit builds its event loop at
/// plugin build and otherwise needs a display, so a runner swap alone is
/// too late on a display-less host. `RenderPlugin` still needs a GPU
/// adapter (hardware or lavapipe).
///
/// - No env vars set: identical to `bevy::DefaultPlugins` (pure pass-through).
/// - [`ENV_SCENARIO`] or [`ENV_HEADLESS`] set: drops
///   `WinitPlugin` and adds `ScheduleRunnerPlugin::run_loop` so the app
///   ticks headless. (bevy_winit 0.20 builds its event loop eagerly in
///   `WinitPlugin::build` — a display-less host panics before any
///   runner swap could intervene, so removing the plugin is the only
///   reliable headless path.)
/// - [`ENV_SCENARIO`] only (a playtest run will drive this app via
///   `run_scenario`): additionally drops `LogPlugin` so the harness's
///   capture subscriber can install as the global tracing default —
///   `LogPlugin` would install its own at plugin-build time and the
///   global default is write-once per process, permanently blinding
///   log capture. The harness's fmt layer replaces LogPlugin's
///   console output (RUST_LOG honored, default INFO). Deliberately
///   NOT applied under [`ENV_HEADLESS`]: those run
///   the game normally and keep the game's own logging.
///
/// Requires the `takeover` feature (adds the `bevy_winit` and
/// `bevy` (DefaultPlugins) dependencies).
#[cfg(feature = "takeover")]
pub struct PlaytestDefaultPlugins;

#[cfg(feature = "takeover")]
impl bevy_app::prelude::PluginGroup for PlaytestDefaultPlugins {
    fn build(self) -> bevy_app::PluginGroupBuilder {
        let builder = bevy::DefaultPlugins.build();
        if std::env::var_os(ENV_SCENARIO).is_some() || std::env::var_os(ENV_HEADLESS).is_some() {
            let builder = builder.disable::<bevy_winit::WinitPlugin>().add(
                bevy_app::ScheduleRunnerPlugin::run_loop(std::time::Duration::from_secs_f64(
                    1.0 / 60.0,
                )),
            );
            // Only a scenario run installs the harness's capture
            // subscriber (run_scenario); headless-assert
            // children never do, so dropping LogPlugin there would
            // leave them with NO logging at all. Note: unconditional
            // `bevy::log::LogPlugin` reference relies on bevy's
            // default features including `bevy_log`.
            if std::env::var_os(ENV_SCENARIO).is_some() {
                builder.disable::<bevy::log::LogPlugin>()
            } else {
                builder
            }
        } else {
            builder
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_env<F: FnOnce() -> T, T>(vars: &[(&str, &str)], f: F) -> T {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        struct Guard(Vec<std::ffi::OsString>);
        impl Drop for Guard {
            fn drop(&mut self) {
                for key in &self.0 {
                    std::env::remove_var(key);
                }
            }
        }
        let mut removed = Vec::new();
        for (key, value) in vars {
            if std::env::var_os(key).is_some() {
                std::env::remove_var(key);
                removed.push(std::ffi::OsString::from(key));
            }
            std::env::set_var(key, value);
        }
        let guard = Guard(removed);
        let result = f();
        for (key, _) in vars {
            std::env::remove_var(key);
        }
        drop(guard);
        result
    }

    #[test]
    fn no_scenario_env_means_no_config() {
        with_env(&[], || {
            // No BEVY_PLAYTEST_* vars at all (parallel tests may set none).
            if std::env::var_os(ENV_SCENARIO).is_some() {
                return;
            }
            let cfg = read_env_config().unwrap();
            assert_eq!(cfg, Takeover::Inert);
        });
    }

    #[test]
    fn battery_scenario_literal_accepted() {
        // BEVY_PLAYTEST_SCENARIO=battery routes to the builtin battery.
        with_env(&[(ENV_SCENARIO, BATTERY_LITERAL)], || {
            let cfg = read_env_config().unwrap();
            assert_eq!(
                cfg,
                Takeover::Run(TakeoverConfig {
                    scenario_path: BATTERY_LITERAL.to_string(),
                    report_path: "bevy_playtest-battery.report.json".to_string(),
                    params: Default::default(),
                })
            );
        });
    }

    #[test]
    fn battery_scenario_validates() {
        battery_scenario().expect("built-in battery validates");
    }

    #[test]
    fn scenario_env_sets_paths() {
        with_env(
            &[(ENV_SCENARIO, "/tmp/s.json"), (ENV_REPORT, "/tmp/r.json")],
            || {
                let Takeover::Run(cfg) = read_env_config().unwrap() else {
                    panic!("expected Run")
                };
                assert_eq!(cfg.scenario_path, "/tmp/s.json");
                assert_eq!(cfg.report_path, "/tmp/r.json");
            },
        );
    }

    #[test]
    fn report_defaults_to_scenario_sibling() {
        with_env(&[(ENV_SCENARIO, "/tmp/s.json")], || {
            let Takeover::Run(cfg) = read_env_config().unwrap() else {
                panic!("expected Run")
            };
            assert_eq!(cfg.report_path, "/tmp/s.json.report.json");
        });
    }

    #[test]
    fn headless_only_env_yields_assert_branch() {
        with_env(&[(ENV_HEADLESS, "1")], || {
            let cfg = read_env_config().unwrap();
            assert_eq!(cfg, Takeover::HeadlessAssert);
        });
    }

    #[test]
    fn empty_scenario_env_rejects() {
        with_env(&[(ENV_SCENARIO, "  ")], || {
            let err = read_env_config().unwrap_err();
            assert!(err.contains("empty"), "{err}");
        });
    }

    #[test]
    fn source_scan_env_vars_are_accepted() {
        with_env(
            &[
                (ENV_SCENARIO, "/tmp/s.json"),
                (crate::discovery::source_scan::ENV_SOURCE_ROOT, "/tmp/src"),
                (crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE, "1"),
            ],
            || {
                let cfg = read_env_config().expect("source-scan vars are part of the env contract");
                assert!(matches!(cfg, Takeover::Run(_)));
            },
        );
    }

    #[test]
    fn unknown_env_var_rejects() {
        with_env(
            &[(ENV_SCENARIO, "/tmp/s.json"), ("BEVY_PLAYTEST_TURBO", "1")],
            || {
                let err = read_env_config().unwrap_err();
                assert!(err.contains("BEVY_PLAYTEST_TURBO"), "{err}");
            },
        );
    }

    #[test]
    fn plugin_is_inert_without_scenario() {
        if std::env::var_os(ENV_SCENARIO).is_some() {
            return;
        }
        let mut app = App::new();
        app.add_plugins(PlaytestPlugin);
        // Inert: no runner swap. Prove it by running to a normal exit.
        let exit = app.run();
        assert_eq!(exit, AppExit::Success);
    }

    #[test]
    fn smoke_literal_resolves_to_valid_scenario() {
        let scenario = smoke_scenario().expect("smoke validates");
        assert_eq!(
            scenario.single_bot().bot_type,
            crate::enums::BotType::Explorer
        );
        assert_eq!(scenario.duration_s, 5.0);
        assert_eq!(scenario.name.as_deref(), Some("smoke"));
    }

    #[test]
    fn smoke_literal_gets_cwd_report_default() {
        with_env(&[(ENV_SCENARIO, SMOKE_LITERAL)], || {
            let Takeover::Run(cfg) = read_env_config().unwrap() else {
                panic!("expected Run")
            };
            assert_eq!(cfg.report_path, "bevy_playtest-smoke.report.json");
        });
    }

    #[test]
    fn scenario_json_round_trips_into_config() {
        let dir = std::env::temp_dir();
        let path = dir.join("bevy_playtest_takeover_unit.json");
        let scenario: crate::scenario::Scenario = serde_json::from_str(
            r#"{"bot":{"type":"scripted","seed":3,"passive":true},"duration_s":0.1,"tps":60}"#,
        )
        .unwrap();
        std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
        let loaded = match load_scenario(
            path.to_str().unwrap(),
            &crate::params::ScenarioOverrides::default(),
        )
        .unwrap()
        {
            LoadedScenario::File {
                scenario,
                effective,
            } => {
                // Plain scenario: no parameterization involved.
                assert!(effective.is_none());
                scenario
            }
        };
        assert_eq!(
            serde_json::to_value(&loaded).unwrap(),
            serde_json::to_value(&scenario).unwrap()
        );
        let _ = std::fs::remove_file(&path);
    }

    // -----------------------------------------------------------------------
    // Stage-2 registry probe (lint_registry_probe)
    // -----------------------------------------------------------------------

    /// Test game: a registered reflected resource, INSERTED; a
    /// registered-but-never-inserted resource (the Absent doctrine);
    /// a registered component with an instance spawned in Startup.
    mod probe_game {
        use bevy_app::prelude::*;
        use bevy_ecs::prelude::*;
        use bevy_transform::prelude::*;

        #[derive(Resource, Debug, bevy_reflect::Reflect)]
        #[reflect(bevy_ecs::reflect::ReflectResource)]
        pub struct Score {
            pub home: f32,
        }

        /// Registered, never inserted — legit for lint (late
        /// arrival), would be vacuity at run time, never a lint
        /// finding.
        #[derive(Resource, Debug, bevy_reflect::Reflect)]
        #[reflect(bevy_ecs::reflect::ReflectResource)]
        pub struct LateArriving {
            pub value: f32,
        }

        #[derive(Component, Debug, bevy_reflect::Reflect)]
        #[reflect(bevy_ecs::reflect::ReflectComponent)]
        pub struct Health {
            pub hp: f32,
        }

        pub fn app() -> App {
            let mut app = App::new();
            app.register_type::<Score>();
            app.register_type::<LateArriving>();
            app.register_type::<Health>();
            app.insert_resource(Score { home: 1.0 });
            // Spawned in the Startup schedule, exactly like a real
            // game: the probe's ONE warm-up update must bring this
            // entity into existence for the instance-level checks.
            app.add_systems(Startup, |mut commands: Commands| {
                commands.spawn((Health { hp: 3.0 }, Transform::default()));
            });
            app
        }
    }

    fn probe_json(invariants: serde_json::Value) -> crate::scenario::Scenario {
        let json = serde_json::json!({
            "bot": { "type": "explorer", "seed": 1 },
            "duration_s": 1.0,
            "invariants": invariants,
        });
        serde_json::from_value(json).expect("parse probe scenario")
    }

    /// A typo'd resource name is a definite error: unknown to the
    /// registry, the run would raise oracle_error at frame 0. Lint
    /// front-loads it.
    #[test]
    fn probe_flags_unknown_resource_name() {
        let scenario = probe_json(serde_json::json!([
            { "name": "score_watch", "rule": "resource_check",
              "resource": "Scroe", "path": "home", "check": "gt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings
                .iter()
                .any(|f| f.to_string().contains("unknown") && f.to_string().contains("Scroe")),
            "typo'd resource name must be a finding: {findings:?}"
        );
    }

    /// A registered-but-never-inserted resource (Absent doctrine) is
    /// NEVER a finding: late arrival is legitimate gameplay.
    #[test]
    fn probe_absent_resource_is_not_a_finding() {
        let scenario = probe_json(serde_json::json!([
            { "name": "late_watch", "rule": "resource_check",
              "resource": "LateArriving", "path": "value", "check": "gt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.is_empty(),
            "Absent resource must not be a lint finding: {findings:?}"
        );
    }

    /// A bogus path on an INSERTED resource is a definite error —
    /// the instance exists, the leaf does not.
    #[test]
    fn probe_flags_bogus_path_on_present_resource() {
        let scenario = probe_json(serde_json::json!([
            { "name": "score_watch", "rule": "resource_check",
              "resource": "Score", "path": "hoem", "check": "gt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.iter().any(|f| f.to_string().contains("hoem")),
            "bogus path on present resource must be a finding: {findings:?}"
        );
    }

    /// A valid path on an inserted resource is clean — the happy
    /// path stays silent.
    #[test]
    fn probe_accepts_valid_resource_path() {
        let scenario = probe_json(serde_json::json!([
            { "name": "score_watch", "rule": "resource_check",
              "resource": "Score", "path": "home", "check": "gt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.is_empty(),
            "valid resource check must lint clean: {findings:?}"
        );
    }

    /// A typo'd selector component name is a definite error.
    #[test]
    fn probe_flags_unknown_component_name() {
        let scenario = probe_json(serde_json::json!([
            { "name": "hp_watch", "rule": "component_check",
              "target_selector": { "with_component": { "name": "Heatlh" } },
              "path": "hp", "check": "lt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings
                .iter()
                .any(|f| f.to_string().contains("unknown") && f.to_string().contains("Heatlh")),
            "typo'd component name must be a finding: {findings:?}"
        );
    }

    /// A bogus path on an EXISTING entity (spawned in Startup, alive
    /// at the warm-up frame) is a definite error; a valid path
    /// resolving through the selector component is clean. Also the
    /// Transform fallback: `translation.x` resolves on the entity's
    /// Transform even though Health has no such field.
    #[test]
    fn probe_instance_level_component_paths() {
        // Bogus leaf on the selector component, entity exists.
        let scenario = probe_json(serde_json::json!([
            { "name": "hp_watch", "rule": "component_check",
              "target_selector": { "with_component": { "name": "Health" } },
              "path": "ph", "check": "lt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.iter().any(|f| f.to_string().contains("ph")),
            "bogus path on existing entity must be a finding: {findings:?}"
        );

        // Valid leaf on the selector component.
        let scenario = probe_json(serde_json::json!([
            { "name": "hp_watch", "rule": "component_check",
              "target_selector": { "with_component": { "name": "Health" } },
              "path": "hp", "check": "lt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.is_empty(),
            "valid selector path must lint clean: {findings:?}"
        );

        // Transform fallback path: selector has no such field, the
        // entity's Transform does. eval_one's doctrine, mirrored.
        let scenario = probe_json(serde_json::json!([
            { "name": "hp_watch", "rule": "component_check",
              "target_selector": { "with_component": { "name": "Health" } },
              "path": "translation.x", "check": "lt", "value": 10.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.is_empty(),
            "Transform-fallback path must lint clean: {findings:?}"
        );
    }

    /// An inserted REFLECTED-as-component-only type named as a
    /// resource: definite data-shape error (the run would raise
    /// oracle_error at frame 0).
    #[test]
    fn probe_flags_component_named_as_resource() {
        let scenario = probe_json(serde_json::json!([
            { "name": "hp_watch", "rule": "resource_check",
              "resource": "Health", "path": "hp", "check": "gt", "value": 0.0 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings
                .iter()
                .any(|f| f.to_string().contains("not a reflected Resource")),
            "a component named as a resource must be a finding: {findings:?}"
        );
    }

    /// stale stagnant_resource driver paths (the leaf the windows
    /// budget watches) probe exactly like watched leaves — on the
    /// driver_resource, or the primary resource by default.
    #[test]
    fn probe_stagnant_driver_paths() {
        // Driver on the primary resource, valid leaf: clean.
        let scenario = probe_json(serde_json::json!([
            { "name": "stag", "rule": "stagnant_resource",
              "resource": "Score", "path": "home", "driver_path": "home", "window_s": 0.5 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.is_empty(),
            "valid stagnant_resource must lint clean: {findings:?}"
        );
        // Driver on the primary resource, BOGUS leaf: finding.
        let scenario = probe_json(serde_json::json!([
            { "name": "stag", "rule": "stagnant_resource",
              "resource": "Score", "path": "home", "driver_path": "hoem", "window_s": 0.5 }
        ]));
        let mut app = probe_game::app();
        let findings = lint_registry_probe(&mut app, &scenario);
        assert!(
            findings.iter().any(|f| f.to_string().contains("hoem")),
            "bogus driver_path on primary resource must be a finding: {findings:?}"
        );
    }
}
