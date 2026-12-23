//! Test-side battery runner: run a playtest scenario from a plain
//! `cargo test`.
//!
//! The intended game integration (feature-gated, self-dev-dependency
//! pattern — see the repo docs):
//!
//! ```toml
//! # Cargo.toml
//! [dependencies]
//! bevy_playtest = { version = "...", optional = true }
//!
//! [dev-dependencies]
//! # Self-dependency: activates OUR OWN `playtest` feature only for
//! # test builds (normal & release builds stay clean).
//! my_game = { path = ".", features = ["playtest"] }
//!
//! [features]
//! playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
//! ```
//!
//! ```rust
//! // src/main.rs
//! #[cfg(feature = "playtest")]
//! app.add_plugins(bevy_playtest::PlaytestPlugin);
//! ```
//!
//! ```rust,ignore
//! // tests/playtest.rs — the whole file:
//! # #[test]
//! fn playtest_battery() {
//!     bevy_playtest::battery::run_and_expect_clean(
//!         env!("CARGO_BIN_EXE_my_game"),
//!         bevy_playtest::battery::BUILTIN_BATTERY,
//!     );
//! }
//! ```
//!
//! `cargo test` compiles the game binary WITH the playtest feature
//! active (the self-dev-dep is what activates it), and Cargo hands
//! the test a path to that binary via `CARGO_BIN_EXE_<name>`. The
//! helper spawns it with the chosen scenario (`"battery"` = the
//! built-in zero-config battery run: explorer bot, all oracles; a path =
//! your authored scenario JSON), reads the report, and fails the
//! test with a human-readable verdict on findings — native
//! cargo-test failure output, counted by CI.
//!
//! `cargo build --release` compiles the game WITHOUT the feature: the
//! plugin lines are cfg'd out and zero playtest bytes ship.

use crate::plugin::ENV_REPORT;
use crate::plugin::ENV_SCENARIO;
use crate::state::PlaytestReport;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

/// Scenario selector for [`run`]: the built-in default battery
/// (zero-config battery run — explorer bot, all oracles, generous
/// liveness timeout). Pass a scenario file path instead to run an
/// authored scenario.
pub use crate::plugin::BATTERY_LITERAL as BUILTIN_BATTERY;

/// How long to wait for the run to finish before failing the test
/// (runs are bounded by their `duration_s`, but a hung or looping
/// game must fail the test, not hang CI forever).
/// Default per-member timeout for sweeps and explicit-config runs
/// (seconds).
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;

/// Stable sentence shared by BOTH arms of bevy_render's
/// `GPU_NOT_FOUND_ERROR_MESSAGE` (bevy_render 0.20.1,
/// src/renderer/mod.rs:159): the constant is cfg-split per platform —
/// Linux appends a linux_dependencies.md URL, other platforms stop
/// here — so only this common part is safe to match. Found in the
/// child's stderr when `initialize_renderer`'s
/// `selected_adapter.expect(...)` fires at startup: headless takeover
/// drops the window, not the renderer, so a camera-bearing game
/// panics on any host without a GPU adapter (stock CI runners).
/// Forward the two source-scan knobs into a battery child command.
/// Explicit `env_remove` when absent so a stale inherited value could
/// never leak past the parent's strip; set when present. Read by the
/// child driver (the explorer's runtime scan).
fn forward_source_scan_env(
    cmd: &mut std::process::Command,
    source_root: Option<&std::ffi::OsStr>,
    scan_disable: Option<&std::ffi::OsStr>,
) {
    for (key, value) in [
        (crate::discovery::source_scan::ENV_SOURCE_ROOT, source_root),
        (
            crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE,
            scan_disable,
        ),
    ] {
        match value {
            Some(v) => {
                if key == crate::discovery::source_scan::ENV_SOURCE_ROOT {
                    // The child is spawned with a throwaway cwd
                    // (`cmd.current_dir(&child_cwd)`), so a relative
                    // source root must be resolved against the caller's
                    // cwd HERE, before forwarding, or the child would
                    // scan a path relative to the temp dir. An empty
                    // value means deliberate disable and stays verbatim.
                    let path = std::path::Path::new(v);
                    if !v.is_empty() && path.is_relative() {
                        if let Ok(cwd) = std::env::current_dir() {
                            cmd.env(key, cwd.join(path));
                            continue;
                        }
                    }
                }
                cmd.env(key, v);
            }
            None => {
                cmd.env_remove(key);
            }
        }
    }
}

const GPU_PANIC_MARKER: &str =
    "Unable to find a GPU! Make sure you have installed required drivers!";

/// How much of the child's stderr to retain for failure diagnosis.
/// The tail (not the head) is kept: the panic that explains a death
/// is at the END of the output, after any startup log noise.
const STDERR_TAIL_BYTES: usize = 64 * 1024;

/// How long [`StderrTee::drain`] waits for the stderr tee to observe
/// EOF after the child is gone before DETACHING it (dropping the
/// receiver and letting the thread leak — the tail buffer lives
/// behind an `Arc`, so a detached tee cannot dangle). EOF normally
/// arrives within microseconds of child death; the only way it
/// does not is a GRANDCHILD inheriting the stderr pipe (launcher
/// shims, asset compilers, crash handlers — the same hazard
/// [`kill_process`] documents), which would otherwise turn the
/// watchdog's bounded timeout into a permanent join hang. If grace
/// expires while stderr is still legitimately in flight, the
/// detached snapshot loses whatever has not been copied yet: up to
/// the pipe's OS capacity (typically 64 KiB) plus one in-flight
/// chunk — a bounded evidence trade against an unbounded hang.
const TEE_EOF_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether the buffered child stderr contains bevy_render's
/// GPU-adapter panic. Lossy UTF-8 conversion is fine for substring
/// presence, and stderr frames from panics are plain ASCII here.
fn stderr_reports_gpu_panic(tail: &[u8]) -> bool {
    String::from_utf8_lossy(tail).contains(GPU_PANIC_MARKER)
}

/// Tee the child's stderr: forward every chunk LIVE (the same
/// content a child with inherited stderr would print, modulo
/// interleaving position — chunks are emitted as they arrive, so
/// ordering relative to the parent's own output can shift) while
/// retaining a bounded tail for the failure path —
/// a child that dies before writing a report gets DIAGNOSED (see
/// [`BatteryError::GpuMissing`]) instead of leaving an opaque exit
/// code. The thread exits at the child's stderr EOF, including
/// after a watchdog kill, and signals EOF over the returned channel
/// so [`StderrTee::drain`] can bound its wait (see `TEE_EOF_GRACE`).
fn tee_child_stderr(stderr: std::process::ChildStderr) -> StderrTee {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&buffer);
    let (eof_tx, eof_rx) = std::sync::mpsc::channel::<()>();
    let join = std::thread::spawn(move || {
        let mut stderr = stderr;
        let mut chunk = [0u8; 4096];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Live-forward first: visibility must not depend
                    // on the child's eventual fate.
                    let _ = std::io::stderr().write_all(&chunk[..n]);
                    // Then retain the tail (poison-tolerant lock: a
                    // panicking sibling must not lose the evidence).
                    let mut tail = sink.lock().unwrap_or_else(|p| p.into_inner());
                    tail.extend_from_slice(&chunk[..n]);
                    let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                    if excess > 0 {
                        tail.drain(..excess);
                    }
                }
            }
        }
        // Signal EOF even if nobody listens; the receiver may have
        // been dropped (drained after a timeout) — that's fine.
        let _ = eof_tx.send(());
    });
    StderrTee {
        tail: buffer,
        eof: eof_rx,
        join: Some(join),
    }
}

