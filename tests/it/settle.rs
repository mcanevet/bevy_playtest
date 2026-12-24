//! Replay-settle prelude twins (test-first). The prelude is the
//! opt-in `settle_assets` window: an UNRECORDED pre-frame-0 phase of
//! zero-delta updates that ends when the game marks
//! `PlaytestSettleReady` (or the wall-clock deadline expires — a
//! GATING violation, never a silent pass), so recorded frame 0 is the
//! first post-settle tick.
//!
//! Determinism doctrine: the fixture's "asynchronous load" is keyed
//! to the `ReplayPass` resource (pass A needs 5 updates, pass B
//! needs 2), NOT to page-cache timing — no race luck, no sleeps.
//! Without settle the passes diverge at frame 0 (the issue's
//! bimodal pair, reproduced deterministically); with settle both
//! passes converge before the first recorded frame.
//!
//! Fixture types are Se-prefixed (short-name collision discipline).
//! Every `run_scenario` call holds `common::run_slot()`.

use crate::common;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_playtest::report::__internal::is_violation_informational_public;
use bevy_playtest::report::PlaytestReport;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_playtest::scenario::{Pass, PlaytestSettleReady, ReplayPass};
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

// ---------------------------------------------------------------------------
// Fixture: a deterministic pass-indexed "async loader"
// ---------------------------------------------------------------------------

/// Sentinel: the loader has not seen its first update yet (it
/// initializes its frame barrier from the ReplayPass label there).
const SE_UNINIT: u64 = u64::MAX;

/// The fake async loader state. NOT registered for reflection: it is
/// harness-adjacent fixture machinery, not game state under test.
#[derive(Resource, Debug)]
struct SeLoader {
    frames_left: u64,
    loaded: bool,
    /// NeverReady mode: the barrier never opens (deadline twin).
    never_ready: bool,
}

/// The game's update counter: a reflected resource the frame-0
/// ordering twin judges (`updates` counts EVERY update, prelude
/// included — zero-delta does not freeze update-count state, r1 D1).
#[derive(Resource, Reflect, Default, Debug, Clone)]
#[reflect(Resource, no_auto_register)]
struct SeCounter {
    updates: u64,
}

/// The ensure-ordering gate: the loader only opens its barrier when
/// this reflected resource says so (the ensure patch opens it at T1).
#[derive(Resource, Reflect, Debug, Clone)]
#[reflect(Resource, no_auto_register)]
struct SeGate {
    open: bool,
}

/// Marker for the "asset instance" entities the loader spawns.
#[derive(Component)]
struct SeInst;

/// The loader system (exclusive: it needs the ReplayPass label and
/// the readiness hook). Barrier: pass A opens at update 5, pass B at
/// update 2 — deterministic, page-cache free.
fn se_loader(world: &mut World) {
    let Some(loader_res) = world.get_resource::<SeLoader>() else {
        return; // static fixture: no loader machinery
    };
    if loader_res.never_ready {
        return;
    }
    let gate_open = world.get_resource::<SeGate>().is_none_or(|g| g.open);
    let pass = world
        .get_resource::<ReplayPass>()
        .map(|p| p.0)
        .unwrap_or(Pass::A);
    let need_load = {
        let mut loader = world.resource_mut::<SeLoader>();
        if loader.frames_left == SE_UNINIT {
            loader.frames_left = match pass {
                Pass::A => 3,
                Pass::B => 0,
            };
            // Warm-cache pass B (0 left at init) falls through and
            // loads DURING the first update — the frame-0 asymmetry
            // the settle prelude exists to erase.
            gate_open && loader.frames_left == 0 && !loader.loaded
        } else if loader.frames_left > 0 {
            // Count reaches 0 only AFTER this update's decrement: the
            // load lands on a LATER update (pass A needs 5 updates).
            loader.frames_left -= 1;
            false
        } else {
            gate_open && !loader.loaded
        }
    };
    if !need_load {
        return;
    }
    {
        let mut loader = world.resource_mut::<SeLoader>();
        loader.loaded = true;
    }
    for i in 0..3 {
        world.spawn((SeInst, Transform::from_xyz(10.0 + i as f32, 0.0, 0.0)));
    }
    // The game-side readiness assertion (issue #299's hook).
    PlaytestSettleReady::mark_ready(world);
}

