//! Runtime twins for the on_event capture trigger (fast-follow to
//! the walkthrough build). Litmus-first doctrine: committed RED
//! against the current tree (on_event rejects at load naming the
//! fast-follow), turning GREEN when the mechanism lands.
//!
//! Mechanism contract (locked memo
//! `.local/design-captures-onevent-fastfollow.md`, review rounds
//! 1-2):
//! - M1-GENERIC: short name resolved at LOAD against registered
//!   `Messages<T>` wrapper component names; detection = the
//!   wrapper resource entity's change-tick delta, polled once per
//!   driver frame at the established post-update recorder slot
//!   (after `message_update_system`); cleared-but-bumped ticks
//!   count (clear never rolls ticks back). The tick-delta poll is
//!   the ONLY observable — buffer state is off-contract.
//! - One occurrence per frame (same-frame multi-sends coalesce;
//!   documented v1 gap).
//! - settle_frames applies after each occurrence; requested_frame
//!   stamps the settle frame; multi-fire mirrors on_transition.
//! - Never-written armed event => run-end capture_unfulfilled
//!   finding naming tag AND short name (the T8 reserved slot).
//! - Unresolvable short name => loud load-time rejection, typo
//!   wording; masked names => distinct count-diagnostic wording.

use bevy::app::PluginsState;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy_playtest::run_scenario;

use crate::common;

fn gpu_tests_skipped() -> bool {
    std::env::var_os("BEVY_PLAYTEST_TEST_SKIP_GPU").is_some()
}

fn software_adapter(app: &App) -> bool {
    let info = app
        .world()
        .get_resource::<bevy::render::renderer::RenderAdapterInfo>()
        .unwrap_or_else(|| {
            panic!(
                "RenderAdapterInfo absent after warm-up: the software-adapter \
                 skip check is broken — refusing to guess"
            )
        });
    info.device_type == wgpu_types::DeviceType::Cpu
}

fn warm_up_plugins(app: &mut App) {
    while matches!(app.plugins_state(), PluginsState::Adding) {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    if matches!(app.plugins_state(), PluginsState::Ready) {
        app.finish();
        app.cleanup();
    }
}

fn gpu_app(setup: impl FnOnce(&mut App) + Send + Sync + 'static) -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .set(bevy::window::WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>()
            .disable::<bevy::log::LogPlugin>(),
    );
    setup(&mut app);
    app
}

fn scenario_with_captures(json: &str) -> bevy_playtest::scenario::Scenario {
    let s = format!(r#"{{"bot":{{"type":"explorer","seed":7}},"duration_s":1.0,"tps":60,{json}}}"#);
    serde_json::from_str(&s).expect("scenario parses")
}

// ---------------------------------------------------------------------------
// T-EVENT-1: registered message fired at frame N -> capture lands
// ---------------------------------------------------------------------------

/// The headline twin: an event message written at a deterministic
/// frame must land a capture whose requested_frame is the settle
/// frame. Assert LANDED outright (never landed||finding) — P2's
/// locked construction: the fixture fires the message once and
/// the twin trusts tick history alone, no buffer-state peeking.
#[test]
fn event_fired_at_frame_lands_capture() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_message::<ObjectiveWon>();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.8, 0.1, 0.1), Vec2::new(200.0, 100.0)),
                Transform::from_xyz(0.0, 0.0, 0.0),
            ));
        });
        // Fire the message at a deterministic mid-run frame.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut writer: bevy_ecs::prelude::MessageWriter<ObjectiveWon>| {
                if state.frame == 30 {
                    writer.write(ObjectiveWon);
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario =
        scenario_with_captures(r#""captures":[{ "on_event": "ObjectiveWon", "tag": "won" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().any(|c| c.tag == "won");
    assert!(
        landed,
        "T-EVENT-1: the capture must LAND outright — landed||finding \
         is forbidden. violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
    if let Some(row) = report.captures.iter().find(|c| c.tag == "won") {
        // requested_frame stamps the settle frame EXACTLY (settle
        // 0, dispatch is same-tick and queue-empty, so a capture
        // whose poll moves ANYWHERE but after app.update() goes
        // RED here: a poll-before-update mutant would stamp 31,
        // a poll-before-writers mutant never fires at all —
        // round-3 F4: pin the slot, not just presence).
        assert_eq!(
            row.requested_frame, 30,
            "requested_frame must stamp the FIRE frame exactly (settle 0, \
             single capture, empty queue — the poll slot is part of the \
             frozen poll invariant)",
        );
    }
}

/// The game's message type: `Message` derive only — the locked
/// mechanism requires NO Reflect on the event type (M1-GENERIC,
/// probe-verified).
#[derive(bevy_ecs::prelude::Message)]
struct ObjectiveWon;

// ---------------------------------------------------------------------------
// T-EVENT-2: never-written event -> capture_unfulfilled (the T8 slot)
// ---------------------------------------------------------------------------

/// An ARMED event (registered, resolvable at load) that is never
/// written across the whole run must surface as a
/// capture_unfulfilled finding naming BOTH the tag and the event
/// short name — absence never means fine. The mutant half of the
/// reserved slot: a suppress-finding implementation fails RED.
#[test]
fn never_written_event_is_a_gating_finding() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_message::<ObjectiveWon>();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.8, 0.1, 0.1), Vec2::new(200.0, 100.0)),
                Transform::from_xyz(0.0, 0.0, 0.0),
            ));
        });
        // No writer: the event never fires.
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario =
        scenario_with_captures(r#""captures":[{ "on_event": "ObjectiveWon", "tag": "phantom" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().any(|c| c.tag == "phantom");
    assert!(
        !landed,
        "the event never fired: nothing may land (a landed PNG here \
         would be false evidence)"
    );
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "capture_unfulfilled" && v.detail.contains("phantom"));
    assert!(
        finding.is_some(),
        "T-EVENT-2 (the reserved T8 slot): a never-written armed \
         event MUST surface as capture_unfulfilled naming the tag — \
         silence is forbidden. violations: {:?}",
        report.violations
    );
    let detail = finding.expect("checked").detail.to_string();
    assert!(
        detail.contains("ObjectiveWon"),
        "the finding must name the EVENT SHORT NAME, got: {detail}"
    );
}