/// Running handle to a [`tee_child_stderr`] thread: the bounded-tail
/// buffer (behind an `Arc`, shared with the thread) plus the EOF
/// signal and join handle. DROPPING the handle detaches the thread
/// — it finishes at child-stderr EOF or, if a grandchild inherited
/// the pipe, leaks harmlessly (the `Arc` keeps the tail valid and
/// the live-forwarding already happened).
struct StderrTee {
    tail: Arc<Mutex<Vec<u8>>>,
    eof: std::sync::mpsc::Receiver<()>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl StderrTee {
    /// Wait for the tee to observe EOF — BOUNDED by `TEE_EOF_GRACE`
    /// — then return the retained tail. On grace expiry (a
    /// grandchild holds the stderr pipe open past its parent's
    /// death) the thread is DETACHED and leaked: the tail lives
    /// behind the shared `Arc`, so the returned clone is still
    /// whatever the tee managed to copy, and the run must conclude
    /// with its verdict rather than hang on `join`.
    fn drain(mut self, deadline: Option<std::time::Instant>) -> Vec<u8> {
        let wait = match deadline {
            Some(deadline) => deadline
                .saturating_duration_since(std::time::Instant::now())
                .min(TEE_EOF_GRACE),
            None => TEE_EOF_GRACE,
        };
        if self.eof.recv_timeout(wait).is_ok() {
            // EOF observed: the thread is about to return, so this
            // join is a formality (never unbounded).
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
        // Else: grace expired — drop the JoinHandle and leak the
        // thread. `Option::take` above leaves nothing to wait on.
        self.tail.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// Run one scenario against a game binary and return the parsed
/// report. `scenario` is either a path to a scenario JSON file or the
/// built-in literal [`BUILTIN_BATTERY`] (`"battery"`). The child runs
/// in its own throwaway directory with `HOME` repointed at it (see
/// [`run_with_config`] — note this blinds `~`-resolved READS to the
/// throwaway dir, a deliberate determinism gain), inherits stdout,
/// and its stderr is TEED — forwarded live (visible with
/// `cargo test -- --nocapture`, though interleaving position can
/// shift) and buffered so the failure path can diagnose the child's
/// death (see [`BatteryError::GpuMissing`]).
pub fn run(binary: &str, scenario: &str) -> Result<PlaytestReport, BatteryError> {
    run_with_config(&BatteryConfig {
        binary: binary.to_string(),
        scenario: scenario.to_string(),
        timeout_secs: DEFAULT_TIMEOUT_SECS,
        seed_override: None,
        params_override: None,
    })
}

/// Battery configuration.
///
/// NOTE: deliberately NOT `Default` — the `binary` field has no
/// sensible default (an empty path can only ever fail to spawn).
/// Construct explicitly, via [`BatteryConfig::new`] (built-in
/// battery, default timeout, honoring the scenario's seed), or the
/// per-field literals; `run`/`run_and_expect_clean` cover the common
/// paths.
#[derive(Debug, Clone)]
pub struct BatteryConfig {
    /// Path to the feature-enabled game binary
    /// (`env!("CARGO_BIN_EXE_<name>")` from a `#[test]`).
    pub binary: String,
    /// Scenario path, or [`BUILTIN_BATTERY`] for the built-in default.
    pub scenario: String,
    /// Wall-clock kill switch for a hung game (seconds).
    pub timeout_secs: u64,
    /// Override the scenario's declared seed (`scenario.bot.seed`),
    /// including the built-in battery's. `None` = honor the scenario.
    /// Travels to the child via [`crate::plugin::ENV_SEED`] and is
    /// honored AFTER scenario loading (so it composes with any
    /// duration-injected scenario VARIANT the child actually loads).
    /// It also seeds the deterministic OS randomness. Reproduce a
    /// sweep member exactly with one battery run using the same
    /// binary, scenario and `seed_override`; the by-hand
    /// `BEVY_PLAYTEST_SCENARIO=battery BEVY_PLAYTEST_SEED=<seed> cargo run --features playtest --bin <game>`
    /// approximates it without the deterministic OS randomness.
    pub seed_override: Option<u64>,
    /// External parameter layer for parameterized scenarios:
    /// preset/params serialized to
    /// [`crate::params::ENV_PARAMS`] in the child, topping the
    /// scenario document's own declarations per key. `None` =
    /// honor the document. Mirrors `seed_override`'s layering
    /// doctrine: applied by the takeover AFTER scenario loading,
    /// so it composes with any scenario the child actually loads —
    /// and stamped on the report via `effective_params`, so a
    /// parameterized sweep member is reproducible from its own
    /// report without the parent's invocation.
    pub params_override: Option<crate::params::ScenarioOverrides>,
}

/// Parent-side env knob for the free walkthrough:
/// `BEVY_PLAYTEST_EXPLORE_CAPTURES=8 cargo test --features playtest`
/// turns on up to 8 explore auto-captures for the battery run. Read
/// by the battery PARENT only (like [`crate::summary::ENV_SUMMARY`]);
/// it travels to the child as a `battery_explore_captures` param
/// inside the existing [`crate::params::ENV_PARAMS`] payload, so the
/// child's strict env contract gains no new variable. A non-integer
/// or out-of-range value fails the run as a config error — a typo'd
/// knob believed to have run is the worst repro failure mode there
/// is (the seed contract's rationale, same shape).
pub const ENV_EXPLORE_CAPTURES: &str = "BEVY_PLAYTEST_EXPLORE_CAPTURES";

impl BatteryConfig {
    /// Config for a default battery run against `binary`: the
    /// built-in battery scenario ([`BUILTIN_BATTERY`]), the standard
    /// [`DEFAULT_TIMEOUT_SECS`] kill switch, and no seed override
    /// (the scenario's declared seed is honored). An associated
    /// function, deliberately NOT a `Default` impl — `binary` has
    /// no sensible default, so the type stays
    /// explicit-construction-only while the common path gets
    /// convenient.
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            scenario: BUILTIN_BATTERY.to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            seed_override: None,
            params_override: None,
        }
    }
}

/// Battery failure modes that are NOT game findings (infrastructure
/// problems — the game crashed before reporting, timed out, etc.).
/// Game findings surface through the report instead.
///
/// `#[non_exhaustive]`: new failure modes arrive as the harness grows
/// (e.g. `GpuMissing`), and downstream match arms must not break —
/// a caller matching exhaustively today should already carry a
/// catch-all, but this makes that a guarantee instead of a hope.
/// Note the interaction on 0.x: adding `#[non_exhaustive]` to an
/// existing enum is itself breaking (hence it ships with the other
/// breaking changes in the same release).
#[derive(Debug)]
#[non_exhaustive]
pub enum BatteryError {
    /// Spawning the game binary failed.
    Spawn(String),
    /// The game did not finish within the timeout (soft-lock/loop).
    Timeout { timeout_secs: u64 },
    /// The configured timeout cannot be represented as a deadline on this
    /// platform (so the watchdog cannot be armed safely).
    InvalidTimeout { timeout_secs: u64 },
    /// No report was written but the child exited cleanly (exit 0):
    /// distinct from a crash.
    NoReport { exit_code: Option<i32> },
    /// The child died (nonzero exit or signal) before writing a report.
    Crashed {
        exit_code: Option<i32>,
        signal: Option<i32>,
    },
    /// No report was written AND the buffered child stderr matches
    /// bevy_render's GPU-adapter panic (`initialize_renderer`'s
    /// `GPU_NOT_FOUND_ERROR_MESSAGE`). Headless≠GPU-less:
    /// `RenderPlugin` still initializes a real `wgpu` device, so a
    /// camera-bearing game panics at startup on hosts without a GPU
    /// adapter (stock CI runners). Named failure + remediation, not
    /// a mystery crash.
    GpuMissing { exit_code: Option<i32> },
    /// A report was written but could not be parsed.
    ReportParse(String),
    /// The child was REJECTED at config load (exit 3 + the rejection
    /// skeleton report): the game never ran, so there is no verdict
    /// to return. The skeleton's reason is carried for the caller —
    /// strictly more diagnosable than the pre-skeleton `NoReport`
    /// (the battery reads the exact rejection from the artifact
    /// instead of inferring from a missing file). Introduced with
    /// the takeover's rejection-skeleton slice (roundtable v0.25,
    /// B3): `Ok(report)` must always mean "the game ran".
    ConfigRejected {
        reason: String,
        exit_code: Option<i32>,
    },
    /// The child wrote a parseable report whose status does not match
    /// how the process terminated: an exit code other than the one its
    /// `PlaytestStatus` mandates (including exit 3 paired with a
    /// non-`ConfigRejected` status), or a fatal signal/abort after the
    /// report was written. The parsed report is retained as evidence
    /// (accessible through [`BatteryError::report`]) and the run is
    /// never accepted as clean.
    ReportExitMismatch {
        expected_exit_code: i32,
        exit_code: Option<i32>,
        signal: Option<i32>,
        report: Box<PlaytestReport>,
    },
    /// The seed sweep failed on infrastructure (a member run that
    /// errored before producing a report), not on a game finding.
    Sweep(String),
}

impl std::fmt::Display for BatteryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "failed to spawn game binary: {e}"),
            Self::Timeout { timeout_secs } => {
                write!(f, "run timed out after {timeout_secs}s (hung game?)")
            }
            Self::InvalidTimeout { timeout_secs } => write!(
                f,
                "battery timeout_secs {timeout_secs} is not representable as a deadline \
                 on this platform — refusing to run without a watchdog"
            ),
            Self::NoReport { exit_code } => write!(
                f,
                "game exited cleanly ({exit_code:?}) without writing a playtest \
                 report — the takeover never ran. Its stdout/stderr are captured \
                 by the failing test output (use --test-threads=1 if interleaving \
                 hides them)."
            ),
            Self::Crashed { exit_code, signal } => write!(
                f,
                "game crashed (exit code {exit_code:?}, signal {signal:?}) without \
                 writing a playtest report — it likely died before the takeover \
                 took over. Its stdout/stderr are captured by the failing test \
                 output (use --test-threads=1 if interleaving hides them)."
            ),
            Self::GpuMissing { exit_code } => write!(
                f,
                "game exited ({exit_code:?}) without writing a playtest report \
                 because it could not find a GPU adapter: headless takeover drops \
                 the window, not the renderer — RenderPlugin still initializes a \
                 real wgpu device, which needs a GPU adapter even without a \
                 display. Fix the CI HOST (not the game): install a software \
                 Vulkan adapter — on Debian/Ubuntu, `sudo apt-get install -y \
                 mesa-vulkan-drivers` (lavapipe); see \
                 docs/how-to/headless-ci-gpu.md in the bevy_playtest repo for \
                 the full recipe."
            ),
            Self::ReportParse(e) => write!(f, "playtest report is not valid JSON: {e}"),
            Self::ConfigRejected { reason, exit_code } => {
                write!(
                    f,
                    "the game was rejected at config load (exit {exit_code:?}) \
                     and never ran: {reason}"
                )
            }
            Self::ReportExitMismatch {
                expected_exit_code,
                exit_code,
                signal,
                report,
            } => write!(
                f,
                "game wrote a {} report (which requires exit code \
                 {expected_exit_code}) but terminated inconsistently \
                 (exit code {exit_code:?}, signal {signal:?}) — the report \
                 is retained as evidence and the run is not accepted",
                report.status
            ),
            Self::Sweep(e) => {
                write!(f, "seed sweep infrastructure failure: {e}")
            }
        }
    }
}

impl BatteryError {
    /// The parsed child report retained as evidence for an inconsistent
    /// exit-status/report-status outcome, when one was available.
    pub fn report(&self) -> Option<&PlaytestReport> {
        match self {
            Self::ReportExitMismatch { report, .. } => Some(report),
            _ => None,
        }
    }
}

impl std::error::Error for BatteryError {}

/// Enforce the child exit-status / report-status consistency matrix.
///
/// A normal exit whose code equals the report's status exit code is the
/// only accepted outcome (with `ConfigRejected` mapped to the distinct
/// infrastructure error carrying the artifact's reason). A fatal signal
/// or any other exit code after a report was written is an
/// infrastructure failure that retains the parsed report as evidence.
fn reconcile_report_exit_status(
    report: PlaytestReport,
    exit_code: Option<i32>,
    signal: Option<i32>,
) -> Result<PlaytestReport, BatteryError> {
    if report.status.is_config_rejected() {
        if signal.is_none() && exit_code == Some(crate::plugin::exit_code::CONFIG_REJECTED) {
            let reason = match &report.status {
                crate::enums::PlaytestStatus::ConfigRejected { errors } => errors
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "unknown config rejection".to_string()),
                _ => report
                    .error
                    .clone()
                    .unwrap_or_else(|| "unknown config rejection".to_string()),
            };
            return Err(BatteryError::ConfigRejected { reason, exit_code });
        }
        return Err(BatteryError::ReportExitMismatch {
            expected_exit_code: crate::plugin::exit_code::CONFIG_REJECTED,
            exit_code,
            signal,
            report: Box::new(report),
        });
    }
    let expected_exit_code = report.status.exit_code();
    if signal.is_none() && exit_code == Some(expected_exit_code) {
        Ok(report)
    } else {
        Err(BatteryError::ReportExitMismatch {
            expected_exit_code,
            exit_code,
            signal,
            report: Box::new(report),
        })
    }
}

/// A unique per-run temp-directory path (not yet created).
///
/// Uniqueness = pid + nanosecond timestamp + a process-local monotonic
/// counter. The pid only separates *processes* and the clock is coarse
/// — two battery runs started by the same test binary (parallel
/// `#[test]`s) share the pid and can land within one clock tick, which
/// without the counter would hand them ONE shared directory: one
/// run's cleanup guard deletes it out from under the other's
/// still-running child, so the child cannot write its report.
fn battery_temp_dir() -> std::path::PathBuf {
    battery_temp_dir_at(std::time::SystemTime::now())
}
/// [`battery_temp_dir`] with an injectable clock, so tests can pin the
/// same-tick collision the counter exists to close.
fn battery_temp_dir_at(now: std::time::SystemTime) -> std::path::PathBuf {
    static RUN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = RUN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "bevy_playtest_battery_{}_{}_{}",
        std::process::id(),
        now.duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        seq,
    ))
}