fn se_count_updates(mut counter: ResMut<SeCounter>) {
    counter.updates += 1;
}

/// The settle fixture: update counter + the pass-indexed loader.
fn se_app(never_ready: bool) -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.register_type::<SeCounter>();
    app.register_type::<SeGate>();
    app.register_type::<Transform>();
    app.init_resource::<SeCounter>();
    app.insert_resource(SeGate { open: true });
    app.insert_resource(SeLoader {
        frames_left: SE_UNINIT,
        loaded: false,
        never_ready,
    });
    app.add_systems(bevy_app::Update, (se_count_updates, se_loader));
    app
}

fn se_scenario(extra: &str) -> Scenario {
    let comma = if extra.is_empty() { "" } else { "," };
    let json = format!(
        r#"{{"bot":{{"type":"scripted","key_presses":[{{"key":"KeyW","frame":5}}]}},
            "duration_s":0.2,"tps":60{comma}{extra}}}"#
    );
    serde_json::from_str(&json).expect("scenario parses")
}

// ---------------------------------------------------------------------------
/// Frame-0 ordering twin: recorded frame 0 is the first POST-settle
/// tick. The counter counts EVERY update (prelude included); pass A
/// settles at update 5, so the first recorded frame sees updates == 6.
/// An `always` resource_check of `updates >= 6` passes under settle.
///
/// RED proof (same one-clause neuter as the convergence twin): with
/// the prelude neutered away the counter read 1..5 across the first
/// recorded frames, the check fired, and this twin FAILED at status
/// Pass. Restored: GREEN.
#[test]
fn recorded_frame_zero_is_the_first_post_settle_tick() {
    let _slot = common::run_slot();
    let scenario = se_scenario(
        r#""settle_assets": true,
           "invariants":[{"name":"post_settle","rule":"resource_check",
             "resource":"SeCounter","path":"updates","check":"ge","value":6}]"#,
    );
    let mut app = se_app(false);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "frame 0 must be the first post-settle tick: {:?}",
        report.violations
    );
    assert!(!report.violations.iter().any(|v| v.rule == "resource_check"));
}

/// Control for the ordering twin: the same scenario WITHOUT settle
/// fails the `updates >= 6` check (frame 0 is plain update 1) — the
/// invariant genuinely discriminates the prelude.
#[test]
fn control_without_settle_the_frame0_check_fails() {
    let _slot = common::run_slot();
    let scenario = se_scenario(
        r#""invariants":[{"name":"post_settle","rule":"resource_check",
             "resource":"SeCounter","path":"updates","check":"ge","value":6}]"#,
    );
    let mut app = se_app(false);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert!(report.status.is_game_failure());
    assert!(report.violations.iter().any(|v| v.rule == "resource_check"));
}

// ---------------------------------------------------------------------------
// Deadline + failed-hook gating
// ---------------------------------------------------------------------------

