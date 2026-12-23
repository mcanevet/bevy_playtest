//! Phase-1 runtime twins for the capture/walkthrough build: the
//! frame+settle trigger path, the camera-retarget capture
//! contract, persistence (run-indexed outdirs), the
//! `capture_unfulfilled` evidence finding, and verdict
//! isolation. Litmus-first doctrine: each twin was written RED
//! against the stub before the mechanism landed.
//!
//! GPU-needing twins follow the screen_liveness suite's
//! discipline: self-skip on `BEVY_PLAYTEST_TEST_SKIP_GPU` and
//! on software adapters (readback content unfaithful there).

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
    serde_json::from_str(&s).unwrap()
}

// ---------------------------------------------------------------------------
// T8: unfulfilled captures are a GATING finding, never silence
// ---------------------------------------------------------------------------

/// A frame capture that CANNOT fulfill (authored frame sits past
/// the run's tick budget — the runtime pair of the load-time
/// rejection: validation catches authored-past-end, but the
/// same finding must exist at RUN END for every capture that
/// armed but never landed, e.g. readback racing exit). The
/// headline contract: an authored capture that does not land
/// produces a `capture_unfulfilled` violation and FAILS the run
/// (D6a: evidence contract, not content tripwire).
#[test]
fn never_landing_capture_is_a_gating_finding() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    // Camera present, NO sprite: the capture dispatch machinery
    // may or may not exist; the CONTRACT under test is the
    // finding, so this run has an authored capture at a valid
    // frame and the engine must either land it or report
    // capture_unfulfilled — never silence.
    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });

    let scenario = scenario_with_captures(r#""captures":[{ "frame": 5, "tag": "five" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = !report.captures.is_empty();
    let has_finding = report
        .violations
        .iter()
        .any(|v| v.rule == "capture_unfulfilled");
    assert!(
        landed != has_finding,
        "exactly one of landed-or-finding must hold: landed={landed}, \
         finding={has_finding}, violations={:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
    if has_finding {
        assert_ne!(
            report.status,
            bevy_playtest::report::PlaytestStatus::Pass,
            "capture_unfulfilled is a GATING finding (D6a)"
        );
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == "capture_unfulfilled" && v.detail.contains("five")),
            "the finding must name the tag"
        );
    }
}

// ---------------------------------------------------------------------------
// T2: verdict isolation (digests never flip pass/fail)
// ---------------------------------------------------------------------------

/// Whatever lands in `report.captures`, the run's STATUS must be
/// decided by the oracles alone: a run with zero violations and
/// N landed captures PASSES (capture machinery cannot introduce
/// a failure except via its OWN finding rules — tripwire and
/// capture_unfulfilled).
#[test]
fn landed_captures_never_flip_a_pass_by_themselves() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.8, 0.1, 0.1), Vec2::new(200.0, 100.0)),
                Transform::from_xyz(0.0, 0.0, 0.0),
            ));
        });
    });

    let scenario = scenario_with_captures(r#""captures":[{ "frame": 10, "tag": "scene" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    // Capture outcomes must be EXACTLY one of:
    // (a) landed, no capture findings, status Pass;
    // (b) not landed, capture_unfulfilled finding, status Fail.
    let landed = !report.captures.is_empty();
    let capture_findings: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule.as_str().starts_with("capture"))
        .map(|v| v.rule.as_str())
        .collect();
    if landed {
        assert_eq!(
            capture_findings,
            Vec::<&str>::new(),
            "a landed capture on a clean scene emits no capture findings"
        );
        assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    } else {
        assert_eq!(
            capture_findings,
            vec!["capture_unfulfilled"],
            "a non-landed capture must be exactly capture_unfulfilled"
        );
    }
}

// ---------------------------------------------------------------------------
// T5: teardown race — a capture armed at the run's last frames
// still lands (finish-path drain), or is reported unfulfilled;
// never vanishes.
// ---------------------------------------------------------------------------