/// A durable per-run directory for the rerun workspace. Unlike the
/// throwaway run directory, this survives parent cleanup because the
/// printed rerun command points at it.
fn unique_rerun_dir() -> std::path::PathBuf {
    static RERUN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = RERUN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    cwd.join(crate::summary::ARTIFACT_DIR).join(format!(
        "rerun-{}-{}-{}",
        std::process::id(),
        nanos,
        seq
    ))
}

fn resolve_source_root(value: &std::ffi::OsStr) -> std::ffi::OsString {
    let path = std::path::Path::new(value);
    if !value.is_empty() && path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            return cwd.join(path).into_os_string();
        }
    }
    value.to_os_string()
}

fn absolute_path(path: &std::path::Path) -> std::path::PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join(path)
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

struct RerunEnv<'a> {
    seed_override: Option<u64>,
    params_payload: Option<&'a str>,
    source_root: Option<&'a std::ffi::OsStr>,
    source_scan_disable: Option<&'a std::ffi::OsStr>,
    detrng: Option<&'a (std::ffi::OsString, u64)>,
}

#[allow(clippy::too_many_arguments)]
fn build_rerun_command(
    binary: &str,
    scenario_arg: &str,
    report_path: &std::path::Path,
    rerun_dir: &std::path::Path,
    rerun_cwd: &std::path::Path,
    data_dir: &std::path::Path,
    config_dir: &std::path::Path,
    cache_dir: &std::path::Path,
    env: &RerunEnv<'_>,
) -> String {
    let scenario =
        if scenario_arg == BUILTIN_BATTERY || scenario_arg == crate::plugin::SMOKE_LITERAL {
            scenario_arg.to_string()
        } else {
            absolute_path(std::path::Path::new(scenario_arg))
                .to_string_lossy()
                .into_owned()
        };
    let binary_path = absolute_path(std::path::Path::new(binary));
    let rerun_cwd_text = rerun_cwd.to_string_lossy();
    let mut command = format!("cd {} &&", shell_quote(&rerun_cwd_text));
    let mut push_env = |key: &str, value: &str| {
        command.push_str(&format!(" {key}={}", shell_quote(value)));
    };
    push_env("HOME", &rerun_cwd_text);
    push_env("XDG_DATA_HOME", &data_dir.to_string_lossy());
    push_env("XDG_CONFIG_HOME", &config_dir.to_string_lossy());
    push_env("XDG_CACHE_HOME", &cache_dir.to_string_lossy());
    push_env(ENV_SCENARIO, &scenario);
    push_env(ENV_REPORT, &report_path.to_string_lossy());
    if let Some(seed) = env.seed_override {
        push_env(crate::plugin::ENV_SEED, &seed.to_string());
    }
    if let Some(payload) = env.params_payload {
        push_env(crate::params::ENV_PARAMS, payload);
    }
    if let Some(root) = env.source_root {
        push_env(
            crate::discovery::source_scan::ENV_SOURCE_ROOT,
            &root.to_string_lossy(),
        );
    }
    if let Some(disable) = env.source_scan_disable {
        push_env(
            crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE,
            &disable.to_string_lossy(),
        );
    }
    if let Some((preload, seed)) = env.detrng {
        push_env("LD_PRELOAD", &preload.to_string_lossy());
        push_env(crate::plugin::ENV_DETRNG_SEED, &seed.to_string());
        push_env(
            crate::plugin::ENV_DETRNG_MARKER,
            &rerun_dir.join("detrng.marker").to_string_lossy(),
        );
    }
    command.push_str(&format!(" {}", shell_quote(&binary_path.to_string_lossy())));
    command
}

/// Run with explicit config. Returns the parsed report on any
/// completed run — INCLUDING failing ones (findings are the report's
/// content, not an infrastructure error). Inspect `report.status` /
/// `report.violations`, or use [`run_and_expect_clean`].
pub fn run_with_config(config: &BatteryConfig) -> Result<PlaytestReport, BatteryError> {
    run_with_duration(config, None)
}

/// [`run_with_config`] with the run's duration replaced (seconds of
/// game time), for the evaluation's fixed frame budget. `None`
/// changes nothing.
/// Resolve the effective external-parameter layer for a run:
/// the caller's `params_override`, merged with the explore-captures
/// env knob ([`ENV_EXPLORE_CAPTURES`]) expressed as a
/// `battery_explore_captures` param. The knob travels to the child
/// INSIDE the existing [`crate::params::ENV_PARAMS`] payload, so the
/// child's strict env contract is untouched. `None` when the run
/// carries no parameterization at all (byte-identical child
/// invocation).
fn effective_overrides(
    config: &BatteryConfig,
    scenario_arg: &str,
) -> Result<Option<crate::params::ScenarioOverrides>, String> {
    let from_env = match std::env::var_os(ENV_EXPLORE_CAPTURES) {
        None => None,
        Some(raw) => {
            let text = raw.to_string_lossy();
            match text.parse::<usize>() {
                Ok(n) if (1..=512).contains(&n) => Some(n),
                _ => {
                    return Err(format!(
                        "{ENV_EXPLORE_CAPTURES} must be an integer in 1..=512, \
                         got '{text}' — a typo'd knob believed to have run is \
                         the worst repro failure mode there is"
                    ))
                }
            }
        }
    };
    // Route by the EFFECTIVE scenario (r1 NIT 5 fold): the knob's
    // child-side landing zone (`battery_explore_captures` inside
    // ENV_PARAMS) is honored ONLY on the builtin battery literal
    // path. On any OTHER path — a file scenario, INCLUDING the
    // duration-variant battery (the literal is materialized to a
    // variant file the child loads as a plain document) — the key
    // substitutes nowhere: silently forwarding it there would be
    // the believed-it-ran failure mode (an External-source key
    // stamped into effective_params for something the run never
    // used). Loud config error instead — the strict env contract's
    // shape.
    if let Some(n) = from_env {
        if scenario_arg != BUILTIN_BATTERY {
            return Err(format!(
                "explore_captures ({n}) is set via {ENV_EXPLORE_CAPTURES} but \
                 the scenario is not the builtin battery literal \
                 ('{scenario_arg}') — the knob only applies to the built-in \
                 battery; drop the knob or change the scenario, and note a \
                 duration-specified battery run materializes a variant file \
                 the knob cannot target"
            ));
        }
    }
    Ok(match from_env {
        None => config.params_override.clone(),
        Some(n) => {
            let mut merged = config.params_override.clone().unwrap_or_default();
            // Collision disclosure: an explicitly coded
            // `battery_explore_captures` inside `params_override`
            // and the env knob are TWO owners for one key. A
            // collision is a CONFIG ERROR: the operator gets to
            // resolve it, not discover the loser after the run.
            if merged.params.contains_key("battery_explore_captures") {
                return Err(format!(
                    "battery_explore_captures is set both via \
                     {ENV_EXPLORE_CAPTURES} and in params_override — the two \
                     compete for the same key; remove one of them"
                ));
            }
            merged
                .params
                .insert("battery_explore_captures".to_string(), serde_json::json!(n));
            Some(merged)
        }
    })
}