/// Deadline twin: a game that NEVER marks ready must hard-fail at the
/// settle deadline — status Inconclusive (missing readiness), one
/// `settle_deadline` finding, no
/// recorded frames, settle block `{timeout, via_hook: false}`, and no
/// oracle findings from the (thousands of) suppressed settle updates.
///
/// RED proof (mechanism neuter: `settle_abort |= failed_now` ->
/// `settle_abort |= false` in run_scenario_inner — one clause): the
/// timeout finding still fired but the episode continued into
/// recorded frames, `frame_count` was 12, and this twin FAILED at
/// `frame_count == 0`. Restored: GREEN.
#[test]
fn deadline_never_ready_gates() {
    let _slot = common::run_slot();
    let scenario = se_scenario(r#""settle_assets": true, "settle_deadline_s": 0.2"#);
    let mut app = se_app(true);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert!(report.status.is_inconclusive(), "{:?}", report.status);
    assert_eq!(
        report.inconclusive_reason.as_deref(),
        Some("missing readiness")
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "settle_deadline")
        .expect("deadline must gate");
    assert!(finding.detail.contains("never marked PlaytestSettleReady"));
    assert!(finding.detail.contains("0.2"));
    // Nothing else may fire: the settle window was suppressed (no
    // frozen_world despite thousands of static zero-delta updates),
    // and the episode ended before recorded frame 0.
    assert!(report.frame_count == 0, "{}", report.frame_count);
    assert!(!report.violations.iter().any(|v| v.rule == "frozen_world"));
    assert!(!report.diagnostics.iter().any(|v| v.rule == "frozen_world"));
    assert!(!report.violations.iter().any(|v| v.rule == "log_error"));
    let settle = report.settle.as_ref().expect("settle block present");
    assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Timeout);
    assert!(!settle.via_hook, "deadline expiry is not hook-signaled");
    assert!(settle.updates > 0);
    assert_eq!(settle.deadline_s, 0.2);
}

/// Hook-failed twin: a game that calls `PlaytestSettleReady::fail`
/// fails the settle phase with the GATING `settle_failed` rule naming
/// the game's reason, `via_hook: true`, no recorded frames.
///
/// RED proof (mechanism neuter: `PlaytestSettleReady::fail` marking
/// `SettleState::Ready` instead of `Failed` — one clause in
/// src/settle.rs): the hook looked ready, the phase ended quiet, no
/// `settle_failed` finding existed, and this twin FAILED at the
/// `settle_failed` assertion. Restored: GREEN.
#[test]
fn hook_failed_gates() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    // The game itself asserts loading failed (exclusive Startup
    // system writing through the documented hook).
    app.add_systems(bevy_app::Startup, |world: &mut World| {
        PlaytestSettleReady::fail(world, "assets/gone.glb: NotFound");
    });
    let scenario = se_scenario(r#""settle_assets": true"#);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert!(report.status.is_game_failure(), "{:?}", report.violations);
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "settle_failed")
        .expect("hook-failed must gate");
    assert!(finding.detail.contains("assets/gone.glb: NotFound"));
    assert!(report.frame_count == 0, "{}", report.frame_count);
    let settle = report.settle.as_ref().expect("settle block present");
    assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Failed);
    assert!(settle.via_hook, "hook-signaled failure");
}

/// Terminal failure: whichever order the game emits fail() and
/// mark_ready() in the same update, the failure wins and the settle
/// phase ends Failed before recorded frame 0.
#[test]
fn settle_fail_is_terminal_in_both_signal_orderings() {
    let _slot = common::run_slot();
    for fail_first in [true, false] {
        let mut app = se_app(false);
        if fail_first {
            app.add_systems(
                bevy_app::Startup,
                (
                    |world: &mut World| {
                        PlaytestSettleReady::fail(world, "loader exploded");
                    },
                    |world: &mut World| {
                        PlaytestSettleReady::mark_ready(world);
                    },
                )
                    .chain(),
            );
        } else {
            app.add_systems(
                bevy_app::Startup,
                (
                    |world: &mut World| {
                        PlaytestSettleReady::mark_ready(world);
                    },
                    |world: &mut World| {
                        PlaytestSettleReady::fail(world, "loader exploded");
                    },
                )
                    .chain(),
            );
        }
        let scenario = se_scenario(r#""settle_assets": true"#);
        let report = run_scenario(&mut app, &scenario).expect("run");
        assert!(
            report.status.is_game_failure(),
            "fail_first={fail_first}: {:?}",
            report.violations
        );
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == "settle_failed" && v.detail.contains("loader exploded")),
            "fail_first={fail_first}: {:?}",
            report.violations
        );
        let settle = report.settle.as_ref().expect("settle block present");
        assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Failed);
        assert!(settle.via_hook);
        assert_eq!(report.frame_count, 0);
    }
}