#[test]
fn last_frame_capture_flushes_or_reports() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });

    // duration 1.0s @ 60tps = 60 ticks; frame 58 leaves 2 ticks
    // for dispatch + readback — the quirk-B race zone.
    let scenario = scenario_with_captures(r#""captures":[{ "frame": 58, "tag": "last-breath" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().any(|c| c.tag == "last-breath");
    let finding = report
        .violations
        .iter()
        .any(|v| v.rule == "capture_unfulfilled" && v.detail.contains("last-breath"));
    assert!(
        landed || finding,
        "the last-frame capture must either land or be reported unfulfilled; \
         vanishing is the quirk-B trap. landed={landed}, finding={finding}, \
         violations={:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// T9: run-indexed outdirs — two runs of the same scenario both
// survive, distinct directories; a rerun never touches the
// previous run's files.
// ---------------------------------------------------------------------------

#[test]
fn reruns_keep_both_runs_files() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();
    let root = std::env::temp_dir().join(format!(
        "bp-t9-outdirs-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let scenario = scenario_with_captures(&format!(
        r#""captures":[{{ "frame": 10, "tag": "persist" }}],
           "captures_root": "{}""#,
        root.display()
    ));

    // Fresh App per run (the harness registers its own systems on
    // the App; a second run_scenario on the same App would
    // double-register ordering constraints — the verification-
    // depth suite's two-App precedent).
    let mut app1 = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app1);
    let mut app2 = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app2);
    if software_adapter(&app1) || software_adapter(&app2) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let report1 = run_scenario(&mut app1, &scenario).expect("run 1 completes");
    let report2 = run_scenario(&mut app2, &scenario).expect("run 2 completes");

    // The chosen run indices must differ and both directories
    // must exist with identical structure (run-indexed, not
    // overwritten). If run 1 landed its capture, run 2 must
    // land in a DIFFERENT directory and both files must exist.
    let d1 = report1
        .captures
        .first()
        .map(|c| c.outdir.as_ref().expect("outdir recorded"))
        .map(std::path::PathBuf::from);
    let d2 = report2
        .captures
        .first()
        .map(|c| c.outdir.as_ref().expect("outdir recorded"))
        .map(std::path::PathBuf::from);
    if let (Some(d1), Some(d2)) = (&d1, &d2) {
        assert_ne!(d1, d2, "reruns must take distinct run-indexed dirs");
        assert!(d1.is_dir() && d2.is_dir(), "both run dirs must survive");
        let png1 = d1.join("persist_10.png");
        let png2 = d2.join("persist_10.png");
        assert!(
            png1.exists() && png2.exists(),
            "both runs' PNGs must survive: {png1:?} {png2:?}"
        );
        let m1 = d1.join("captures.json");
        let m2 = d2.join("captures.json");
        assert!(m1.exists() && m2.exists(), "both manifests must survive");
    } else {
        // On a hardware adapter with captures authored, a landed-nowhere
        // run is the silent-vanish trap (D6a): no soft skip — T5/T8
        // pin the finding contract, this twin pins the FILES, and a
        // skip here would let an overwrite-in-place mutant pass.
        panic!(
            "expected both runs to land captures and record outdirs; \
             got {:?} and {:?}",
            d1, d2
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// T3-flavored content twin: the camera-retarget contract means
// a 3D-primary game (Camera3d ONLY) still produces captures.
// The old probe design would never fire here; the retarget
// design must. Pins the load-bearing G1 fix.
// ---------------------------------------------------------------------------

#[test]
fn camera3d_game_captures_via_retarget_contract() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera3d::default());
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(r#""captures":[{ "frame": 10, "tag": "three-dee" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().any(|c| c.tag == "three-dee");
    let finding = report
        .violations
        .iter()
        .any(|v| v.rule == "capture_unfulfilled" && v.detail.contains("three-dee"));
    assert!(
        landed || finding,
        "Camera3d game: capture must land via the retarget contract or be \
         reported unfulfilled — never vanish (the G1 regression pin)."
    );
    if landed {
        // Verdict isolation reminder: landing changes nothing.
        assert!(!report
            .violations
            .iter()
            .any(|v| v.rule == "capture_unfulfilled"));
    }
}

// ---------------------------------------------------------------------------
// Negative pin: no renderer ⇒ no capture findings, no crash, no
// outdir allocation (the feature family composes with renderless
// games — same gate doctrine as screen_liveness attachment).
// ---------------------------------------------------------------------------

#[test]
fn renderless_app_leaves_captures_silent_not_failing() {
    let _slot = common::run_slot();

    let mut app = App::new();
    bevy_playtest::report::__internal::ensure_global_subscriber();
    app.add_systems(
        Update,
        |mut q: Query<&mut bevy_transform::prelude::Transform>| {
            for mut t in q.iter_mut() {
                t.translation.x += 1.0;
            }
        },
    );
    app.world_mut()
        .spawn(bevy_transform::prelude::Transform::default());

    let scenario = scenario_with_captures(r#""captures":[{ "frame": 5, "tag": "five" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    // No render sub-app: the capture engine cannot exist. The run
    // must not fail for missing evidence IT could never collect —
    // BUT an authored capture that can never fire must not silently
    // pass either: this is the engine-absence boundary, surfaced as
    // capture_unfulfilled (the "render device absent" why of D6a).
    let finding = report
        .violations
        .iter()
        .find(|v| v.rule == "capture_unfulfilled");
    let finding = finding.expect(
        "an authored capture with no renderer must be reported as \
         capture_unfulfilled naming the tag, never silence (D6a)",
    );
    assert!(finding.detail.contains("five"));
}

// ---------------------------------------------------------------------------
// T3-flavored tripwire twin: a camera rendering NOTHING (clear
// color only) trips the >99%-clear-color tripwire GATING unless the
// author opted out with expect_clear.
// ---------------------------------------------------------------------------

#[test]
fn clear_only_capture_trips_tripwire_unless_opted_out() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    // One opted-in capture (must trip: nothing is drawn), one
    // opted-out capture (must not trip).
    let scenario = scenario_with_captures(
        r#""captures":[
            { "frame": 10, "tag": "empty-view" },
            { "frame": 20, "tag": "faded-out", "expect_clear": true }
        ]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let trip = report
        .violations
        .iter()
        .any(|v| v.rule == "capture_clear_trap" && v.detail.contains("empty-view"));
    let opted_ok = !report
        .violations
        .iter()
        .any(|v| v.rule == "capture_clear_trap" && v.detail.contains("faded-out"));
    // The trap finding must have fired for the opted-in capture.
    assert!(trip, "a >99% clear-color capture must trip the trap");
    assert!(opted_ok, "expect_clear opts the capture out of the trap");
    if trip {
        assert_ne!(
            report.status,
            bevy_playtest::report::PlaytestStatus::Pass,
            "capture_clear_trap is GATING (D5)"
        );
    }
}

// ---------------------------------------------------------------------------
// T7: manifest determinism — two runs of the same scenario produce
// byte-identical manifests with digest and tripwire_status masked
// (the run-index segment differs; it is NOT part of the manifest
// file). Landing-frame masking is NOT required by the twin since
// landing is a per-run fact; the memo masks only digest +
// tripwire_status.
// ---------------------------------------------------------------------------

#[test]
fn reruns_produce_equivalent_manifests() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let root = std::env::temp_dir().join(format!(
        "bp-t7-manifest-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let scenario = scenario_with_captures(&format!(
        r#""captures":[{{ "frame": 10, "tag": "steady" }}],
           "captures_root": "{}""#,
        root.display()
    ));

    // Fresh App per run (see reruns_keep_both_runs_files).
    let mut app1 = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app1);
    let mut app2 = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app2);
    if software_adapter(&app1) || software_adapter(&app2) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let report1 = run_scenario(&mut app1, &scenario).expect("run 1");
    let report2 = run_scenario(&mut app2, &scenario).expect("run 2");

    let dir1 = report1
        .captures
        .first()
        .and_then(|c| c.outdir.as_deref().map(std::path::PathBuf::from));
    let dir2 = report2
        .captures
        .first()
        .and_then(|c| c.outdir.as_deref().map(std::path::PathBuf::from));
    if let (Some(d1), Some(d2)) = (&dir1, &dir2) {
        let m1 = std::fs::read_to_string(d1.join("captures.json")).unwrap();
        let m2 = std::fs::read_to_string(d2.join("captures.json")).unwrap();
        // Mask digest fields before comparing (NG-2/TRINC).
        let mask = |s: &str| -> serde_json::Value {
            let mut v: serde_json::Value = serde_json::from_str(s).unwrap();
            if let Some(rows) = v.get_mut("captures").and_then(|c| c.as_array_mut()) {
                for row in rows.iter_mut() {
                    row["digest"] = serde_json::Value::Null;
                    row["tripwire_status"] = serde_json::Value::Null;
                }
            }
            v
        };
        assert_eq!(
            mask(&m1),
            mask(&m2),
            "manifests must be equivalent modulo digest+tripwire_status"
        );
    } else {
        panic!(
            "expected both runs to land captures and record outdirs; \
             got {:?} and {:?}",
            dir1, dir2
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// T10: crash-partial persistence — captures that landed BEFORE a
// mid-run panic survive to the outdir (finish() runs outside the
// panic boundary).
// ---------------------------------------------------------------------------

#[test]
fn captures_before_panic_survive() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let root = std::env::temp_dir().join(format!(
        "bp-t10-crash-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
        // Panics at frame 30: the frame-10 capture must have landed
        // long before and survive the crash.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>| {
                if state.frame == 30 {
                    panic!("scripted mid-run crash");
                }
            },
        );
    });

    let scenario = scenario_with_captures(&format!(
        r#""captures":[{{ "frame": 10, "tag": "pre-crash" }}],
           "captures_root": "{}""#,
        root.display()
    ));
    let report = run_scenario(&mut app, &scenario).expect("crash run still returns a report");

    let outdir = report
        .captures
        .iter()
        .find(|c| c.tag == "pre-crash")
        .and_then(|c| c.outdir.clone())
        .expect("the pre-crash capture must be attached to the crash report");
    assert!(
        std::path::PathBuf::from(&outdir)
            .join("pre-crash_10.png")
            .exists(),
        "the pre-crash PNG must survive the panic (T10)"
    );
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// T4 (quirk-A serialization, v1 surface): adjacent-frame captures
// queue behind the one-in-flight readback without dropping. A
// capture at frame 10 lands 1-2 ticks later (GPU readback); the
// frame-11 capture's request must WAIT (sticky retry) and still
// land — never be silently dropped by the one-in-flight discipline.
// Same-SETTLED-frame entries are rejected at validation (T1);
// adjacent frames are the legal compression of the same hazard.
// ---------------------------------------------------------------------------