pub(crate) fn run_with_duration(
    config: &BatteryConfig,
    duration_s: Option<f32>,
) -> Result<PlaytestReport, BatteryError> {
    // Remove legacy fixed-path artifacts from earlier versions so a
    // stale PASS summary/report can never masquerade as this run's
    // outcome (including early failures and summary opt-out).
    cleanup_legacy_fixed_artifacts();
    // Unique temp dir (see `battery_temp_dir`): one throwaway root per
    // run, shared by the report, child cwd and any `./`-relative child
    // writes.
    let dir = battery_temp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| BatteryError::Spawn(e.to_string()))?;
    // RAII cleanup: EVERY return path (spawn error, timeout, missing
    // report, bad JSON) removes the temp dir — a failing test in CI
    // must not leak one directory per attempt onto the runner.
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _guard = TempDirGuard(dir.clone());
    let report_path = dir.join("report.json");
    // Child cwd/HOME isolation (same treatment as the probe pool's
    // `execute_job` — see #74): the child used to inherit the
    // parent's working directory, so a game writing anything
    // `./`-relative (auto-saves, config, logs) scribbled into
    // wherever `cargo test` happened to run — the repo tree in CI.
    // Run the child in its own throwaway subdirectory and repoint
    // HOME at it: `./`-relative writes land there, and config caches
    // resolved through $HOME belong to the throwaway run, not to the
    // developer's real profile. `report_path` is ABSOLUTE
    // (workspace-rooted), so the parent keeps reading exactly what
    // it staged regardless of the child's cwd.
    //
    // The HOME repoint has a READ-side consequence too (a
    // deliberate determinism win, shared with the pool): a game
    // reading `~/.config/...` no longer sees the developer's
    // profile — those reads now resolve against the throwaway
    // dir and come up empty, exactly as they would on a fresh
    // CI machine. (Windows note: only HOME is repointed, not
    // USERPROFILE — the `directories`-style crates' degradations
    // there are weaker than on Unix.)
    //
    // Reads still resolve: the throwaway dir mirrors the original
    // cwd as real directories containing symlinks to existing files
    // (created BEFORE the child starts). A game reading
    // `./assets/...` with raw `fs` calls (not the asset server —
    // real games do this; the thetawave fixture's background
    // picker is the shipped proof) resolves through those file
    // symlinks to the original tree, exactly as it did before
    // isolation. Because directories are real, new `./`-relative
    // paths anywhere in the tree (auto-saves, logs, caches, new
    // nested files under `saves/`, `assets/`, `config/`) stay in
    // the throwaway dir and the RAII guard removes them.
    // Overwriting an existing file still writes through to the
    // real tree; mutable per-user state belongs in `$HOME` or the
    // fresh XDG dirs below. This is write isolation for new paths,
    // not general filesystem sandboxing.
    //
    // Asset SERVER loading is doubly unaffected: bevy resolves its
    // default asset root from `BEVY_ASSET_ROOT` / `CARGO_MANIFEST_DIR`
    // (inherited env) or the executable's directory — never the
    // process cwd (bevy_asset::io::file::get_base_path).
    //
    // Platform note: symlinks need no privileges on Unix; Windows
    // may require developer mode for unprivileged symlink creation
    // — if population fails there the run degrades to a plain
    // throwaway cwd (reads fall back to creating their own files),
    // never to a spawn failure.
    let child_cwd = dir.join("child_cwd");
    std::fs::create_dir_all(&child_cwd)
        .map_err(|e| BatteryError::Spawn(format!("cannot create battery child cwd: {e}")))?;
    populate_read_tree(
        &std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        &child_cwd,
    );
    // A fresh save directory for per-user data/config/cache lookups (XDG),
    // separate from the read-through cwd mirror so a game using its
    // platform save location cannot write through a symlink into the host.
    let child_data_dir = dir.join("save").join("data");
    let child_config_dir = dir.join("save").join("config");
    let child_cache_dir = dir.join("save").join("cache");
    for save_dir in [&child_data_dir, &child_config_dir, &child_cache_dir] {
        std::fs::create_dir_all(save_dir)
            .map_err(|e| BatteryError::Spawn(format!("cannot create battery save dir: {e}")))?;
    }

    // Durable rerun workspace: the child prints a rerun command in its
    // outcome block, and that command must still work after the
    // throwaway run directory above is removed. The workspace carries
    // the same isolated cwd/HOME/XDG arrangement as the live child,
    // plus a resolved duration variant when one is materialized.
    let rerun_dir = unique_rerun_dir();
    struct RerunDirGuard {
        path: std::path::PathBuf,
        keep: bool,
    }
    impl Drop for RerunDirGuard {
        fn drop(&mut self) {
            if !self.keep {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }
    let mut rerun_guard = RerunDirGuard {
        path: rerun_dir.clone(),
        keep: false,
    };
    let rerun_cwd = rerun_dir.join("child_cwd");
    std::fs::create_dir_all(&rerun_cwd)
        .map_err(|e| BatteryError::Spawn(format!("cannot create rerun child cwd: {e}")))?;
    populate_read_tree(
        &std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        &rerun_cwd,
    );
    let rerun_data_dir = rerun_dir.join("save").join("data");
    let rerun_config_dir = rerun_dir.join("save").join("config");
    let rerun_cache_dir = rerun_dir.join("save").join("cache");
    for save_dir in [&rerun_data_dir, &rerun_config_dir, &rerun_cache_dir] {
        std::fs::create_dir_all(save_dir)
            .map_err(|e| BatteryError::Spawn(format!("cannot create rerun save dir: {e}")))?;
    }
    let rerun_report_path = rerun_dir.join("report.json");

    let mut scenario_arg = config.scenario.clone();

    // The duration applies LAST, on top of the scenario chosen above,
    // via a durable variant file so the printed rerun remains runnable
    // after cleanup.
    if let Some(duration_s) = duration_s {
        let mut scenario = if scenario_arg == BUILTIN_BATTERY {
            crate::plugin::battery_scenario()
                .map_err(|e| BatteryError::Spawn(format!("battery scenario: {e}")))?
        } else {
            let text = std::fs::read_to_string(&scenario_arg)
                .map_err(|e| BatteryError::Spawn(format!("read scenario {scenario_arg}: {e}")))?;
            serde_json::from_str(&text)
                .map_err(|e| BatteryError::Spawn(format!("parse scenario {scenario_arg}: {e}")))?
        };
        scenario.duration_s = duration_s;
        if duration_s.is_finite() && duration_s > 0.0 {
            scenario.liveness.timeout_s = scenario.liveness.timeout_s.min(duration_s);
        }
        let path = rerun_dir.join("scenario.json");
        let json = serde_json::to_string_pretty(&scenario)
            .map_err(|e| BatteryError::Spawn(format!("serialize scenario variant: {e}")))?;
        std::fs::write(&path, json)
            .map_err(|e| BatteryError::Spawn(format!("write scenario variant: {e}")))?;
        scenario_arg = path.to_string_lossy().into_owned();
    }

    let mut cmd = std::process::Command::new(&config.binary);
    // Isolate the run from the developer's shell FIRST. The takeover
    // REJECTS unknown BEVY_PLAYTEST_* variables (strict env contract),
    // so strip every playtest-related variable wholesale. Everything
    // the child is allowed to see is set AFTER the strip: the
    // scenario/report pair, the optional seed/params overrides, the
    // forwarded source-scan knobs, and the deterministic-randomness
    // seed.
    for (key, _) in std::env::vars_os() {
        if let Some(k) = key.to_str() {
            if k.starts_with("BEVY_PLAYTEST") {
                cmd.env_remove(k);
            }
        }
    }
    cmd.env(ENV_SCENARIO, &scenario_arg)
        .env(ENV_REPORT, &report_path);
    // Source-scan knobs are read by the CHILD driver (the explorer's
    // `code` evidence tier scans at runtime), so forward them
    // explicitly when the parent environment sets them. Unset stays
    // unset: the child falls back to CARGO_MANIFEST_DIR (or no scan).
    let source_root = std::env::var_os(crate::discovery::source_scan::ENV_SOURCE_ROOT)
        .map(|value| resolve_source_root(&value));
    let source_scan_disable =
        std::env::var_os(crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE);
    forward_source_scan_env(
        &mut cmd,
        source_root.as_deref(),
        source_scan_disable.as_deref(),
    );
    // Seed override (seed sweeps + manual repro of a single member):
    // honored by the takeover AFTER scenario loading, so it composes
    // with injected/duration scenario variants.
    if let Some(seed) = config.seed_override {
        cmd.env(crate::plugin::ENV_SEED, seed.to_string());
    }
    // External parameter layer (#13): preset/params as one strict
    // JSON payload. Same layering doctrine as the
    // seed override — consumed by the takeover after scenario
    // loading, disclosed on the report via effective_params.
    // Serialization of a fully-deserialized overrides struct
    // cannot fail in practice (no unbounded recursion in a
    // shallow bundle); if it ever does, the run fails loud as an
    // infra error rather than silently dropping the layer.
    let overrides = effective_overrides(config, &scenario_arg).map_err(|reason| {
        BatteryError::ConfigRejected {
            reason,
            exit_code: None,
        }
    })?;
    let mut params_payload: Option<String> = None;
    if let Some(overrides) = overrides {
        match serde_json::to_string(&overrides) {
            Ok(payload) => {
                cmd.env(crate::params::ENV_PARAMS, &payload);
                params_payload = Some(payload);
            }
            Err(err) => {
                return Err(BatteryError::Sweep(format!(
                    "cannot serialize params_override: {err}"
                )))
            }
        }
    }

    // Deterministic OS randomness (Linux): preload the shim so the
    // game's `getrandom()` (rand::rng(), the getrandom crate, ahash)
    // returns a stream seeded from the scenario seed. Decided here,
    // stamped on the report after the run.
    // Same precedence as the bot's seed in the child: `seed_override`
    // (applied by the takeover after scenario loading) wins over the
    // scenario's seed, so every member of a seed sweep gets its own OS
    // randomness too.
    let effective = effective_seeds(config);
    let detrng_marker = dir.join("detrng.marker");
    let mut rerun_detrng: Option<(std::ffi::OsString, u64)> = None;
    let mut randomness = match detrng_decision(&scenario_arg, effective.first().copied()) {
        Ok((so, seed)) => {
            // APPENDED to an inherited LD_PRELOAD: some preloads (e.g.
            // sanitizer runtimes) must come first, and interposition still
            // works from a later position unless an earlier entry also
            // defines getrandom.
            let preload = match std::env::var_os("LD_PRELOAD") {
                Some(existing) if !existing.is_empty() => {
                    let mut v = existing;
                    v.push(":");
                    v.push(so);
                    v
                }
                _ => std::ffi::OsString::from(so),
            };
            cmd.env("LD_PRELOAD", &preload)
                .env(crate::plugin::ENV_DETRNG_SEED, seed.to_string())
                .env(crate::plugin::ENV_DETRNG_MARKER, &detrng_marker);
            rerun_detrng = Some((preload, seed));
            format!("intercepted getrandom() (LD_PRELOAD), seed {seed}")
        }
        Err(reason) => format!("not intercepted: {reason}"),
    };

    // cwd/HOME isolation (see the comment at `child_cwd` above) +
    // the stderr tee: stdout still inherited, stderr PIPED so the
    // tee thread can forward it live and buffer a copy for the
    // failure path (see `tee_child_stderr`).
    cmd.current_dir(&child_cwd)
        .env("HOME", &child_cwd)
        .env("XDG_DATA_HOME", &child_data_dir)
        .env("XDG_CONFIG_HOME", &child_config_dir)
        .env("XDG_CACHE_HOME", &child_cache_dir);
    let rerun_command = build_rerun_command(
        &config.binary,
        &scenario_arg,
        &rerun_report_path,
        &rerun_dir,
        &rerun_cwd,
        &rerun_data_dir,
        &rerun_config_dir,
        &rerun_cache_dir,
        &RerunEnv {
            seed_override: config.seed_override,
            params_payload: params_payload.as_deref(),
            source_root: source_root.as_deref(),
            source_scan_disable: source_scan_disable.as_deref(),
            detrng: rerun_detrng.as_ref(),
        },
    );
    cmd.env(crate::plugin::ENV_RERUN_COMMAND, &rerun_command);
    cmd.stdout(std::process::Stdio::inherit());
    cmd.stderr(std::process::Stdio::piped());
    // Put the child in its own process group on Unix so the watchdog can
    // kill the whole tree (grandchildren included), not just the root pid.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(config.timeout_secs))
        .ok_or(BatteryError::InvalidTimeout {
            timeout_secs: config.timeout_secs,
        })?;

    let mut child = cmd
        .spawn()
        .map_err(|e| BatteryError::Spawn(format!("{}: {e}", config.binary)))?;

    let stderr_handle = child.stderr.take();
    // Any EARLY return below (spawn-adjacent io failures surfaced by
    // `?`) DROPS this handle, which DETACHES the tee thread mid-copy
    // — deliberate and safe: the tail lives behind an `Arc` and the
    // live-forwarding already happened (see `StderrTee`'s docs).
    let stderr_tee = stderr_handle.map(tee_child_stderr);

    // Wall-clock watchdog: the run is deterministic and bounded by its
    // duration_s, but a game that blocks forever must fail the test,
    // not CI. One parent-owned representable deadline covers the child and
    // the bounded stderr drain below (overflow was rejected above).
    let status = loop {
        let Some(status) = child
            .try_wait()
            .map_err(|e| BatteryError::Spawn(e.to_string()))?
        else {
            if std::time::Instant::now() > deadline {
                kill_process(&mut child);
                // Deliberately NO tee drain here: the tail is
                // unused on the timeout path (this early return
                // discards it — see the comment at `break status`
                // for why the normal path DOES drain), and waiting
                // the grace window would stall the verdict by up
                // to `TEE_EOF_GRACE` on a pipe a grandchild may
                // hold forever. Dropping the tee DETACHES the
                // thread: harmless (tail behind an `Arc`); the
                // verdict stays within the watchdog's budget
                // rather than paying any grace on top of it.
                // (The regression test pins this only as "well
                // under ten seconds" — the real guarantee is
                // budget + poll quantum, but a drain-reinstating
                // regression with an UNBOUNDED grace is caught:
                // it blows the test's bound.)
                drop(stderr_tee);
                return Err(BatteryError::Timeout {
                    timeout_secs: config.timeout_secs,
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        };
        break status;
    };
    // Child reaped: kill any leftover process-group members (stalled
    // grandchildren) before draining, so they cannot hold the stderr pipe
    // for the grace window or outlive the run.
    #[cfg(unix)]
    kill_process_group(child.id());
    // Child reaped: the tail drives the no-report diagnosis below,
    // so here the tee IS drained — BOUNDED by the remaining parent
    // deadline and `TEE_EOF_GRACE` (a grandchild could still hold the
    // pipe's write end). On expiry the tee thread is leaked deliberately:
    // the tail it copied so far is still returned. (The timeout path above
    // drops the tee WITHOUT draining — its verdict does not need the tail.)
    let stderr_tail = stderr_tee.map(|tee| tee.drain(Some(deadline)));

    // GPU-panic diagnosis: a no-report death whose stderr matches
    // bevy_render's adapter panic gets a NAMED failure with
    // remediation guidance; any other death keeps the generic
    // NoReport (clean exit) / Crashed (nonzero or signal) message —
    // detection must never mask other failures.
    let bytes = std::fs::read(&report_path).map_err(|_| {
        if stderr_tail.as_deref().is_some_and(stderr_reports_gpu_panic) {
            BatteryError::GpuMissing {
                exit_code: status.code(),
            }
        } else {
            let exit_code = status.code();
            #[cfg(unix)]
            let signal = {
                use std::os::unix::process::ExitStatusExt;
                status.signal()
            };
            #[cfg(not(unix))]
            let signal = None;
            if exit_code == Some(0) && signal.is_none() {
                BatteryError::NoReport { exit_code }
            } else {
                BatteryError::Crashed { exit_code, signal }
            }
        }
    })?;
    rerun_guard.keep = true;
    let report: PlaytestReport =
        serde_json::from_slice(&bytes).map_err(|e| BatteryError::ReportParse(e.to_string()))?;
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal = None;
    let mut report = reconcile_report_exit_status(report, status.code(), signal)?;

    // Shim proof: a preloaded shim that was never called (no marker
    // file) did not intercept anything; do not stamp "intercepted".
    if randomness.starts_with("intercepted ") && !detrng_marker.is_file() {
        randomness = "not intercepted: shim loaded but getrandom() was never called".to_string();
    }
    // Randomness decision: stamped on every battery report.
    report.randomness = Some(randomness);
    // Source-scan honesty fields: stamped only when the scan-hit
    // arm REPLACED the WASD/arrows default (the fallback arm runs the
    // unchanged default and leaves both fields None).
    // Human summary (opt-in, parent-side only): AFTER every stamp so
    // the printed block tells the same story the written report does.
    // Printed by the parent — the child's env contract stays
    // untouched, and with the env unset battery output is
    // byte-identical to today. Every caller funnels through here
    // (`run`, `run_and_expect_*`, sweep members, evaluation), so one
    // hook covers the family uniformly. The literal printed is the
    // scenario string the CALLER passed ("battery", a path) plus the
    // caller's seed OVERRIDE (sweep members always set one), so a
    // per-member block in a seed sweep is attributable and its
    // reproduce hint is self-contained. `emit` returning `None`
    // when unset is the byte-identical contract, pinnable by tests.
    report.effective_seeds = effective;
    if crate::summary::requested() {
        let seeds = report.effective_seeds.clone();
        write_run_artifacts(&mut report, &config.scenario, &seeds);
    }
    Ok(report)
}

/// Effective bot seed(s) for the summary verdict line, following the
/// child's documented precedence: `seed_override` (ENV_SEED) >
/// scenario/builtin declared bot seed(s).
fn effective_seeds(config: &BatteryConfig) -> Vec<u64> {
    let default_overrides = crate::params::ScenarioOverrides::default();
    let external = config
        .params_override
        .as_ref()
        .unwrap_or(&default_overrides);
    let scenario = if config.scenario == BUILTIN_BATTERY {
        crate::plugin::battery_scenario().ok()
    } else if config.scenario == crate::plugin::SMOKE_LITERAL {
        crate::plugin::smoke_scenario().ok()
    } else {
        std::fs::read_to_string(&config.scenario)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|doc| crate::params::scenario_from_document(doc, external).ok())
            .map(|(scenario, _)| scenario)
    };
    let mut seeds: Vec<u64> = scenario
        .as_ref()
        .map(|scenario| {
            if !scenario.bots.is_empty() {
                scenario.bots.iter().map(|bot| bot.seed).collect()
            } else {
                scenario.bot.iter().map(|bot| bot.seed).collect()
            }
        })
        .unwrap_or_default();
    if let Some(seed) = config.seed_override {
        if seeds.is_empty() {
            seeds.push(seed);
        } else {
            seeds.fill(seed);
        }
    }
    seeds
}

/// Remove fixed-path artifacts left by older bevy_playtest versions.
fn cleanup_legacy_fixed_artifacts() {
    let dir = std::path::Path::new(crate::summary::ARTIFACT_DIR);
    let _ = std::fs::remove_file(dir.join("summary.md"));
    let _ = std::fs::remove_file(dir.join("report.json"));
}

/// Allocate a unique per-run artifact directory and return
/// `(summary_path, report_path)`.
fn unique_artifact_paths() -> (std::path::PathBuf, std::path::PathBuf) {
    static ARTIFACT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = ARTIFACT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::path::Path::new(crate::summary::ARTIFACT_DIR).join(format!(
        "run-{}-{}-{}",
        std::process::id(),
        nanos,
        seq
    ));
    (dir.join("summary.md"), dir.join("report.json"))
}

/// Write bytes atomically via a temp file in the same directory + rename.
fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), seq));
    std::fs::write(&tmp, bytes)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Persist one run's report JSON and summary atomically under its own