/// A clean AppExit requested during the settle prelude is observed
/// after the update, reported as informational `app_exit`, and stops
/// the prelude with no recorded frames (only one prelude update runs).
#[test]
fn settle_clean_app_exit_stops_and_reports() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    app.add_systems(
        bevy_app::Startup,
        |mut exit: MessageWriter<bevy_app::AppExit>| {
            exit.write(bevy_app::AppExit::Success);
        },
    );
    let scenario = se_scenario(r#""settle_assets": true"#);
    let report = run_scenario(&mut app, &scenario).expect("run");
    // No recorded frames ran, so the vacuity guard fires independently;
    // the clean exit itself is informational rather than gating.
    assert!(report.status.is_game_failure(), "{:?}", report.status);
    assert!(
        !report.violations.iter().any(|v| v.rule == "app_exit_error"),
        "{:?}",
        report.violations
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "app_exit")
        .expect("clean exit must be reported");
    assert!(
        is_violation_informational_public(
            finding.rule.as_str(),
            finding.phase.as_deref(),
            false,
            false,
            true,
        ),
        "app_exit must be informational: {:?}",
        finding
    );
    assert!(
        finding.detail.contains("AppExit::Success"),
        "{}",
        finding.detail
    );
    assert!(finding.detail.contains("frame 0"), "{}", finding.detail);
    let escalation = report.escalation_context;
    let mut gating_rules: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| {
            !is_violation_informational_public(
                v.rule.as_str(),
                v.phase.as_deref(),
                escalation.strict_warnings,
                escalation.require_surface,
                escalation.prelude_errors_gate,
            )
        })
        .map(|v| v.rule.as_str())
        .collect();
    gating_rules.sort_unstable();
    assert_eq!(
        gating_rules,
        vec!["vacuous_run"],
        "the clean exit must not gate; only vacuity fails this run: {:?}",
        report.violations
    );
    let summary = report.finding_summary.as_ref().expect("summary present");
    assert_eq!(summary.gating, 1, "only vacuous_run gates");
    assert_eq!(summary.warn_only, 1, "app_exit is informational");
    assert_eq!(report.frame_count, 0);
    let settle = report.settle.as_ref().expect("settle block present");
    assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Exited);
    assert!(!settle.via_hook);
    assert_eq!(settle.updates, 1, "no prelude update may run after exit");
    assert_eq!(
        app.world().get_resource::<SeCounter>().unwrap().updates,
        1,
        "no app update may run after AppExit is observed"
    );
}

/// An error AppExit requested during the settle prelude is observed
/// after the update, gates as `app_exit_error`, and stops the prelude
/// with no recorded frames.
#[test]
fn settle_error_app_exit_gates_and_stops() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    app.add_systems(
        bevy_app::Startup,
        |mut exit: MessageWriter<bevy_app::AppExit>| {
            exit.write(bevy_app::AppExit::Error(
                std::num::NonZero::<u8>::new(7).unwrap(),
            ));
        },
    );
    let scenario = se_scenario(r#""settle_assets": true"#);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert!(report.status.is_game_failure(), "{:?}", report.status);
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "app_exit_error")
        .expect("error exit must gate");
    assert!(
        finding.detail.contains("AppExit::Error(7)"),
        "{}",
        finding.detail
    );
    assert_eq!(report.frame_count, 0);
    let settle = report.settle.as_ref().expect("settle block present");
    assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Exited);
    assert!(!settle.via_hook);
}

// ---------------------------------------------------------------------------
// Suppression
// ---------------------------------------------------------------------------