#[test]
fn adjacent_frame_captures_queue_without_dropping() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    // Frames 10 and 11: the second request fires while the first
    // readback may still be in flight. Both must land.
    let scenario = scenario_with_captures(
        r#""captures":[
            { "frame": 10, "tag": "lead" },
            { "frame": 11, "tag": "trail" }
        ]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed_lead = report.captures.iter().any(|c| c.tag == "lead");
    let landed_trail = report.captures.iter().any(|c| c.tag == "trail");
    let unfulfilled: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "capture_unfulfilled")
        .map(|v| v.rule.as_str())
        .collect();
    // Either both land (queueing worked), or the miss is reported
    // loudly — but a landed lead with a VANISHED trail is the
    // one-in-flight drop this twin exists to kill.
    assert!(
        (landed_lead && landed_trail) || !unfulfilled.is_empty(),
        "adjacent captures must both land (queue behind the one-in-flight \
         slot) or be reported unfulfilled — never vanish. lead={landed_lead}, \
         trail={landed_trail}, violations={:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
    if landed_lead && landed_trail {
        assert_eq!(unfulfilled, Vec::<&str>::new());
    }
}

// ---------------------------------------------------------------------------
// T11: the walkthrough doc — the build's named goal. A landed
// capture must yield walkthrough.md referring to the PNG that
// actually persisted, on the authored timeline.
// ---------------------------------------------------------------------------