/// unique directory, then print the short summary-path line. The
/// summary's verdict line points at the report path only after that
/// report write succeeded.
fn write_run_artifacts(report: &mut PlaytestReport, scenario: &str, seeds: &[u64]) {
    report.effective_seeds = seeds.to_vec();
    let (summary_path, report_path) = unique_artifact_paths();
    let report_path_text = report_path.display().to_string();
    report.battery_report_path = Some(report_path_text.clone());
    let report_bytes = match serde_json::to_vec_pretty(&*report) {
        Ok(bytes) => bytes,
        Err(err) => {
            eprintln!("bevy_playtest: could not serialize report JSON: {err}");
            report.battery_report_path = None;
            let text = crate::summary::render_summary_with(
                report,
                scenario,
                seeds,
                "(report JSON not written)",
            );
            if let Err(err) = write_atomic(&summary_path, text.as_bytes()) {
                eprintln!(
                    "bevy_playtest: could not write summary {}: {err}",
                    summary_path.display()
                );
            } else {
                println!("playtest summary: {}", summary_path.display());
            }
            return;
        }
    };
    let mut report_written = true;
    if let Err(err) = write_atomic(&report_path, &report_bytes) {
        report_written = false;
        eprintln!(
            "bevy_playtest: could not write report JSON {}: {err}",
            report_path.display()
        );
        report.battery_report_path = None;
    }
    let report_ref = if report_written {
        report_path_text.as_str()
    } else {
        "(report JSON not written)"
    };
    let text = crate::summary::render_summary_with(report, scenario, seeds, report_ref);
    if let Err(err) = write_atomic(&summary_path, text.as_bytes()) {
        eprintln!(
            "bevy_playtest: could not write summary {}: {err}",
            summary_path.display()
        );
    } else {
        println!("playtest summary: {}", summary_path.display());
    }
}

/// Opt-in/opt-out for the deterministic-randomness shim (re-exported
/// from [`crate::plugin`], where the takeover's known-variable list
/// uses them). The shim is off by default; set `ENV_DETRNG_ENABLE`.
pub use crate::plugin::{ENV_DETRNG_DISABLE, ENV_DETRNG_ENABLE};

/// Path of the deterministic-randomness shim built by `build.rs`
/// (empty when it could not be built for this target).
const DETRNG_SO: &str = env!("BEVY_PT_DETRNG_SHIM");

/// Whether to preload the deterministic-randomness shim for this run:
/// `Ok((shim path, seed))`, or the reason it is not used.
fn detrng_decision(
    scenario_arg: &str,
    effective_seed: Option<u64>,
) -> Result<(&'static str, u64), String> {
    if std::env::var_os(ENV_DETRNG_DISABLE).is_some() {
        return Err(format!("disabled by {ENV_DETRNG_DISABLE}"));
    }
    if std::env::var_os(ENV_DETRNG_ENABLE).is_none() {
        return Err(format!(
            "opt-in disabled (set {ENV_DETRNG_ENABLE} to preload the Linux shim)"
        ));
    }
    if !cfg!(target_os = "linux") {
        // Platform support, not an interception failure: the child never
        // ran un-randomized on e.g. macOS — the mechanism simply does not
        // exist there. Word the stamp so summaries on non-Linux hosts do
        // not read as a determinism alarm.
        return Err(format!(
            "n/a: host is {} (LD_PRELOAD interception is Linux-only)",
            std::env::consts::OS
        ));
    }
    if DETRNG_SO.is_empty() || !std::path::Path::new(DETRNG_SO).is_file() {
        return Err("shim not built (see the bevy_playtest build warning)".into());
    }
    // ld.so splits LD_PRELOAD on spaces and colons: such a path would
    // silently not load, so refuse rather than report an interception
    // that did not happen.
    if DETRNG_SO.contains([' ', ':']) {
        return Err(format!(
            "shim path contains a space or colon, which LD_PRELOAD cannot express: {DETRNG_SO}"
        ));
    }
    let seed = effective_seed.ok_or_else(|| format!("scenario {scenario_arg} declares no bot"))?;
    Ok((DETRNG_SO, seed))
}

/// Mirror `source_cwd` into `child_cwd` for read-through access without
/// letting new nested paths write back into `source_cwd`.
///
/// Directories are created as REAL directories in `child_cwd`, while
/// existing files are symlinked to their canonical source paths. A game
/// can therefore keep reading `./assets/...` and other existing files,
/// but creating a new file or directory under an existing directory
/// (for example `./saves/new_campaign.json` or
/// `./assets/generated_cache.bin`) lands in the throwaway tree instead of
/// following a directory symlink into the original checkout. Overwriting
/// an existing file still writes through its file symlink to the source
/// tree; writable per-user state belongs in `$HOME` or the fresh XDG
/// directories.
///
/// Best-effort by design: unreadable entries and unsupported links are
/// skipped rather than aborting the spawn. Any source entry whose
/// canonical target is `child_cwd` or an ancestor of it is skipped so the
/// mirror never points through its own destination (for example a rerun
/// workspace under the checkout's `target/`). Entries under the system
/// temp root are NOT skipped wholesale: a checkout living under
/// `TMPDIR` must still be mirrored.
fn populate_read_tree(source_cwd: &std::path::Path, child_cwd: &std::path::Path) {
    let child_real = std::fs::canonicalize(child_cwd).ok();
    let mut ancestors = Vec::new();
    if let Ok(source_real) = std::fs::canonicalize(source_cwd) {
        ancestors.push(source_real);
    }
    populate_read_tree_at(source_cwd, child_cwd, child_real.as_deref(), &mut ancestors);
}