/// Prelude ERROR preservation twin: an ERROR logged during the settle
/// prelude is preserved, reported with `phase: "prelude"`, and gates
/// by default. Frozen-world remains gated during prelude updates.
#[test]
fn settle_window_preserves_prelude_error_with_phase() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    app.add_systems(bevy_app::Update, |loader: Res<SeLoader>| {
        if !loader.loaded {
            tracing::error!("boot failed loudly during settle");
        }
    });
    let scenario = se_scenario(r#""settle_assets": true"#);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert!(
        report.status.is_game_failure(),
        "prelude ERROR must gate by default: {:?}",
        report.violations
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error")
        .expect("prelude log_error must be preserved");
    assert!(finding.detail.contains("boot failed loudly during settle"));
    assert_eq!(finding.phase.as_deref(), Some("prelude"));
    assert!(!report.violations.iter().any(|v| v.rule == "frozen_world"));
    assert!(!report.diagnostics.iter().any(|v| v.rule == "frozen_world"));
    // Post-frame-0 detection still works: the same error logged on a
    // RECORDED frame (loader loaded, counter past the settle point)
    // DOES gate. Second fixture: log while loaded.
    let mut app2 = se_app(false);
    app2.add_systems(bevy_app::Update, |loader: Res<SeLoader>| {
        if loader.loaded {
            tracing::error!("post-settle detonation");
        }
    });
    let report2 = run_scenario(&mut app2, &scenario).expect("run");
    assert!(report2.status.is_game_failure());
    let post = report2
        .violations
        .iter()
        .find(|v| v.rule == "log_error" && v.detail.contains("post-settle detonation"))
        .expect("post-settle log_error must be reported");
    assert_eq!(post.phase.as_deref(), Some("run"));
}

/// Panic-during-settle twin: a game that panics inside the FIRST
/// (prelude) update still crashes the run (PlaytestStatus::Crash) —
/// suppression never swallows a crash.
#[test]
fn panic_during_settle_remains_crash() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    app.add_systems(bevy_app::Update, |loader: Res<SeLoader>| {
        if !loader.loaded {
            panic!("boot grenade (during the settle prelude)");
        }
    });
    let scenario = se_scenario(r#""settle_assets": true"#);
    let report = run_scenario(&mut app, &scenario).expect("run");
    match &report.status {
        PlaytestStatus::Crash {
            phase,
            message,
            location,
        } => {
            assert_eq!(phase, "prelude");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("boot grenade (during the settle prelude)")),
                "real panic payload missing: {message:?}"
            );
            assert!(
                location
                    .as_deref()
                    .is_some_and(|l| l.contains("settle.rs:")),
                "captured panic location missing: {location:?}"
            );
        }
        other => panic!("expected structured Crash, got {other:?}"),
    }
    let panic = report
        .violations
        .iter()
        .find(|v| v.rule == "panic")
        .expect("prelude panic finding must be preserved");
    assert_eq!(panic.phase.as_deref(), Some("prelude"));
}