#[test]
fn walkthrough_doc_names_landed_pngs() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let root = std::env::temp_dir().join(format!(
        "bp-t11-doc-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let scenario = scenario_with_captures(&format!(
        r#""captures":[
            {{ "frame": 10, "tag": "opening", "caption": "The first moment." }},
            {{ "frame": 40, "tag": "closing" }}
        ],
           "captures_root": "{}""#,
        root.display()
    ));

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            // Real content on screen: a colored sprite (the
            // established no-asset-IO pattern in this suite). An
            // EMPTY scene is 100% clear color — the trap would
            // correctly trip there; this twin asserts the trap
            // stays QUIET on genuine content.
            commands.spawn(bevy::sprite::Sprite::from_color(
                Color::srgb(0.9, 0.6, 0.1),
                Vec2::new(400.0, 240.0),
            ));
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let outdir = report
        .captures
        .first()
        .and_then(|c| c.outdir.as_deref().map(std::path::PathBuf::from))
        .expect("captures landed and recorded an outdir");

    let doc = std::fs::read_to_string(outdir.join("walkthrough.md"))
        .expect("walkthrough.md exists when captures landed");
    // Header, ordered sections, captions, image refs that point
    // at PNGs that EXIST on disk.
    assert!(doc.contains("# Walkthrough"), "doc header: {doc}");
    assert!(
        doc.find("## opening").unwrap() < doc.find("## closing").unwrap(),
        "sections follow the authored timeline (opening before closing)"
    );
    assert!(doc.contains("The first moment."), "caption carried: {doc}");
    for (tag, frame) in [("opening", 10), ("closing", 40)] {
        let png = format!("{tag}_{frame}.png");
        assert!(
            doc.contains(&format!("![{tag}](./{png})")),
            "doc refers to {png}"
        );
        assert!(
            std::fs::metadata(outdir.join(&png)).is_ok(),
            "{png} exists on disk"
        );
    }
    // No clear-trap noise on real renders.
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "capture_clear_trap"),
        "healthy Camera2d captures do not trip the clear trap"
    );
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// Round-1 review findings (implementation review, PR #182): three
// blocking bugs reproduced RED before the fixes. The twins below
// are the permanent guards — the reviewer's empirical probes
// converted, per the litmus amendment request.
// ---------------------------------------------------------------------------

/// Flip resource for on_transition twins (test-crate-local so the
/// reflection surface includes it).
#[derive(bevy_ecs::prelude::Resource, Debug, bevy_reflect::Reflect)]
#[reflect(Resource, no_auto_register)]
struct FlipCounter(u32);

fn register_flip_counter(app: &mut App) {
    app.init_resource::<bevy_ecs::reflect::AppTypeRegistry>();
    {
        let registry = app
            .world_mut()
            .resource_mut::<bevy_ecs::reflect::AppTypeRegistry>();
        let mut reg = registry.0.write();
        reg.register::<FlipCounter>();
    }
    app.insert_resource(FlipCounter(0));
}

/// B1 hardened pin (review round-1): a Camera3D-only game MUST
/// land authored captures — the either-or assertion of the G1 pin
/// passed vacuously when the rig's Camera2d-gated observer never
/// spawned and the capture vanished. This twin asserts LANDED on
/// a scene with drawable 3D content.
#[test]
fn camera3d_capture_must_actually_land() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera3d::default());
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(r#""captures":[{ "frame": 10, "tag": "three-dee" }]"#);
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().any(|c| c.tag == "three-dee");
    assert!(
        landed,
        "Camera3d game: the capture must LAND via the retarget contract — the \
         either-or form of the G1 pin let the Camera2d-observer gap pass \
         vacuously. violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "capture_unfulfilled"),
        "a landed capture admits no unfulfilled finding (verdict isolation)"
    );
}

/// B2 (D5a multi-fire + evidence honesty): a transition capture
/// fires on EVERY occurrence; each occurrence's PNG must survive.
/// Mid-run landings were destroyed by the re-arm step.
#[test]
fn transition_capture_multi_fire_occurrences_survive() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        register_flip_counter(app);
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
        // Three flips: frames 15, 25, 35.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut f: ResMut<FlipCounter>| {
                if [15u64, 25, 35].contains(&state.frame) {
                    f.0 += 1;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(
        r#""captures":[{ "on_transition": { "resource": "FlipCounter" }, "tag": "flips" }]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().filter(|c| c.tag == "flips").count();
    let unfulfilled: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "capture_unfulfilled" && v.detail.contains("flips"))
        .map(|v| v.rule.as_str())
        .collect();
    // Either every occurrence lands, or the misses are LOUD AND
    // TRUTHFUL (never "never observed" — the transitions fired).
    let lying_never_observed = report
        .violations
        .iter()
        .any(|v| v.rule == "capture_unfulfilled" && v.detail.contains("never observed"));
    assert!(
        (landed >= 3 && unfulfilled.is_empty())
            || (!unfulfilled.is_empty() && !lying_never_observed),
        "three transition occurrences must land as three captures (D5a) or \
         be reported unfulfilled with a truthful why — got {landed} landed, \
         violations {:?}",
        report
            .violations
            .iter()
            .map(|v| &v.rule)
            .collect::<Vec<_>>()
    );
    assert!(
        !lying_never_observed,
        "the audit must never claim a fired-and-landed transition was \
         'never observed' (B2: false evidence is worse than silence)"
    );
}