fn populate_read_tree_at(
    source_dir: &std::path::Path,
    dest_dir: &std::path::Path,
    child_real: Option<&std::path::Path>,
    ancestors: &mut Vec<std::path::PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(source_dir) else {
        return;
    };
    for entry in entries.flatten() {
        // Canonicalize the target: symlink targets resolve relative to
        // the SYMLINK's directory (the child cwd), so an absolute target
        // never dangles.
        let Ok(target) = std::fs::canonicalize(entry.path()) else {
            continue;
        };
        if let Some(child) = child_real {
            if child.starts_with(&target) || target.starts_with(child) {
                continue;
            }
        }
        if ancestors.iter().any(|ancestor| ancestor == &target) {
            continue;
        }
        let link = dest_dir.join(entry.file_name());
        match std::fs::metadata(&target) {
            Ok(meta) if meta.is_dir() => {
                if std::fs::create_dir_all(&link).is_err() {
                    continue;
                }
                ancestors.push(target.clone());
                populate_read_tree_at(&target, &link, child_real, ancestors);
                ancestors.pop();
            }
            Ok(_) => {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(&target, &link);
                #[cfg(windows)]
                {
                    let _ = std::os::windows::fs::symlink_file(&target, &link);
                }
            }
            Err(_) => {}
        }
    }
}

/// Kill a hung child and reap it (avoid a zombie and — on Windows —
/// a still-running process outliving the test).
///
/// On Windows, a game that spawned grandchildren (launcher shim, asset
/// compiler, crash handler) leaks them if only the root PID dies.
fn kill_process(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        // TASKKILL with /T must run BEFORE the root PID is terminated,
        // otherwise it cannot traverse the process tree. Best-effort;
        // errors are swallowed — the caller is already on the timeout
        // failure path.
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .status();
    }
    #[cfg(unix)]
    kill_process_group(child.id());
    // Portable direct kill of OUR child (SIGKILL on Unix,
    // TerminateProcess on Windows): no PATH lookup, no external
    // binary to be missing.
    let _ = child.kill();
    // Reap so the OS doesn't hold a zombie entry until test exit.
    // Bounded: the child was just killed, so this returns promptly.
    let _ = child.wait();
}

/// Best-effort SIGKILL to the child's Unix process group (its pid was set
/// as the group id at spawn via `process_group(0)`), reaping grandchildren.
#[cfg(unix)]
fn kill_process_group(pid: u32) {
    // SAFETY: killpg is a plain syscall on a pid we spawned as a group leader.
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGKILL);
    }
}

/// Verdict of a completed run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryOutcome {
    /// The game passed: no gating violations.
    Clean,
    /// The game has findings (see the report for the summary).
    Findings,
}

impl PlaytestReport {
    /// Human-readable multi-finding summary (one line per violation
    /// plus a replay hint) — the message a failing `#[test]` panics
    /// with. `original_scenario` is the literal/path passed to the
    /// runner (e.g. `"battery"` or `"playtests/menu.json"`), used in
    /// the reproduce hint.
    pub fn findings_summary(&self, original_scenario: &str) -> String {
        let mut lines = String::from("playtest findings:\n");
        for v in &self.violations {
            lines.push_str(&format!(
                "  [{}] {} (target: {}, frames {}-{}, x{}): {}\n",
                self.status, v.rule, v.target, v.first_frame, v.last_frame, v.count, v.detail,
            ));
        }
        lines.push_str(&format!(
            "  reproduce: BEVY_PLAYTEST_SCENARIO={} cargo run --features playtest --bin <game>\n",
            original_scenario
        ));
        lines.push_str(&crate::summary::render_summary(
            self,
            original_scenario,
            None,
        ));
        lines
    }
}

/// Convenience for `#[test]` bodies: run one scenario against the
/// game binary and panic with the findings summary if the game did
/// not pass. Infrastructure errors (spawn/timeout/no-report) also
/// panic, with their own message.
pub fn run_and_expect_clean(binary: &str, scenario: &str) {
    let report = match run(binary, scenario) {
        Ok(report) => report,
        Err(e) => panic!("{e}"),
    };
    if !report.status.is_pass() {
        panic!("{}", report.findings_summary(scenario));
    }
}

/// Crash / ConfigRejected / Inconclusive can never certify an
/// expected-findings pin, however the report's rows shook out. Pass and
/// GameFailure retain the historical expected-findings behavior (a Pass
/// can satisfy pinned informational entries; gating findings are still
/// checked by the helpers).
fn expected_findings_outcome_problem(status: &crate::enums::PlaytestStatus) -> Option<String> {
    use crate::enums::PlaytestStatus;
    match status {
        PlaytestStatus::Crash { .. } => Some(format!(
            "RUN CRASHED (status: {status}) — expected findings cannot certify a crashed run"
        )),
        PlaytestStatus::ConfigRejected { .. } => Some(format!(
            "RUN CONFIG_REJECTED (status: {status}) — expected findings cannot certify a rejected config"
        )),
        PlaytestStatus::Inconclusive { reason } => Some(format!(
            "RUN INCONCLUSIVE (reason: {reason}) — expected findings cannot certify an inconclusive run"
        )),
        PlaytestStatus::Pass | PlaytestStatus::GameFailure { .. } => None,
    }
}

/// Golden-verdict twin of [`run_and_expect_clean`]: run one scenario
/// and assert the report carries the expected findings — the same
/// rule on the same target with a detail containing the given
/// needle — with nothing else that gates. For a game whose honest verdict
/// under the battery IS findings (e.g. a stock demo exposing no
/// verifiable progress surface), pinning the exact verdict turns CI
/// red into a regression guard: the finding is expected, so it must
/// stay present — a NEW gating finding (a regression or an oracle
/// misfire) fails the pin, and so does a pinned finding changing
/// shape beyond its needle. Expectations match by presence (the
/// first entry with the same rule+target): two expectations on the
/// same rule+target may both match the same entry.
///
/// "Nothing else" means nothing else that GATES: entries the
/// run's own verdict classified as non-gating (informational
/// disclosures — `cursor_teleport`, `input_undelivered`,
/// non-escalated `log_warn`, ...) are report content, never
/// verdict content, so they cannot break a golden verdict
/// (item-10, roundtable v0.26; same exemption as the sweep's
/// informational fingerprint skip, under the SAME escalation
/// context the run's verdict used — an escalated `log_warn` is
/// gating and still fails the pin). Enumerating informational
/// entries in `expected` remains legal and keeps them checked
/// for presence; the exemption only removes the obligation to
/// re-adjudicate a pin every time a harness release adds an
/// informational disclosure.
///
/// `expected` items are `(rule, target, detail_needle)` triples; the
/// needle must appear in the entry's detail (a short stable phrase —
/// full details embed frame counts and churn statistics that vary
/// with machine timing). Panic messages name every difference.
/// Returns the report on success so callers can pin additional
/// fields.
pub fn run_and_expect_findings(
    binary: &str,
    scenario: &str,
    expected: &[(&str, &str, &str)],
) -> crate::state::PlaytestReport {
    let report = match run(binary, scenario) {
        Ok(report) => report,
        Err(e) => panic!("{e}"),
    };
    let mut problems: Vec<String> = Vec::new();
    for (rule, target, needle) in expected {
        let needle_desc = format!("{rule}/{target} (detail contains {needle:?})");
        match report
            .violations
            .iter()
            .find(|v| v.rule == *rule && v.target == *target)
        {
            Some(entry) => {
                if !entry.detail.contains(needle) {
                    problems.push(format!(
                        "expected finding {needle_desc} has detail:\n  {}",
                        entry.detail
                    ));
                }
            }
            None => problems.push(format!("expected finding {needle_desc} is missing")),
        }
    }
    if let Some(problem) = expected_findings_outcome_problem(&report.status) {
        problems.push(problem);
    }
    let expected_pairs: std::collections::BTreeSet<(&str, &str)> =
        expected.iter().map(|(r, t, _)| (*r, *t)).collect();
    // The "stay alone" clause exempts entries the run's OWN verdict
    // classified as non-gating, under the stamped escalation/phase
    // context (item-10, roundtable v0.26): informational disclosures
    // (cursor_teleport, input_undelivered, log_warn,
    // progress_surface_empty, ...) are REPORT CONTENT, never verdict
    // content — they cannot flip run status, so they cannot change a
    // golden verdict. Same precedent as the sweep's informational
    // fingerprint skip (`FindingFingerprint::of_blocking`): the
    // exemption consults the SAME shared classifier the child's
    // status flips used (`is_violation_informational_public`),
    // context included, so an escalated `log_warn` (gating under
    // `strict_warnings`) is NOT exempt here either, and an opted-out
    // prelude `log_error` IS exempt. Presence is
    // unaffected: a PINNED informational finding (explicitly listed
    // in `expected`) is still checked above and must still be
    // present — over-pinning stays legal, the exemption only
    // removes the OBLIGATION to enumerate every informational
    // disclosure a harness upgrade might add.
    let ctx = report.escalation_context;
    for v in &report.violations {
        if !expected_pairs.contains(&(v.rule.as_str(), v.target.as_str()))
            && !crate::driver::is_violation_informational_public(
                v.rule.as_str(),
                v.phase.as_deref(),
                ctx.strict_warnings,
                ctx.require_surface,
                ctx.prelude_errors_gate,
            )
        {
            problems.push(format!(
                "UNEXPECTED finding {} (target: {}): {}",
                v.rule, v.target, v.detail
            ));
        }
    }
    if !problems.is_empty() {
        panic!(
            "golden verdict mismatch:\n  {}\n{}",
            problems.join("\n  "),
            report.findings_summary(scenario)
        );
    }
    report
}

/// A declared expectation that one specific, scoped finding will be
/// present in the battery report. This is NOT an allowlist: an
/// expectation is a predicate that consumes at most ONE matching
/// violation, and the run still fails on (a) any violation not
/// covered by a declared expectation, (b) any expectation that found
/// no matching violation (so an expectation can never silently rot
/// into covering nothing — if the game stops exhibiting the finding,
/// the test goes red until the expectation is removed), and (c) a
/// `pass` report with expectations declared (the declared finding
/// did not occur).
///
/// Occurrence counts are part of the contract: the tracker dedups
/// violations by `(rule, target)` and bumps `count` on recurrence, so
/// an entry's `count` says how many times the finding occurred. An
/// expectation only consumes an entry whose `count` equals the
/// declared [`ExpectFinding::times`] (default 1) — a merged entry
/// covering MORE occurrences than declared (e.g. the adjudicated
/// menu freeze plus a later mid-game wedge of the same rule/target)
/// is left uncovered and fails the run loudly.
///
/// Scope beyond the rule name is mandatory for discriminating uses:
/// e.g. expecting the menu-idle `frozen_world` that fires at the end
/// of the liveness window after onset-at-frame-0 must NOT swallow a
/// mid-game wedge, which fires much later (if it can fire at all in
/// the run window).
#[derive(Debug, Clone)]
pub struct ExpectFinding {
    rule: crate::rules::Rule,
    target: Option<String>,
    /// Inclusive window the violation's `first_frame` must lie in.
    first_frame_in: (u64, u64),
    /// Occurrence count (`ViolationEntry::count`) the matched entry
    /// must have EXACTLY — one-for-one consumption, occurrence-level.
    times: u64,
    /// Why this expectation exists — mandatory (see [`Self::new`]),
    /// lands in failure messages, so the claim is reviewable rather
    /// than a magic incantation.
    justification: String,
}