#[test]
fn panic_during_recorded_run_reports_run_phase() {
    let _slot = common::run_slot();
    let mut app = se_app(false);
    app.add_systems(bevy_app::Update, || {
        panic!("recorded grenade");
    });
    let scenario = se_scenario("");
    let report = run_scenario(&mut app, &scenario).expect("run");
    match &report.status {
        PlaytestStatus::Crash {
            phase,
            message,
            location,
        } => {
            assert_eq!(phase, "run");
            assert!(
                message
                    .as_deref()
                    .is_some_and(|m| m.contains("recorded grenade")),
                "real panic payload missing: {message:?}"
            );
            assert!(
                location
                    .as_deref()
                    .is_some_and(|l| l.contains("settle.rs:")),
                "captured panic location missing: {location:?}"
            );
        }
        other => panic!("expected structured Crash, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Ordering: ensure applies at T1 (before settle)
// ---------------------------------------------------------------------------

/// Ensure-before-settle twin: the loader's barrier only opens when
/// the `SeGate` resource says so, and ONLY the T1 ensure patch opens
/// it. With settle, ensure applies inside the prelude (after its
/// first update, before the settle loop) — so the settle updates see
/// the open gate and finish quiet. If ensure were applied after
/// settle (or not at all), the barrier would never open and the
/// deadline would fire instead.
///
/// RED proof (mechanism neuter: the prelude's `if ensure_pending`
/// application block deleted — one clause): the gate never opened,
/// the settle phase hit the deadline (`settle_deadline` finding,
/// status Fail), and this twin FAILED at status Pass. Restored:
/// GREEN.
#[cfg(feature = "ensure")]
#[test]
fn ensure_applies_before_settle() {
    let _slot = common::run_slot();
    let scenario = se_scenario(
        r#""settle_assets": true,
           "ensure": {"entries":[{"name":"gate","op":{"resource":{
             "resource":"SeGate","value":{"open":true}}}}]}"#,
    );
    // The fixture starts with the gate CLOSED: only the ensure patch
    // opens it (the loader treats an ABSENT gate as open, a closed
    // one as closed — so the patch is load-bearing).
    let mut app = se_app(false);
    app.insert_resource(SeGate { open: false });
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "ensure must open the gate BEFORE the settle loop: {:?}",
        report.violations
    );
    assert!(
        report.ensured.is_some(),
        "seeded run echoes the ensured block"
    );
    let settle = report.settle.as_ref().expect("settle block present");
    assert_eq!(settle.outcome, bevy_playtest::report::SettleResult::Quiet);
    // The gate was closed during the prelude's FIRST update, so the
    // loader could not open at update 2 like pass B: at least one
    // settle loop update ran after the ensure application.
    assert!(settle.updates >= 2, "{}", settle.updates);
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "settle_deadline" || v.rule == "settle_failed"));
}

// ---------------------------------------------------------------------------
// Report compatibility
// ---------------------------------------------------------------------------

#[test]
fn settle_block_absent_for_plain_runs_and_old_json() {
    let _slot = common::run_slot();
    // Plain run: no settle phase, no settle key at all.
    let scenario = se_scenario("");
    let mut app = se_app(false);
    let report = run_scenario(&mut app, &scenario).expect("run");
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert_eq!(report.settle, None);
    // Old JSON (pre-field) deserializes with None: additive convention.
    let old = r#"{"schema_version":1,"status":"pass","violations":[],"metrics":{"input_count":0,"frame_count":1,"worst_frame_ms":0.0,"crash_detected":false},"frame_count":1,"tps":60,"simulated_duration_s":0.016,"wall_time_s":0.1,"action_log":[],"input_trace":[],"harness_mode":"in_process"}"#;
    let parsed: PlaytestReport = serde_json::from_str(old).expect("old report parses");
    assert_eq!(parsed.settle, None);
    // And the settle block round-trips with the documented shape.
    let outcome = bevy_playtest::report::SettleOutcome {
        ran: true,
        outcome: bevy_playtest::report::SettleResult::Quiet,
        updates: 5,
        deadline_s: 30.0,
        via_hook: true,
    };
    let back = serde_json::to_value(&outcome).expect("serializes");
    assert_eq!(back["ran"], serde_json::json!(true));
    assert_eq!(back["outcome"], serde_json::json!("quiet"));
    assert_eq!(back["updates"], serde_json::json!(5));
    assert_eq!(back["deadline_s"], serde_json::json!(30.0));
    assert_eq!(back["via_hook"], serde_json::json!(true));
}

// ---------------------------------------------------------------------------
// Captures during settle (screen feature): neither captured nor
// unfulfilled
// ---------------------------------------------------------------------------

#[cfg(feature = "screen")]
mod captures {
    use super::*;

    /// A message the fixture pings.
    #[derive(Message)]
    struct SePing;