/// B3 (queue wipe): two rapid transitions of the same spec queue
/// two occurrences; dispatching the first must not destroy the
/// second.
#[test]
fn rapid_transitions_queue_both_occurrences() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        register_flip_counter(app);
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
        // Back-to-back flips: frames 15 and 16.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut f: ResMut<FlipCounter>| {
                if [15u64, 16].contains(&state.frame) {
                    f.0 += 1;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(
        r#""captures":[{ "on_transition": { "resource": "FlipCounter" }, "tag": "wipee" }]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report.captures.iter().filter(|c| c.tag == "wipee").count();
    let lying_never_observed = report.violations.iter().any(|v| {
        v.rule == "capture_unfulfilled"
            && v.detail.contains("wipee")
            && v.detail.contains("never observed")
    });
    assert!(
        landed >= 2 || !lying_never_observed,
        "two queued occurrences must both land (or miss loudly with a \
         truthful why) — got {landed} landed"
    );
    if landed >= 1 {
        assert!(
            !lying_never_observed,
            "the audit must never claim 'never observed' when occurrences \
             fired (B3 false-evidence)"
        );
    }
}

/// R3-1 (round-3 review): the QUEUED occurrence must be
/// disclosed at finish. The wire's one-in-flight limit strands a
/// late transition occurrence in queued_fires (observed, never
/// dispatched); the fix's doc comment promises "misses surface as
/// InFlight/queued findings" but finish() audited only slots -
/// the queued half was unimplemented and the miss was SILENT.
/// Blocker AT the late flip (frame 59) is the inverse race of the
/// contention twin (blocker at 50 lets the wire free; at 59 the
/// queue strand is deterministic on the same hardware).
#[test]
fn queued_occurrence_miss_is_disclosed_not_erased() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        register_flip_counter(app);
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn(bevy::sprite::Sprite::from_color(
                Color::srgb(0.2, 0.7, 0.9),
                Vec2::new(400.0, 240.0),
            ));
        });
        // Flips at 15 and 59; the frame capture AT 59 occupies
        // the wire at the very tick the second flip fires, so
        // the occurrence queues and the run ends before it can
        // ever dispatch.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut f: ResMut<FlipCounter>| {
                if [15u64, 59].contains(&state.frame) {
                    f.0 += 1;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(
        r#""captures":[
            { "on_transition": { "resource": "FlipCounter" }, "tag": "tailflips" },
            { "frame": 59, "tag": "blocker" }
        ]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed_tailflips = report
        .captures
        .iter()
        .filter(|c| c.tag == "tailflips")
        .count();
    assert_eq!(
        landed_tailflips, 1,
        "exactly the uncontended occurrence may land (got {landed_tailflips})"
    );
    // The missed occurrence MUST be disclosed by a finding that
    // names it (trigger/settle frame), never erased silently.
    let disclosing: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| {
            v.rule == "capture_unfulfilled"
                && v.detail.contains("tailflips")
                && (v.detail.contains("triggered at")
                    || v.detail.contains("dispatched at")
                    || v.detail.contains("settle due"))
        })
        .map(|v| v.detail.as_str())
        .collect();
    assert!(
        !disclosing.is_empty(),
        "the queued-and-never-dispatched occurrence must be disclosed \
         by a capture_unfulfilled finding naming its trigger/settle \
         frame — violations were {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.as_str(), v.detail.as_str()))
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// R2-1 (round-2 review): the unfulfilled audit is desynchronized
// from the landed evidence. finish() consumed landed_evidence
// (mem::take) BEFORE audit_unfulfilled ran, so the N1
// fulfillment-skip consulted an always-empty vec — a PERFECTLY
// HEALTHY multi-fire run (every occurrence landed) still shipped
// a false gating capture_unfulfilled finding ("observed 3 time(s)
// but no occurrence landed"). Loud-and-truthful must be pinned by
// landed counts and run status, never by substring absence.
// ---------------------------------------------------------------------------

/// Clean multi-fire run: three flips, real content on screen
/// (sprite — an empty scene is 100% clear color and would trip
/// the trap for the wrong reason). Every occurrence lands, so
/// the run MUST be Pass with ZERO capture_unfulfilled findings.
#[test]
fn clean_multifire_run_must_pass_with_no_findings() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        register_flip_counter(app);
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn(bevy::sprite::Sprite::from_color(
                Color::srgb(0.9, 0.6, 0.1),
                Vec2::new(400.0, 240.0),
            ));
        });
        // Three flips: frames 15, 25, 35.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut f: ResMut<FlipCounter>| {
                if [15u64, 25, 35].contains(&state.frame) {
                    f.0 += 1;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(
        r#""captures":[{ "on_transition": { "resource": "FlipCounter" }, "tag": "cleanflips" }]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed = report
        .captures
        .iter()
        .filter(|c| c.tag == "cleanflips")
        .count();
    let unfulfilled: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "capture_unfulfilled" && v.detail.contains("cleanflips"))
        .map(|v| v.detail.as_str())
        .collect();
    assert_eq!(
        landed, 3,
        "all three transition occurrences must land (got {landed})"
    );
    assert!(
        unfulfilled.is_empty(),
        "a run where every occurrence landed must carry ZERO \
         capture_unfulfilled findings — got {unfulfilled:?}"
    );
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "a fully-landed capture set must not flip the run to FAIL"
    );
}