impl ExpectFinding {
    /// Expect a violation of `rule` (rule + target scoped by default;
    /// add `.first_frame_in` for phase discrimination).
    ///
    /// `justification` is a mandatory reviewable reason: it appears
    /// verbatim in failure messages. An expectation is a published
    /// claim about the game's behavior; it must say why. Empty or
    /// whitespace-only justifications are rejected.
    pub fn new(rule: crate::rules::Rule, justification: impl Into<String>) -> Self {
        let justification = justification.into();
        assert!(
            !justification.trim().is_empty(),
            "ExpectFinding::new: a justification is mandatory — say WHY the \
             finding is expected (it appears verbatim in failure messages)"
        );
        Self {
            rule,
            target: None,
            first_frame_in: (0, u64::MAX),
            times: 1,
            justification,
        }
    }

    /// Require the violation's `target` to equal `target` exactly.
    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Require the violation's `first_frame` to lie in `range`
    /// (inclusive) — the phase discriminator.
    pub fn first_frame_in(mut self, range: std::ops::RangeInclusive<u64>) -> Self {
        self.first_frame_in = (*range.start(), *range.end());
        self
    }

    /// Declare that the finding occurred exactly `n` times. The
    /// matched entry's occurrence `count` must EQUAL `n` — not "at
    /// least". Default 1. More occurrences than declared are never
    /// absorbed; fewer are an unsatisfied expectation. Values below
    /// 1 are clamped to 1: this API expresses presence, never
    /// absence.
    pub fn times(mut self, n: u64) -> Self {
        self.times = n.max(1);
        self
    }

    fn matches(&self, v: &crate::state::ViolationEntry) -> bool {
        v.rule == self.rule
            && self.target.as_deref().is_none_or(|t| t == v.target)
            && v.first_frame >= self.first_frame_in.0
            && v.first_frame <= self.first_frame_in.1
            && v.count == self.times
    }

    fn describe(&self) -> String {
        let window = if self.first_frame_in == (0, u64::MAX) {
            "<any>".to_string()
        } else {
            format!("{}..={}", self.first_frame_in.0, self.first_frame_in.1)
        };
        format!(
            "{} on target {:?} firing in frames {}, occurring {} time(s) ({})",
            self.rule.name(),
            self.target.as_deref().unwrap_or("<any>"),
            window,
            self.times,
            self.justification,
        )
    }
}