    fn se_ping_app(while_loading: bool) -> App {
        let mut app = se_app(false);
        app.add_message::<SePing>();
        app.add_systems(
            bevy_app::Update,
            move |loader: Res<SeLoader>, mut writer: MessageWriter<SePing>| {
                let firing = if while_loading {
                    !loader.loaded
                } else {
                    loader.loaded
                };
                if firing {
                    writer.write(SePing);
                }
            },
        );
        app
    }

    fn se_capture_scenario(tag: &str) -> Scenario {
        se_scenario(&format!(
            r#""settle_assets": true,
               "captures": [{{ "on_event": "SePing", "tag": "{tag}" }}]"#
        ))
    }

    /// Ordering twin (R4): an on_event occurrence that happens ONLY
    /// during the unrecorded settle window is neither captured nor
    /// unfulfilled. The fixture pings on every update until its loader
    /// finishes — i.e. exclusively inside the settle prelude — so no
    /// recorded frame ever sees the event: no capture row, and the
    /// run-end audit must NOT blame the game with a
    /// `capture_unfulfilled` for a shot the harness chose not to take.
    ///
    /// RED proof (mechanism neuter: the settle-only branch of
    /// `watch_events` no longer marks `settle_fires` — one clause in
    /// src/discovery/captures.rs): the settle-era occurrence became
    /// invisible AND unrecorded, the audit reported
    /// `capture_unfulfilled` ("was armed but never written"), and this
    /// twin FAILED at the no-findings assertion. Restored: GREEN.
    #[test]
    fn on_event_during_settle_neither_captured_nor_unfulfilled() {
        let _slot = common::run_slot();
        let scenario = se_capture_scenario("settle_ping");
        let mut app = se_ping_app(true);
        let report = run_scenario(&mut app, &scenario).expect("run");
        assert_eq!(
            report.status,
            PlaytestStatus::Pass,
            "{:?}",
            report.violations
        );
        assert!(!report
            .violations
            .iter()
            .any(|v| v.rule == "capture_unfulfilled"));
        assert!(
            report.captures.is_empty(),
            "settle-era events are never photographed"
        );
    }

    /// Control: the same trigger observed on a RECORDED frame (the
    /// fixture pings after loading) IS chased — in this renderless app
    /// the request cannot land, so the run-end audit reports
    /// `capture_unfulfilled` naming the observed-fire wording (never
    /// "never written"). Proves the audit skip above is not blanket.
    #[test]
    fn control_on_event_after_settle_is_observed_and_chased() {
        let _slot = common::run_slot();
        let scenario = se_capture_scenario("post_settle_ping");
        let mut app = se_ping_app(false);
        let report = run_scenario(&mut app, &scenario).expect("run");
        let finding = report
            .violations
            .iter()
            .find(|v| v.rule == "capture_unfulfilled")
            .expect("a post-settle on_event must be observed and chased");
        assert!(
            !finding.detail.contains("never written"),
            "must chase the observed fire (observed-count or dispatch wording), \
             never claim 'never written': {}",
            finding.detail
        );
    }
}

// ---------------------------------------------------------------------------
// Harness-resource invisibility (digest/census contract, r2 R6)
// ---------------------------------------------------------------------------