/// Partial fulfillment (contention): the transition lands
/// occurrence 1, occurrence 2 fires behind a blocking frame
/// capture and misses. Evidence and findings must not contradict:
/// a tag with LANDED evidence must never carry a "no occurrence
/// landed"-class finding; the frame capture's genuine miss MAY
/// report (its slot truly never landed) — truthfulness is judged
/// per-tag against landed counts, not by substring absence.
#[test]
fn partial_fulfillment_findings_must_match_landed_counts() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        register_flip_counter(app);
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn(bevy::sprite::Sprite::from_color(
                Color::srgb(0.2, 0.7, 0.9),
                Vec2::new(400.0, 240.0),
            ));
        });
        // Flips at 15 and 59; the frame capture at 50 occupies the
        // wire, so the flip-59 occurrence queues behind it and
        // cannot re-arm before the run ends.
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut f: ResMut<FlipCounter>| {
                if [15u64, 59].contains(&state.frame) {
                    f.0 += 1;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    let scenario = scenario_with_captures(
        r#""captures":[
            { "on_transition": { "resource": "FlipCounter" }, "tag": "contended" },
            { "frame": 50, "tag": "blocker" }
        ]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let landed_contended = report
        .captures
        .iter()
        .filter(|c| c.tag == "contended")
        .count();
    // Occurrence 1 lands well before contention; it is evidence.
    assert!(
        landed_contended >= 1,
        "the uncontended occurrence must land (got {landed_contended})"
    );
    // A tag with landed evidence must not carry a
    // "no occurrence landed"-class finding (per-tag count check,
    // never substring matching on the whole report).
    let lying = report.violations.iter().any(|v| {
        v.rule == "capture_unfulfilled"
            && v.detail.contains("contended")
            && v.detail.contains("no occurrence landed")
    });
    assert!(
        !lying,
        "a tag with {landed_contended} landed occurrences must never \
         carry a 'no occurrence landed' finding: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.as_str(), v.detail.as_str()))
            .collect::<Vec<_>>()
    );
    // Two occurrences authored by the flips. If BOTH landed,
    // NO finding may exist for the tag at all (face 2 of R2-1: a
    // finish-sweep rescue must update the slot — evidence and
    // findings may never contradict). If only one landed, the
    // finding for the missed occurrence must NAME it (dispatch
    // or trigger info), not erase the landed evidence.
    let contended_findings: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "capture_unfulfilled" && v.detail.contains("contended"))
        .map(|v| v.detail.as_str())
        .collect();
    if landed_contended >= 2 {
        assert!(
            contended_findings.is_empty(),
            "both occurrences landed — no capture_unfulfilled finding may \
             exist for 'contended': {contended_findings:?}"
        );
    } else {
        // R3-1: when an occurrence is missed (landed < authored),
        // a finding MUST EXIST disclosing it. Validating whatever
        // findings happen to be present is vacuous when the miss
        // is silent - the audit may neither lie NOR omit.
        assert!(
            !contended_findings.is_empty(),
            "the missed occurrence (landed {landed_contended}/2) was \
             disclosed by NO finding - silent omission is an evidence \
             breach"
        );
        for detail in &contended_findings {
            let names_missed_occurrence =
                detail.contains("dispatched at") || detail.contains("triggered at frame");
            assert!(
                names_missed_occurrence,
                "findings on a partially-landed tag must name the missed \
                 occurrence (got: {detail})"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Explorer auto-captures (`explore_captures`): runtime twins for
// the free-walkthrough build. The engine participates in the
// same dispatch/landing machinery as authored captures; the new
// behaviors under test are the ENQUEUE at a new place, the CAP,
// and the informational (never gating) treatment of unlanded
// auto shots.
// ---------------------------------------------------------------------------

fn explorer_scenario_with_knob(knob: &str) -> bevy_playtest::scenario::Scenario {
    explorer_scenario_with_knob_duration(knob, 1.0)
}

/// Same as [`explorer_scenario_with_knob`] but with an explicit
/// `duration_s` (the forced-unlanding twin sizes the run so no
/// shot can possibly fire).
fn explorer_scenario_with_knob_duration(
    knob: &str,
    duration_s: f32,
) -> bevy_playtest::scenario::Scenario {
    let comma = if knob.is_empty() { "" } else { "," };
    let s = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":{duration_s},"tps":60{comma}{knob}}}"#
    );
    serde_json::from_str(&s).unwrap()
}

/// Enqueue/land with a control: with the knob ON, a run whose
/// explorer reaches new places yields explore_ PNG rows; with the
/// knob OFF (control), the very same scenario-minus-knob yields
/// zero explore_ rows. Both runs share the same game and bot —
/// the ONLY difference is the knob, so the rows prove the knob.
#[test]
fn explore_captures_land_rows_and_the_control_lands_none() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    // A scene with a couple of interactables so the explorer has
    // places to distinguish; a bare camera would collapse all
    // frames to one place and the first reach fires at frame 0's
    // observation regardless — one row is still proof.
    let mut app_on = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                bevy_sprite::Sprite::default(),
                Transform::from_xyz(-100.0, 0.0, 0.0),
            ));
            commands.spawn((
                bevy_sprite::Sprite::default(),
                Transform::from_xyz(100.0, 0.0, 0.0),
            ));
        });
    });
    let scenario_on = explorer_scenario_with_knob(r#""explore_captures": 4"#);
    let report_on = run_scenario(&mut app_on, &scenario_on).expect("run completes");

    let rows_on: Vec<_> = report_on
        .captures
        .iter()
        .filter(|c| c.tag.starts_with("explore_"))
        .collect();
    assert!(
        !rows_on.is_empty(),
        "knob ON must land explore rows when the explorer reaches new places \
         (captures: {:?})",
        report_on.captures
    );
    for row in &rows_on {
        assert!(
            row.png_file_name.is_some(),
            "landed explore rows must persist their PNG (row: {row:?})"
        );
    }

    // Control: same scenario shape, knob absent.
    let mut app_off = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                bevy_sprite::Sprite::default(),
                Transform::from_xyz(-100.0, 0.0, 0.0),
            ));
            commands.spawn((
                bevy_sprite::Sprite::default(),
                Transform::from_xyz(100.0, 0.0, 0.0),
            ));
        });
    });
    let scenario_off = explorer_scenario_with_knob("");
    let report_off = run_scenario(&mut app_off, &scenario_off).expect("run completes");
    let rows_off: Vec<_> = report_off
        .captures
        .iter()
        .filter(|c| c.tag.starts_with("explore_"))
        .collect();
    assert!(
        rows_off.is_empty(),
        "the control (knob absent) must land ZERO explore rows: {rows_off:?}"
    );
}