/// Like [`run_and_expect_clean`], but with declared expected
/// findings. Each expectation must consume exactly one matching
/// violation entry — occurrence-level one-for-one: the entry's
/// `count` must equal the expectation's declared `times` (default
/// 1), so more recurrences than declared are left uncovered and
/// fail. Any uncovered violation still fails the run, any
/// unsatisfied expectation fails it too, and a `crash` status fails
/// it outright regardless of matching. Informational findings
/// (warnings, capture notes) are covered by an expectation ONLY at
/// the caller's choice: they fail only when the caller pins them
/// and they are absent; an UNPINNED informational entry does not
/// fail the run (same exemption as [`run_and_expect_findings`],
/// under the run's stamped escalation context).
pub fn run_and_expect_scoped_findings(binary: &str, scenario: &str, expects: &[ExpectFinding]) {
    let report = match run(binary, scenario) {
        Ok(report) => report,
        Err(e) => panic!("{e}"),
    };
    let mut problems: Vec<String> = Vec::new();
    if let Some(problem) = expected_findings_outcome_problem(&report.status) {
        problems.push(problem);
    }
    // Greedy one-for-one consumption. Expectations are meant to be
    // few and non-overlapping (each describes one adjudicated
    // finding); ambiguity itself is the error to fix.
    let mut covered = vec![false; report.violations.len()];
    let mut unsatisfied: Vec<&ExpectFinding> = Vec::new();
    for exp in expects {
        match report
            .violations
            .iter()
            .zip(covered.iter_mut())
            .find(|(v, used)| !**used && exp.matches(v))
        {
            Some((_, slot)) => *slot = true,
            None => {
                problems.push(format!("expected finding NOT observed: {}", exp.describe()));
                unsatisfied.push(exp);
            }
        }
    }
    for exp in &unsatisfied {
        // Diagnose sibling competition: an expectation can miss
        // because an EARLIER, looser one consumed its entry. Bind
        // target too, so a genuinely-absent finding on a DIFFERENT
        // target isn't misattributed to scope overlap.
        let stolen = report
            .violations
            .iter()
            .zip(covered.iter())
            .any(|(v, used)| {
                *used
                    && v.rule == exp.rule.name()
                    && exp.target.as_deref().is_none_or(|t| t == v.target)
            });
        if stolen {
            problems.push(format!(
                "possible cause: another declared expectation consumed an entry with \
                 rule {} — check declaration order for overlapping scopes",
                exp.rule.name()
            ));
        }
    }
    for (v, used) in report.violations.iter().zip(covered.iter()) {
        if !used
            && !crate::driver::is_violation_informational_public(
                v.rule.as_str(),
                v.phase.as_deref(),
                report.escalation_context.strict_warnings,
                report.escalation_context.require_surface,
                report.escalation_context.prelude_errors_gate,
            )
        {
            problems.push(format!(
                "UNEXPECTED violation: [{}] {} (target: {}, frames {}-{}, x{}): {}",
                report.status, v.rule, v.target, v.first_frame, v.last_frame, v.count, v.detail,
            ));
        }
    }
    if !problems.is_empty() {
        let mut msg = String::from("playtest findings diverge from declared expectations:\n");
        for p in &problems {
            msg.push_str(&format!("  - {p}\n"));
        }
        msg.push_str(&format!(
            "  report status: {}\n  reproduce: BEVY_PLAYTEST_SCENARIO={} cargo run --features playtest --bin <game>\n",
            report.status, scenario
        ));
        msg.push_str(&crate::summary::render_summary(&report, scenario, None));
        panic!("{}", msg.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_scan_env_is_forwarded_to_child_command() {
        let cmd = |root: Option<&std::ffi::OsStr>, disable: Option<&std::ffi::OsStr>| {
            let mut c = std::process::Command::new("echo");
            // Simulate what the env strip loop would do first: a
            // pre-existing inherited value for the knob under test.
            c.env_remove(crate::discovery::source_scan::ENV_SOURCE_ROOT);
            c.env_remove(crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE);
            forward_source_scan_env(&mut c, root, disable);
            let vars: std::collections::HashMap<std::ffi::OsString, Option<std::ffi::OsString>> = c
                .get_envs()
                .map(|(k, v)| (k.to_os_string(), v.map(|v| v.to_os_string())))
                .collect();
            vars
        };
        let set = cmd(
            Some(std::ffi::OsStr::new("/src/game")),
            Some(std::ffi::OsStr::new("1")),
        );
        assert_eq!(
            set.get(std::ffi::OsStr::new(
                crate::discovery::source_scan::ENV_SOURCE_ROOT
            ))
            .and_then(|v| v.clone()),
            Some(std::ffi::OsString::from("/src/game"))
        );
        assert_eq!(
            set.get(std::ffi::OsStr::new(
                crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE
            ))
            .and_then(|v| v.clone()),
            Some(std::ffi::OsString::from("1"))
        );
        // A relative root is resolved against the caller's cwd BEFORE
        // forwarding: the child runs in a throwaway cwd, so a forwarded
        // relative path would otherwise resolve against the temp dir.
        let relative = cmd(Some(std::ffi::OsStr::new("src")), None);
        let expected = std::env::current_dir()
            .expect("cwd")
            .join("src")
            .into_os_string();
        assert_eq!(
            relative
                .get(std::ffi::OsStr::new(
                    crate::discovery::source_scan::ENV_SOURCE_ROOT
                ))
                .and_then(|v| v.clone()),
            Some(expected.clone()),
            "a relative source root must be forwarded as an absolute path"
        );
        assert!(
            std::path::Path::new(&expected).is_absolute(),
            "expected path must be absolute: {expected:?}"
        );
        let unset = cmd(None, None);
        // Absent knobs are explicitly removed (not inherited).
        assert_eq!(
            unset.get(std::ffi::OsStr::new(
                crate::discovery::source_scan::ENV_SOURCE_ROOT
            )),
            Some(&None)
        );
        assert_eq!(
            unset.get(std::ffi::OsStr::new(
                crate::discovery::source_scan::ENV_SOURCE_SCAN_DISABLE
            )),
            Some(&None)
        );
    }

    #[test]
    fn read_tree_isolates_nested_new_paths_and_preserves_existing_reads() {
        let base = battery_temp_dir();
        let source = base.join("source");
        let dest = base.join("dest");
        std::fs::create_dir_all(source.join("assets/nested")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(source.join("Cargo.toml"), "existing file").unwrap();
        std::fs::write(source.join("assets/nested/existing.txt"), "existing nested").unwrap();

        populate_read_tree(&source, &dest);

        assert_eq!(
            std::fs::read_to_string(dest.join("Cargo.toml")).unwrap(),
            "existing file"
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("assets/nested/existing.txt")).unwrap(),
            "existing nested"
        );
        let assets = std::fs::symlink_metadata(dest.join("assets")).unwrap();
        assert!(assets.is_dir() && !assets.file_type().is_symlink());

        std::fs::write(dest.join("assets/nested/new.bin"), b"new").unwrap();
        std::fs::create_dir_all(dest.join("assets/nested/new_dir")).unwrap();
        std::fs::write(dest.join("assets/nested/new_dir/file"), b"new").unwrap();
        assert!(!source.join("assets/nested/new.bin").exists());
        assert!(!source.join("assets/nested/new_dir").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn read_tree_still_mirrors_checkout_under_system_temp() {
        // A checkout whose cwd is inside the system temp root must not
        // be skipped wholesale: only entries that are the destination or
        // an ancestor of it are excluded.
        let base = std::env::temp_dir().join(format!(
            "bevy_playtest_read_tree_temp_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let source = base.join("checkout");
        let dest = base.join("child");
        std::fs::create_dir_all(source.join("assets")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(source.join("assets/read.txt"), "read").unwrap();

        populate_read_tree(&source, &dest);

        assert_eq!(
            std::fs::read_to_string(dest.join("assets/read.txt")).unwrap(),
            "read"
        );
        std::fs::write(dest.join("assets/new.txt"), "new").unwrap();
        assert!(!source.join("assets/new.txt").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn battery_temp_dirs_are_unique_per_call() {
        // Regression: two same-tick calls (parallel #[test]s in one
        // test binary share the pid AND can share a clock tick) must
        // still get distinct directories — a shared dir means one
        // run's cleanup guard deletes the other's report mid-write.
        // Freezing the clock pins the exact collision the original
        // pid+nanos naming suffered; only the counter separates them.
        let frozen = std::time::SystemTime::now();
        let a = battery_temp_dir_at(frozen);
        let b = battery_temp_dir_at(frozen);
        assert_ne!(a, b, "same-tick calls must never reuse a dir");
        // And the separator really is the counter: every path ends
        // in a strictly increasing seq component.
        let c = battery_temp_dir_at(frozen);
        assert_ne!(a, c);
        assert_ne!(b, c);
    }

    fn frozen_entry(first_frame: u64) -> crate::state::ViolationEntry {
        crate::state::ViolationEntry {
            rule: crate::rules::Rule::FrozenWorld.into(),
            target: "world".to_string(),
            first_frame,
            last_frame: first_frame,
            count: 1,
            detail: "no Transform or UI change for N frames — soft-lock?".to_string(),
            last_detail: "no Transform or UI change for N frames — soft-lock?".to_string(),
            meta: None,
            phase: None,
            suppressed_by: None,
        }
    }

    #[test]
    fn expect_finding_scopes_discriminate_phases() {
        use crate::rules::Rule;
        // The menu-idle expectation: frozen_world fires at
        // onset + grace (20 s battery, 15 s liveness @ 60 tps ⇒
        // ~901 frames). A TIGHT window around the minimum possible
        // fire-frame admits only freezes beginning within ~20 frames
        // of startup — the menu phase.
        let menu_idle = ExpectFinding::new(
            Rule::FrozenWorld,
            "menu is an idle world; escape needs a lucky New Game click",
        )
        .target("world")
        .first_frame_in(880..=920);
        // A mid-game wedge (onset ~100) fires at ~1001 — the menu
        // expectation must NOT absorb it, so the run stays red.
        let midgame_wedge = frozen_entry(1001);
        assert!(
            !menu_idle.matches(&midgame_wedge),
            "a menu-scoped first_frame_in window must not absorb a mid-run freeze"
        );
        // The actual menu finding (onset 0) fires at ~901: matches.
        let menu_freeze = frozen_entry(901);
        assert!(menu_idle.matches(&menu_freeze));
        // Default (no window): any first_frame matches, but rule +
        // target still bind.
        let loose = ExpectFinding::new(Rule::FrozenWorld, "why");
        assert!(loose.matches(&midgame_wedge));
        assert!(
            !loose.matches(&{
                let mut v = frozen_entry(901);
                v.rule = crate::rules::Rule::LogError.into();
                v
            }),
            "a different rule never matches"
        );
        let targeted = ExpectFinding::new(Rule::FrozenWorld, "why").target("camera");
        assert!(
            !targeted.matches(&menu_freeze),
            "a different target never matches"
        );
    }

    #[test]
    fn expect_finding_occurrence_count_is_part_of_the_contract() {
        use crate::rules::Rule;
        // The tracker merges recurrences of the same (rule, target)
        // into ONE entry with count = occurrences (state.rs dedup).
        // The reviewer's wedge-hiding attack: menu freeze + a later
        // mid-game freeze merge to count=2; a default (times=1)
        // expectation must REFUSE the merged entry — the wedge stays
        // uncovered and the run stays red.
        let menu_only = ExpectFinding::new(
            Rule::FrozenWorld,
            "menu idle world; escape needs a lucky New Game click",
        )
        .target("world")
        .first_frame_in(880..=920);
        let mut merged = frozen_entry(901);
        merged.count = 2; // menu freeze at 901 + wedge at ~1000+
        merged.last_frame = 1000;
        assert!(
            !menu_only.matches(&merged),
            "a times=1 expectation must not absorb a count=2 merged entry (wedge hiding)"
        );
        // Declaring .times(2) consumes the merged entry — the caller
        // has to SAY the finding occurred twice.
        let declared_twice = menu_only.clone().times(2);
        assert!(declared_twice.matches(&merged));
        assert!(
            !declared_twice.matches(&frozen_entry(901)),
            "times=2 must not absorb a single occurrence either — exact equality"
        );
    }

    #[test]
    fn effective_seeds_follow_seed_override_and_scenario_precedence() {
        let mut config = BatteryConfig {
            binary: "unused".into(),
            scenario: BUILTIN_BATTERY.into(),
            timeout_secs: 1,
            seed_override: None,
            params_override: None,
        };
        assert_eq!(effective_seeds(&config), vec![42], "builtin default");
        config.seed_override = Some(9);
        assert_eq!(effective_seeds(&config), vec![9], "seed override wins");

        let path =
            std::env::temp_dir().join(format!("bevy_pt_seed_scenario_{}.json", std::process::id()));
        std::fs::write(
            &path,
            r#"{"bot":{"type":"explorer","seed":5},"duration_s":0.2,"tps":60}"#,
        )
        .unwrap();
        let file_config = BatteryConfig {
            binary: "unused".into(),
            scenario: path.to_string_lossy().into_owned(),
            timeout_secs: 1,
            seed_override: None,
            params_override: None,
        };
        assert_eq!(effective_seeds(&file_config), vec![5], "scenario seed");
        let _ = std::fs::remove_file(&path);

        let param_path = std::env::temp_dir().join(format!(
            "bevy_pt_seed_parameterized_{}.json",
            std::process::id()
        ));
        std::fs::write(
            &param_path,
            r#"{"preset":"spatial_bracket","params":{"member_seed":13},"bot":{"type":"explorer","seed":"{{member_seed}}"},"duration_s":0.2,"tps":60}"#,
        )
        .unwrap();
        let param_config = BatteryConfig {
            binary: "unused".into(),
            scenario: param_path.to_string_lossy().into_owned(),
            timeout_secs: 1,
            seed_override: None,
            params_override: None,
        };
        assert_eq!(
            effective_seeds(&param_config),
            vec![13],
            "preset/params files must use the loader's strip/substitute seam"
        );
        let _ = std::fs::remove_file(&param_path);
    }

    #[test]
    fn failure_summary_carries_effective_seeds_and_written_report_path() {
        let mut report: PlaytestReport = serde_json::from_str(
            r#"{"schema_version":2,"status":{"game_failure":{}},"violations":[],"metrics":{"input_count":0,"frame_count":1,"worst_frame_ms":0.0,"crash_detected":false},"frame_count":1,"tps":60,"simulated_duration_s":0.016,"wall_time_s":0.1,"action_log":[],"input_trace":[],"choices":[],"harness_mode":"in_process"}"#,
        )
        .unwrap();
        report.effective_seeds = vec![7];
        report.battery_report_path = Some("target/bevy_playtest/run-test/report.json".into());
        let text = report.findings_summary("battery");
        assert!(text.contains("seeds: 7"), "{text}");
        assert!(
            text.contains("report: target/bevy_playtest/run-test/report.json"),
            "{text}"
        );
        assert!(text.contains("Explored:"), "{text}");
        assert!(text.contains("Oracles:"), "{text}");
    }

    #[test]
    fn parallel_artifact_writes_are_unique_atomic_and_consistent() {
        fn base_report() -> PlaytestReport {
            serde_json::from_str(
                r#"{"schema_version":2,"status":"pass","violations":[],"metrics":{"input_count":0,"frame_count":1,"worst_frame_ms":0.0,"crash_detected":false},"frame_count":1,"tps":60,"simulated_duration_s":0.016,"wall_time_s":0.1,"action_log":[],"input_trace":[],"choices":[],"harness_mode":"in_process"}"#,
            )
            .unwrap()
        }
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = [11u64, 22u64]
            .into_iter()
            .map(|seed| {
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let mut report = base_report();
                    barrier.wait();
                    write_run_artifacts(&mut report, "battery", &[seed]);
                    (seed, report.battery_report_path.clone().unwrap())
                })
            })
            .collect();
        let mut paths = Vec::new();
        for handle in handles {
            let (seed, report_path) = handle.join().unwrap();
            let report_path = std::path::PathBuf::from(&report_path);
            let summary_path = report_path.with_file_name("summary.md");
            assert!(report_path.is_file(), "missing {}", report_path.display());
            assert!(summary_path.is_file(), "missing {}", summary_path.display());
            let summary = std::fs::read_to_string(&summary_path).unwrap();
            assert!(summary.contains(&format!("seeds: {seed}")), "{summary}");
            assert!(
                summary.contains(&format!("report: {}", report_path.display())),
                "{summary}"
            );
            let report: PlaytestReport =
                serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
            assert_eq!(report.effective_seeds, vec![seed]);
            paths.push(report_path);
        }
        assert_ne!(paths[0], paths[1], "parallel runs must not share paths");
        for path in paths {
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[test]
    fn legacy_fixed_artifacts_are_cleaned() {
        let dir = std::path::Path::new(crate::summary::ARTIFACT_DIR);
        std::fs::create_dir_all(dir).unwrap();
        let summary = dir.join("summary.md");
        let report = dir.join("report.json");
        std::fs::write(&summary, "stale PASS").unwrap();
        std::fs::write(&report, "{}").unwrap();
        cleanup_legacy_fixed_artifacts();
        assert!(!summary.exists(), "stale summary must be removed");
        assert!(!report.exists(), "stale report must be removed");
    }

    #[test]
    fn expect_finding_describe_carries_the_claim() {
        use crate::rules::Rule;
        let exp = ExpectFinding::new(
            Rule::FrozenWorld,
            "adjudicated true positive (see FIXTURES.md)",
        )
        .target("world")
        .first_frame_in(0..=1000);
        let d = exp.describe();
        assert!(d.contains("frozen_world"), "{d}");
        assert!(d.contains("0..=1000"), "{d}");
        assert!(d.contains("adjudicated true positive"), "{d}");
        // The full-range default window renders as <any>, not
        // 0..=u64::MAX.
        let loose = ExpectFinding::new(Rule::FrozenWorld, "why");
        assert!(loose.describe().contains("<any>"), "{}", loose.describe());
        assert!(
            !loose.describe().contains("18446744073709551615"),
            "{}",
            loose.describe()
        );
    }
}

/// Internal seam for the unpublished tooling workspace crate.
#[cfg(feature = "tooling")]
#[doc(hidden)]
pub mod __tooling {
    pub use crate::driver::{is_progress_informational_public, is_violation_informational_public};

    /// Tooling-only duration override over the crate-internal runner.
    pub fn run_with_duration(
        config: &super::BatteryConfig,
        duration_s: Option<f32>,
    ) -> Result<super::PlaytestReport, super::BatteryError> {
        super::run_with_duration(config, duration_s)
    }
}