/// The `ReplayPass` and `PlaytestSettleReady` resources must be
/// invisible to the broadened state digest: inserting them (pass B +
/// an already-ready hook) must not shift entity/archetype counts or
/// the reflected-resource walk in ANY frame, compared to the same run
/// without them. The fixture is deliberately STATIC (no pass-keyed
/// loader — pass A/B load asymmetry is exactly what settle exists to
/// erase, so the loader fixture is the wrong instrument here).
#[test]
fn settle_resources_are_digest_invisible() {
    let _slot = common::run_slot();
    let scenario = se_scenario(r#""record_digest": true"#);
    let static_app = || {
        let mut app = se_app(false);
        app.world_mut().remove_resource::<SeLoader>();
        app
    };
    let mut app = static_app();
    let r1 = run_scenario(&mut app, &scenario).expect("run");
    // Same game, but the harness resources pre-inserted (pass B + a
    // ready hook) BEFORE the run — also proves a pre-inserted label
    // survives `run_scenario`'s insert-if-absent.
    let mut app2 = static_app();
    app2.insert_resource(ReplayPass(Pass::B));
    PlaytestSettleReady::mark_ready(app2.world_mut());
    let r2 = run_scenario(&mut app2, &scenario).expect("run");
    assert_eq!(
        r1.state_digest, r2.state_digest,
        "the digest must not see the harness resources"
    );
    // Capability-census equality: the
    // census's reflected-gameplay-types count must not move either —
    // the resources are excluded by the same engine/harness path
    // filter, and neither registration nor presence may change it.
    let census = |r: &PlaytestReport| {
        r.capability_census
            .as_ref()
            .expect("census attached to every completed run")
            .clone()
    };
    assert_eq!(
        census(&r1),
        census(&r2),
        "the capability census must not see the harness resources"
    );
    assert_eq!(r1.frame_count, r2.frame_count);
    // Non-settle scenario: no settle block either way.
    assert_eq!(r1.settle, None);
    assert_eq!(r2.settle, None);
}

// ---------------------------------------------------------------------------
// Lint twins: every hard reject (and the allowed primary combo)
// ---------------------------------------------------------------------------

fn lint_rejects(extra: &str, needle: &str) {
    let scenario = se_scenario(extra);
    let err = bevy_playtest::scenario::validate_scenario(&scenario)
        .expect_err("must reject")
        .to_string();
    assert!(err.contains(needle), "rejection must name the cause: {err}");
}

#[test]
fn lint_twins_hard_rejects() {
    // settle + !simulated_time
    let mut s = se_scenario(r#""settle_assets": true"#);
    s.simulated_time = false;
    let err = bevy_playtest::scenario::validate_scenario(&s)
        .expect_err("settle requires simulated_time")
        .to_string();
    assert!(err.contains("requires simulated_time"), "{err}");
    // deadline present while settle false
    lint_rejects(r#""settle_deadline_s": 10.0"#, "requires settle_assets");
    // deadline bounds
    lint_rejects(
        r#""settle_assets": true, "settle_deadline_s": 0.0"#,
        "finite and > 0",
    );
    lint_rejects(
        r#""settle_assets": true, "settle_deadline_s": -1.0"#,
        "finite and > 0",
    );
    lint_rejects(
        r#""settle_assets": true, "settle_deadline_s": 301.0"#,
        "exceeds the maximum",
    );
    let mut nan = se_scenario(r#""settle_assets": true"#);
    nan.settle_deadline_s = Some(f64::NAN);
    let err = bevy_playtest::scenario::validate_scenario(&nan)
        .expect_err("NaN deadline rejects")
        .to_string();
    assert!(err.contains("finite and > 0"), "{err}");
    // settle + schedule_shuffle_seed
    lint_rejects(
        r#""settle_assets": true, "schedule_shuffle_seed": 7"#,
        "schedule_shuffle_seed",
    );
}

/// verify_replay is rejected even when combined with settle_assets and
/// record_digest: withdrawal has no exceptions.
#[test]
fn lint_rejects_verify_replay_with_settle_and_friends() {
    let scenario =
        se_scenario(r#""settle_assets": true, "verify_replay": true, "record_digest": true"#);
    let err = bevy_playtest::scenario::validate_scenario(&scenario)
        .expect_err("verify_replay must be rejected");
    assert!(
        matches!(err, bevy_playtest::scenario::ScenarioError::Rejected(_)),
        "must be the Rejected variant: {err:?}"
    );
    assert!(err.to_string().contains("withdrawn"), "{err}");
}