/// The cap bounds shots by exploration novelty, not visitation:
/// a cap of 1 with a bot that revisits its one-and-only place a
/// hundred times still yields AT MOST one explore row.
#[test]
fn explore_captures_cap_bounds_rows() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();
    // A scene that GUARANTEES many distinguishable places: sprites
    // hop to fresh positions every 10 frames, so the content
    // digest (a place-key part) changes on a schedule independent
    // of what the bot does. With the cap neutered (RED-PROOF
    // probe) this must flood rows; with the cap LIVE it must
    // clamp to one.
    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            for i in 0..8 {
                commands.spawn((
                    bevy_sprite::Sprite::default(),
                    bevy_transform::components::Transform::from_xyz(
                        40.0 * (i % 4) as f32 - 60.0,
                        40.0 * (i / 4) as f32 - 20.0,
                        0.0,
                    ),
                ));
            }
        });
        // Frame-counter driven hops: every 10 frames the sprites
        // permute, guaranteeing fresh content digests (the virtual
        // clock advances deterministically under the takeover).
        app.add_systems(
            Update,
            |mut frame: Local<u32>, mut q: Query<&mut Transform>| {
                let step = *frame / 10;
                for (i, mut t) in q.iter_mut().enumerate() {
                    t.translation.x = 40.0 * ((i as u32 + step) % 9) as f32;
                }
                *frame += 1;
            },
        );
    });
    // Longer run (2s) so the 10-frame hops have time to mint
    // multiple distinct places; only the LAST assertion differs
    // under the cap.
    let s =
        r#"{"bot":{"type":"explorer","seed":42},"duration_s":2.0,"tps":60,"explore_captures": 1}"#;
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_str(s).unwrap();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let rows: Vec<_> = report
        .captures
        .iter()
        .filter(|c| c.tag.starts_with("explore_"))
        .collect();
    assert!(
        rows.len() <= 1,
        "cap 1 must yield at most one explore row, got {} ({rows:?})",
        rows.len()
    );
}

/// Informational semantics: an auto capture that cannot land
/// before run end (late new-place, readback raced the exit) is
/// disclosed on the row, NEVER a gating capture_unfulfilled on
/// an explore tag. Authored-capture unfulfillment stays gating;
/// the knob's own shots are evidence, not duty.
#[test]
fn unlanded_explore_shots_are_never_gating_findings() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();
    // FORCED unlanding (r1 NIT 6 fold — no race luck allowed):
    // total tick budget = ceil(0.02s x 60tps) = 2 frames (0 and 1).
    // The explorer's first place observation is at frame 0 (the
    // empty visited-milestones set makes the first recorded place NEW by
    // construction), so the shot is ISSUED with fire_at = 0 + 2
    // (settle) = 2 — a frame the run never reaches. The shot
    // cannot land no matter the readback speed; a neutered audit
    // (one that leaked the auto tail into capture_unfulfilled)
    // would fail this twin deterministically.
    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    let scenario = explorer_scenario_with_knob_duration(r#""explore_captures": 4"#, 0.02);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let explore_gating: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "capture_unfulfilled" && v.detail.contains("explore_"))
        .collect();
    assert!(
        explore_gating.is_empty(),
        "explore tags must never gate via capture_unfulfilled (the bot \
         reached the place; the shutter ran out of runway): {explore_gating:?}"
    );
    // r1 BLOCKER 3 fold — the issued-vs-landed disclosure: a shot
    // lost to the runway leaves NO row (the rows are landed
    // evidence), so the report's explore_captures_issued count is
    // the ONLY witness. It MUST be stamped and MUST exceed the
    // (empty) explore row set — 1 issued, 0 rows. Without the
    // field, "nothing happened" and "we issued one and lost it"
    // are indistinguishable in the artifacts.
    let explore_rows: Vec<_> = report
        .captures
        .iter()
        .filter(|c| c.tag.starts_with("explore_"))
        .collect();
    assert_eq!(
        report.explore_captures_issued,
        Some(1),
        "the forced-unlanding scene issues exactly one shot (first \
         place at frame 0, run ends at frame 1)"
    );
    assert!(
        explore_rows.is_empty(),
        "no row can exist for an unlanded shot: {explore_rows:?}"
    );
    // And the tripswire stays honest: if any explore row LANDED,
    // a black-frame trip may still fire as capture_clear_trap
    // (a real finding) — allowed, never required.
}