// ---------------------------------------------------------------------------
// T-EVENT-3: multi-fire — every occurrence lands
// ---------------------------------------------------------------------------

/// The event fires twice (frames 30 and 45); both occurrences must
/// land (multi-fire mirrors on_transition; occurrences
/// disambiguate by settle/requested frame). Queue discipline
/// (FIFO, one-in-flight, queue-pop-by-position) already generalizes
/// from the phase-1 twins — this twin pins occurrences->rows.
#[test]
fn event_fires_twice_both_occurrences_land() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_message::<ObjectiveWon>();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.8, 0.1, 0.1), Vec2::new(200.0, 100.0)),
                Transform::from_xyz(0.0, 0.0, 0.0),
            ));
        });
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut writer: bevy_ecs::prelude::MessageWriter<ObjectiveWon>| {
                if [30u64, 45].contains(&state.frame) {
                    writer.write(ObjectiveWon);
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario =
        scenario_with_captures(r#""captures":[{ "on_event": "ObjectiveWon", "tag": "twice" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().filter(|c| c.tag == "twice").count();
    assert_eq!(
        landed, 2,
        "T-EVENT-3: BOTH occurrences must land (got {landed}); misses \
         must be loud findings, never silent. captures: {:?}, violations: {:?}",
        report.captures, report.violations
    );
    let distinct: std::collections::HashSet<u64> = report
        .captures
        .iter()
        .filter(|c| c.tag == "twice")
        .map(|c| c.requested_frame)
        .collect();
    assert_eq!(
        distinct.len(),
        2,
        "occurrences disambiguate by requested (settle) frame"
    );
}

// ---------------------------------------------------------------------------
// T-EVENT-5 (truthfulness): residue disclosure + clean-run purity
// ---------------------------------------------------------------------------

/// R2-1 twin form applied to events: a clean multi-fire run has
/// status Pass and ZERO capture findings. (Residue/queued
/// disclosure twins already generalize from phase 1; the event
/// side must not reintroduce them.)
#[test]
fn clean_event_run_is_pass_with_zero_capture_findings() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_message::<ObjectiveWon>();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.8, 0.1, 0.1), Vec2::new(200.0, 100.0)),
                Transform::from_xyz(0.0, 0.0, 0.0),
            ));
        });
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut writer: bevy_ecs::prelude::MessageWriter<ObjectiveWon>| {
                if [20u64, 50].contains(&state.frame) {
                    writer.write(ObjectiveWon);
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario =
        scenario_with_captures(r#""captures":[{ "on_event": "ObjectiveWon", "tag": "clean" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    assert_eq!(
        report.captures.iter().filter(|c| c.tag == "clean").count(),
        2,
        "both occurrences land"
    );
    let capture_findings: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule.as_str().starts_with("capture"))
        .map(|v| v.rule.as_str())
        .collect();
    assert!(
        capture_findings.is_empty(),
        "T-EVENT-5: a clean run admits zero capture findings, got \
         {capture_findings:?}"
    );
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "capture machinery never flips a pass by itself (verdict \
         isolation)"
    );
}