/// r2 NIT 1 fold: the manifest's duty/capability split. With an
/// AUTHORED capture landed AND explore auto-rows present, the
/// manifest must keep `landed` denominated in the authored duty
/// only (`expected`: 1, `landed`: 1) and report the auto rows in
/// the SEPARATE `explore_landed` field — never inflated by (and
/// never inflating) the authored ledger. A regression mixing the
/// two shows `landed > expected` with no failing test today; this
/// twin is the pin (RED-proved: neutering the auto-row exclusion
/// makes it fail on the `landed` count).
#[test]
fn manifest_keeps_authored_duty_and_explore_capability_split() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();
    let root = std::env::temp_dir().join(format!(
        "bp-manifest-split-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    // One AUTHORED capture (fires at frame 10, certainly inside
    // the 60-frame budget) plus the knob ON: both kinds of rows
    // land, so both ledgers are populated and the split is
    // observable.
    let json = format!(
        r#""captures":[{{ "frame": 10, "tag": "authored_shot" }}],
           "captures_root": "{}",
           "explore_captures": 4"#,
        root.display()
    );
    let scenario = explorer_scenario_with_knob(&json);
    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    let authored_rows: Vec<_> = report
        .captures
        .iter()
        .filter(|c| c.tag == "authored_shot")
        .collect();
    let explore_rows: Vec<_> = report
        .captures
        .iter()
        .filter(|c| {
            c.tag.starts_with("explore_")
                && c.tag
                    .strip_prefix("explore_")
                    .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    assert!(
        !authored_rows.is_empty() && !explore_rows.is_empty(),
        "the twin needs BOTH ledgers populated (authored: {:?}, explore: {:?})",
        authored_rows,
        explore_rows
    );
    // Locate the run dir via a row's outdir and parse the
    // manifest the engine wrote.
    let dir = std::path::PathBuf::from(
        report
            .captures
            .first()
            .and_then(|c| c.outdir.clone())
            .expect("rows record their outdir"),
    );
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("captures.json")).expect("manifest exists"),
    )
    .expect("manifest parses");
    assert_eq!(
        manifest["expected"].as_u64(),
        Some(1),
        "expected is the AUTHORED count only: {manifest}"
    );
    assert_eq!(
        manifest["landed"].as_u64(),
        Some(1),
        "landed must stay denominated in the authored duty (r2 NIT 1): \
         mixing auto rows in would show 1 + N here: {manifest}"
    );
    let explore_landed = manifest["explore_landed"]
        .as_u64()
        .expect("explore_landed is stamped whenever auto rows exist");
    let landed_auto_rows = explore_rows
        .iter()
        .filter(|c| c.png_file_name.is_some())
        .count() as u64;
    assert_eq!(
        explore_landed, landed_auto_rows,
        "explore_landed must count exactly the landed auto rows: {manifest}"
    );
    assert!(
        explore_landed > 0,
        "the twin's scene must land at least one auto row (else the \
         split is unobservable): {manifest}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// UI-root routing contract: the capture camera must chase UI spawned
// AFTER the first dispatch (dialogue boxes, prompts). Regression pin for
// the adversarial-review BLOCKER: routing ran exactly once inside
// ensure_capture_camera, so late UI kept rendering on the primary-window
// camera — i.e. nowhere in headless — and a "dialogue open" capture
// showed title+prompt but never the box.
// ---------------------------------------------------------------------------

#[derive(Component)]
struct LateUiMarker;

fn late_ui_spawn_system(mut commands: Commands, mut frame: Local<u32>, time: Res<Time>) {
    // Spawn a fullscreen UI root well after the first capture dispatch
    // (first dispatch is the authored frame 10): half a second in.
    if time.elapsed_secs() >= 0.5 && *frame == 0 {
        *frame += 1;
        info!("late-ui twin: spawning late UI root");
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(8.0),
                left: Val::Px(8.0),
                right: Val::Px(8.0),
                height: Val::Px(80.0),
                ..default()
            },
            BackgroundColor(Color::srgb(1.0, 0.0, 0.0)),
            LateUiMarker,
        ));
    }
}

#[test]
fn ui_spawned_after_first_dispatch_is_captured_too() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera3d::default());
        });
        app.add_systems(Update, late_ui_spawn_system);
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    // Early frame capture (fires before the root exists) and a late one
    // (long after the root spawned at 0.5s).
    let scenario = scenario_with_captures(
        r#""captures":[
            { "frame": 10, "tag": "early_world" },
            { "frame": 45, "tag": "late_ui", "caption": "late UI must appear" }
        ]"#,
    );
    let report = run_scenario(&mut app, &scenario).expect("run completes");

    let late = report
        .captures
        .iter()
        .find(|c| c.tag == "late_ui")
        .expect("late_ui row exists");
    assert_eq!(
        late.status.as_deref(),
        Some("captured"),
        "late UI capture must land: {late:?}"
    );
    let outdir = late
        .outdir
        .as_ref()
        .expect("outdir persisted for a captured row");
    let png =
        std::path::Path::new(outdir).join(late.png_file_name.as_deref().unwrap_or("missing.png"));
    let bytes = std::fs::read(&png).expect("late UI PNG readable");
    // The routed root must actually RENDER: a pure-red strip exists in the
    // image. Decode cheaply and scan for a strongly-red pixel; pre-fix, the
    // root rendered nowhere and the PNG stayed clear-color-only.
    let img = image::load_from_memory(&bytes).expect("PNG decodes");
    use image::GenericImageView;
    let mut red_found = false;
    'outer: for (x, _, px) in img.pixels() {
        if x % 7 == 0 && px[0] > 200 && px[1] < 60 && px[2] < 60 {
            red_found = true;
            break 'outer;
        }
    }
    assert!(
        red_found,
        "the late-spawned UI root must be visible in the capture routed to \
         the offscreen camera (regression pin for the once-only routing bug)"
    );

    // And the early capture must still be fine (both land, no gating).
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "capture_unfulfilled"),
        "no capture may be unfulfilled in this twin: {:?}",
        report.violations
    );
    let _ = LateUiMarker; // marker is asserted via pixels, not census
}
