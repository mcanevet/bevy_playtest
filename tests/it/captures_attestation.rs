//! Attestation + deterministic-manifest twins (RED-first, the
//! riderF captures gap-fill): every capture's report row becomes
//! ATTESTED (digest, dimensions, PNG file name, honest outcome)
//! and the per-run `captures.json` manifest becomes
//! byte-comparable across two runs of the same seeded scenario.
//!
//! RED status (litmus-first, the a11y-tree/issue_db precedent):
//! the new report fields and manifest fields do not exist yet, so
//! the twins below that read them fail with the missing-key /
//! missing-struct-field reason. The GREEN commit turns them; they
//! then stay forever as regression pins.
//!
//! Twin methodology (docs/reference/known-answer-fixture.md —
//! expectations independently derived, never computed via the
//! implementation under test):
//! - T-ATT-1 (digest-population pin, hand-derived): a capture of
//!   a scene known to render UNIFORM pixels (no sprites; the
//!   whole frame is the clear color) carries digest Some(0) — the
//!   uniform-frame hash shape proven by phash_4b's own unit
//!   tests (every cell equals the mean, no bit exceeds it).
//!   The 0 is HAND-DERIVED from the hash definition, not printed
//!   by the engine. Kills: the digest-elision mutant (digest
//!   never populated → None fails here).
//! - T-ATT-2 (digest fidelity pin, independent recompute): the
//!   persisted PNG is decoded in the test and hashed through the
//!   PUBLIC phash_4b on the DECODED pixels; it must equal the
//!   report row's digest, on a NON-uniform scene (sprite
//!   covering a known corner quadrant). The PNG decode is the
//!   independent computation path — the engine hashes its
//!   in-memory readback, the twin hashes the evidence file.
//!   Kills: the digest-zeroing mutant (Some(0) fails — a
//!   quadrant-covering sprite flips bits), wrong-pixel-source
//!   mutants (hashing the target texture before readback),
//!   dropped/weird channel-order mutations (encode_png writes
//!   the SAME bytes the digest judged).
//! - T-ATT-3 (manifest byte-comparison): two runs of the SAME
//!   seeded scenario produce BYTE-IDENTICAL captures.json
//!   manifests (no masking — the strict stable subset is the
//!   whole manifest: tag, requested_frame, landed_frame,
//!   digest, width, height, png_file_name, status, caption,
//!   tripwire_status). RED today: the manifest rows lack the
//!   new fields, so the field-presence half fails naming the
//!   missing field.
//! - T-ATT-4 (dims pin): the row's width/height equal the
//!   AUTHORED captures_resolution (pinned off the 1280x720
//!   default so a constant-returning mutant cannot pass).
//! - T-ATT-5 (report stable-subset twin): the report's captures
//!   sections of the two runs compare equal with ONLY the
//!   run-allocated outdir masked (the outdir index is
//!   run-allocated; every other field is run-stable).
//! - T-ATT-6 (honest-absence pin): a run whose captures_root
//!   cannot be created (root path occupied by a FILE) still
//!   attests every landed capture as a row carrying
//!   status capture_failed and digest None WITH the failure
//!   named — never a silently swallowed hash. The run ALSO
//!   gates on capture_unfulfilled (that contract is phase-1's;
//!   this pin guards the ROW side of the honesty).
//! - T-ATT-7 (serde/schema pin): a hand-written PRE-RIDER
//!   report row JSON (the exact wire shape shipped in 0.30,
//!   none of the new fields present) still deserializes into
//!   ReportCapture — the additive-only proof that keeps
//!   schema_version at 1. Expectations are hand-derived
//!   constants, not implementation-printed (the issue-db
//!   twin-integrity lesson).
//! - T-ATT-8 (state-weld pin): with `record_digest: true`, a
//!   captured row's `state_digest_at_frame` equals the run's
//!   state-digest series entry AT the requested frame (cross-
//!   field consistency: the row's visual evidence and the
//!   series' state evidence name the SAME frame and hash);
//!   without `record_digest` the field is honestly absent.
//! - T-ATT-9 (contended state-weld pin): the round-1 review
//!   fold. T-ATT-8's frame happens to have requested ==
//!   landed == dispatched, so it cannot discriminate the WELD
//!   FRAME CHOICE — a lookup-by-dispatched_at (or landed_frame)
//!   mutant passes it. T-ATT-9 authors CONTENDED scheduling — a
//!   blocker occupies the one-in-flight wire, so the witness
//!   capture is requested at 50, DISPATCHES (and lands) at 51,
//!   while a per-frame-moving sprite makes every frame's
//!   state digest DIFFER — then asserts the weld names frame
//!   50: requested_frame, never landed_frame/dispatched_at.
//!
//! MUTANT SWEEP (run 2026-12-10 on the GREEN tree, the
//! marker-union/issue-db evidence precedent — every mutant below
//! was applied to src/discovery/captures.rs, run, and REVERTED):
//! - digest-ELISION mutant (`let digest = None;` in finish()):
//!   T-ATT-1 and T-ATT-2 both fail (Some(0) expected, None
//!   observed) — the elision cannot ship silently.
//! - digest-ZEROING mutant (`let digest = Some(0);`): T-ATT-2
//!   fails (non-uniform PNG re-hash != 0) while T-ATT-1 still
//!   passes (0 IS its uniform-frame truth) — the pair jointly
//!   kills both mutants; neither twin alone suffices.
//! - weld-frame mutant (`*frame == dispatched_at` in the
//!   state_digest_at_frame lookup, reviews/discovery): T-ATT-8
//!   alone cannot kill it (its requested == dispatched); T-ATT-9
//!   kills it — contended scheduling separates the frames so
//!   lookup-by-dispatched_at welds the WRONG hash (verified
//!   2026-12-10 on the folded tree: mutant applied, T-ATT-8
//!   passed, T-ATT-9 failed, mutant reverted, both green).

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

fn scenario(json: &str) -> bevy_playtest::scenario::Scenario {
    let s = format!(
        r#"{{"bot":{{"type":"explorer","seed":7,"passive":true}},"duration_s":1.0,"tps":60,{json}}}"#
    );
    serde_json::from_str(&s).unwrap()
}

// ---------------------------------------------------------------------------
// T-ATT-1: digest-population pin — uniform scene, hand-derived 0
// ---------------------------------------------------------------------------

/// A capture of a uniform frame (camera, nothing drawn): every
/// 8x8 cell averages to the same luma, so no cell exceeds the
/// mean and the hash is exactly 0 — HAND-DERIVED from the
/// average-threshold definition, the same proof shape as
/// phash_4b's own `phash_uniform_frame_is_zero` unit test. The
/// expectation is NOT read back from the engine.
#[test]
fn uniform_capture_row_carries_hand_derived_zero_digest() {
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

    // expect_clear: a uniform frame IS the clear color frame — the
    // phase-1 tripwire would otherwise gate this run for content
    // this twin does not judge.
    let sc = scenario(r#""captures":[{ "frame": 10, "tag": "blank", "expect_clear": true }]"#);
    let report = run_scenario(&mut app, &sc).expect("run completes");

    let row = report
        .captures
        .iter()
        .find(|c| c.tag == "blank")
        .expect("capture row exists for the landed capture");
    assert_eq!(
        row.digest,
        Some(0),
        "a uniform frame's phash_4b is hand-derivable as 0 — the \
         row must carry it (digest-elision mutant: None fails here)"
    );
}

// ---------------------------------------------------------------------------
// T-ATT-2: digest fidelity — the PNG on disk re-hashes to the row
// ---------------------------------------------------------------------------

/// A sprite pinned to the TOP-LEFT corner quadrant (well past one
/// hash cell) makes the frame NON-uniform: some cells exceed the
/// mean, so the digest has bits set — the digest-zeroing mutant
/// (Some(0)) cannot pass. The expected digest is NOT a printed
/// constant: the twin recomputes it from the DECODED PNG through
/// the public phash_4b — the independent path (the engine hashes
/// its in-memory readback; the twin hashes the evidence file).
#[test]
fn row_digest_equals_recomputed_hash_of_persisted_png() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let root = std::env::temp_dir().join(format!(
        "bp-att2-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            // Bottom-left quadrant in world space = top-left in
            // pixel space (Camera2d y-axis points up).
            commands.spawn((
                Sprite::from_color(Color::srgb(0.9, 0.9, 0.1), Vec2::new(300.0, 300.0)),
                Transform::from_xyz(-320.0, 160.0, 0.0),
            ));
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let sc = scenario(&format!(
        r#""captures":[{{ "frame": 20, "tag": "corner" }}],
           "captures_resolution":[640, 480],
           "captures_root": "{}""#,
        root.display()
    ));
    let report = run_scenario(&mut app, &sc).expect("run completes");

    let row = report
        .captures
        .iter()
        .find(|c| c.tag == "corner")
        .expect("capture row exists");
    let digest = row
        .digest
        .expect("a captured row carries its phash (elision is dishonest)");
    assert_ne!(
        digest, 0,
        "a non-uniform frame flips bits — the zeroing mutant fails here"
    );

    // Independent recompute: decode the PERSISTED PNG and hash
    // the decoded pixels through the public phash_4b.
    let outdir = row
        .outdir
        .as_deref()
        .map(std::path::PathBuf::from)
        .expect("row carries its outdir");
    let png_name = row.png_file_name.clone().unwrap_or_else(|| {
        // The row must name the file; deriving it here would let
        // a wrong-name implementation pass unnoticed.
        panic!("row carries png_file_name so the evidence file is locatable")
    });
    let png_path = outdir.join(&png_name);
    let img = image::open(&png_path).unwrap_or_else(|e| {
        panic!(
            "the row's png_file_name locates the persisted PNG \
             ({}, {png}): {e}",
            png_path.display(),
            png = png_name
        )
    });
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let recomputed = bevy_playtest::report::__internal::phash_4b(rgba.as_raw(), w, h)
        .expect("the decoded PNG is hashable");
    assert_eq!(
        digest, recomputed,
        "the row digest equals the phash of the persisted PNG's pixels — \
         the evidence file and the attestation cannot diverge"
    );

    // T-ATT-4 (dims pin, same run): the row's dimensions equal the
    // AUTHORED resolution (pinned off the 1280x720 default so a
    // constant-returning mutant fails), and the PNG agrees.
    assert_eq!(row.width, Some(640), "authored width rides the row");
    assert_eq!(row.height, Some(480), "authored height rides the row");
    assert_eq!((w, h), (640, 480), "PNG dimensions match the target");

    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// T-ATT-3: manifest byte-comparison + T-ATT-5: report stable subset
// ---------------------------------------------------------------------------

/// Two runs of the SAME seeded scenario produce byte-identical
/// `captures.json` manifests — the strict stable subset is the
/// whole manifest. Run-allocated facts (the outdir INDEX, the
/// outdir PATH) live in the REPORT row's outdir, not in the
/// manifest; nothing in the manifest is masked. RED today: the
/// field-presence half fails (the manifest rows lack width /
/// height / png_file_name / status).
#[test]
fn same_seed_reruns_produce_byte_identical_manifests() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let root = std::env::temp_dir().join(format!(
        "bp-att3-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let mk_scenario = |root: &std::path::Path| {
        scenario(&format!(
            r#""captures":[
                 {{ "frame": 10, "tag": "first", "caption": "opening beat" }},
                 {{ "frame": 30, "tag": "second", "caption": "mid beat" }}
               ],
               "captures_root": "{}""#,
            root.display()
        ))
    };

    // Static scene (position depends only on the frame count):
    // deterministic per frame across runs. Inline twice like the
    // phase-1 rerun twins (gpu_app's setup is 'static).
    let mut app1 = gpu_app(|app: &mut App| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.2, 0.8, 0.4), Vec2::new(200.0, 200.0)),
                Transform::from_xyz(-100.0, 0.0, 0.0),
            ));
        });
    });
    warm_up_plugins(&mut app1);
    let mut app2 = gpu_app(|app: &mut App| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            commands.spawn((
                Sprite::from_color(Color::srgb(0.2, 0.8, 0.4), Vec2::new(200.0, 200.0)),
                Transform::from_xyz(-100.0, 0.0, 0.0),
            ));
        });
    });
    warm_up_plugins(&mut app2);
    if software_adapter(&app1) || software_adapter(&app2) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let sc = mk_scenario(&root);
    let report1 = run_scenario(&mut app1, &sc).expect("run 1");
    let report2 = run_scenario(&mut app2, &sc).expect("run 2");

    let dir1 = report1
        .captures
        .first()
        .and_then(|c| c.outdir.as_deref().map(std::path::PathBuf::from))
        .expect("run 1 landed captures");
    let dir2 = report2
        .captures
        .first()
        .and_then(|c| c.outdir.as_deref().map(std::path::PathBuf::from))
        .expect("run 2 landed captures");
    assert_ne!(dir1, dir2, "run-indexed outdirs are run-allocated");

    let m1 = std::fs::read_to_string(dir1.join("captures.json")).unwrap();
    let m2 = std::fs::read_to_string(dir2.join("captures.json")).unwrap();

    // Field presence (RED reason today: the new manifest fields do
    // not exist yet).
    for field in ["\"width\"", "\"height\"", "\"png_file_name\"", "\"status\""] {
        assert!(
            m1.contains(field),
            "manifest rows carry {field} — the attestation upgrade has \
             not landed (manifest: {m1})"
        );
    }
    // Byte comparison: same seed, same scene, same renderer.
    assert_eq!(
        m1, m2,
        "two runs of the same seeded scenario produce byte-identical \
         manifests (the deterministic visual-regression surface)"
    );

    // T-ATT-5: the REPORT captures sections compare equal with
    // only the run-allocated outdir masked; every other field is
    // run-stable (tag, frames, digest, width, height, caption,
    // png_file_name, status).
    let mask = |report: &bevy_playtest::report::PlaytestReport| -> serde_json::Value {
        let mut v = serde_json::to_value(&report.captures).unwrap();
        for row in v.as_array_mut().expect("rows").iter_mut() {
            row["outdir"] = serde_json::Value::Null;
        }
        v
    };
    assert_eq!(
        mask(&report1),
        mask(&report2),
        "report captures rows are equal modulo the run-allocated outdir"
    );

    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// T-ATT-6: honest absence — a failed capture names its failure
// ---------------------------------------------------------------------------

/// The captures_root is occupied by a FILE: the run-indexed outdir
/// cannot be created, so no capture can persist. The landed
/// capture's row must STILL attest honestly: status capture_failed
/// (never a silently omitted row), and — because the capture DID
/// land and its pixels WERE read back — the digest is KEPT (here,
/// hand-derived Some(0) for the uniform camera-only frame); a
/// persistence failure must not swallow the hash. The run ALSO
/// gates on capture_unfulfilled (the phase-1 contract, unchanged).
#[test]
fn unwritable_root_row_attests_failure_not_silence() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    // A FILE at the root path: create_dir_all(<file>/<slug>) can
    // never succeed.
    let root = std::env::temp_dir().join(format!(
        "bp-att6-occupied-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&root, b"not a directory").unwrap();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        let _ = std::fs::remove_file(&root);
        return;
    }

    let sc = scenario(&format!(
        r#""captures":[{{ "frame": 10, "tag": "doomed" }}],
           "captures_root": "{}""#,
        root.display()
    ));
    let report = run_scenario(&mut app, &sc).expect("run completes");

    // The phase-1 gating contract: the failure is a FINDING.
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "capture_unfulfilled" && v.detail.contains("doomed")),
        "an unpersistable capture gates on capture_unfulfilled"
    );
    // The ROW side of the honesty: the landed capture is attested
    // with its failure outcome, digest None WITH the reason named.
    let row = report
        .captures
        .iter()
        .find(|c| c.tag == "doomed")
        .expect("the landed capture still gets a report row");
    assert_eq!(
        row.status.as_deref(),
        Some("capture_failed"),
        "the row names its failure outcome"
    );
    assert_eq!(
        row.digest,
        Some(0),
        "the capture LANDED (uniform frame, hand-derived phash 0): \
         a persistence failure must not swallow the hash"
    );
    assert_eq!(
        row.png_file_name, None,
        "no PNG persisted: no file name to name"
    );
    assert_eq!(
        row.digest_absent_reason, None,
        "the digest IS present: no absence reason rides the row"
    );
    // Round-trip: the honest-absence row survives serde intact.
    let back = serde_json::from_value::<Vec<bevy_playtest::report::ReportCapture>>(
        serde_json::to_value(&report.captures).unwrap(),
    )
    .unwrap();
    assert_eq!(back, report.captures, "capture rows round-trip");

    let _ = std::fs::remove_file(&root);
}

// ---------------------------------------------------------------------------
// T-ATT-7: serde/schema pin — pre-rider rows still deserialize
// ---------------------------------------------------------------------------

/// The exact wire shape a 0.30 (phase-1) report shipped for one
/// capture row — hand-written, none of the attestation fields
/// present. It must deserialize: additive-only fields with
/// `default` keep `schema_version` at 1 (the a11y absence-of-field
/// twin precedent).
#[test]
fn pre_rider_report_row_json_still_deserializes() {
    let pre_rider = r#"[
        {
            "tag": "phase-one",
            "requested_frame": 30,
            "landed_frame": 32,
            "digest": 1234567890,
            "caption": "walkthrough beat",
            "outdir": "/tmp/bevy_playtest/captures/demo/0"
        }
    ]"#;
    let rows: Vec<bevy_playtest::report::ReportCapture> =
        serde_json::from_str(pre_rider).expect("pre-rider row JSON deserializes");
    let row = &rows[0];
    // Hand-derived expectations (the 0.30 wire contract, frozen):
    assert_eq!(row.tag, "phase-one");
    assert_eq!(row.requested_frame, 30);
    assert_eq!(row.landed_frame, 32);
    assert_eq!(row.digest, Some(1234567890));
    assert_eq!(row.caption.as_deref(), Some("walkthrough beat"));
    assert_eq!(
        row.outdir.as_deref(),
        Some("/tmp/bevy_playtest/captures/demo/0")
    );
    // The new fields parse as their documented absent default
    // (evaluated-empty per the established convention: absence is
    // honest, never a guess).
    assert_eq!(row.width, None);
    assert_eq!(row.height, None);
    assert_eq!(row.png_file_name, None);
    assert_eq!(row.status, None);
    assert_eq!(row.digest_absent_reason, None);
    assert_eq!(row.state_digest_at_frame, None);

    // And a full PRE-RIDER REPORT round-trips through the
    // current constructor: schema_version stays 1.
    let old = bevy_playtest::report::PlaytestReport::crashed_empty();
    let json = serde_json::to_string(&old).unwrap();
    let back: bevy_playtest::report::PlaytestReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back.schema_version, 1);
    assert!(back.captures.is_empty());
}

// ---------------------------------------------------------------------------
// T-ATT-8: state-digest weld - visual and state evidence at one frame
// ---------------------------------------------------------------------------

/// With `record_digest: true`, the captured row welds its visual
/// evidence to the STATE evidence at the same frame: the row's
/// `state_digest_at_frame` must equal the report's own
/// state-digest series entry AT the row's requested frame (a
/// cross-field consistency pin - two independently produced
/// report surfaces naming the same frame must agree, the
/// evidence-vs-audit desync lesson). Without `record_digest` the
/// field is honestly absent (no series recorded, no weld
/// claimed).
#[test]
fn captured_row_welds_the_state_digest_at_its_frame() {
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

    let sc = scenario(
        r#""captures":[{ "frame": 10, "tag": "weld", "expect_clear": true }],
           "record_digest": true"#,
    );
    let report = run_scenario(&mut app, &sc).expect("run completes");

    let row = report
        .captures
        .iter()
        .find(|c| c.tag == "weld")
        .expect("capture row exists");
    let welded = row
        .state_digest_at_frame
        .expect("record_digest run welds the row's frame digest");
    let series_at_frame = report
        .state_digest
        .iter()
        .find(|d| d.frame == row.requested_frame)
        .expect("the digest series covers the capture's frame");
    assert_eq!(
        welded, series_at_frame.hash,
        "the row's welded hash equals the series entry at its requested \
         frame - visual and state evidence cannot disagree"
    );
}

// ---------------------------------------------------------------------------
// T-ATT-9: contended state-weld - the weld names the REQUESTED frame
// ---------------------------------------------------------------------------

/// Contended scheduling discriminates the WELD FRAME CHOICE, which
/// the coincided frames of T-ATT-8 (requested == landed ==
/// dispatched, the uncontended fast-GPU case) cannot. A blocker
/// capture at frame 49 owns the one-in-flight readback wire, so the
/// witness capture due at 50 cannot dispatch until the wire frees —
/// it dispatches (and lands) at 51.
///
/// Hand-derived frame table (the twin-discipline reasoning, pinned
/// BEFORE running so expectations are not implementation-printed):
///
/// | quantity            | frame | why                                                            |
/// |--------------------|-------|----------------------------------------------------------------|
/// | requested_frame     | 50    | authored: frame=50 (+0 settle) = the author's timeline point    |
/// | dispatched_at/landed| 51    | the wire is BUSY at 50 (blocker 49 still in flight); the        |
/// |                     |       | sticky retry dispatches on the first FREE tick = 51             |
/// | state digest at 50  | h50   | MovingSquare translates by +1.0 px/frame - every frame's        |
/// | state digest at 51  | h51   | broadened digest DIFFERS (transform drift feeds the digest)     |
/// | welded digest MUST  | h50   | the row welds to the AUTHOR's timeline (requested_frame); a      |
/// |                     |       | lookup by landed_frame/dispatched_at would weld h51 - wrong    |
///
/// The moving sprite is the discriminator: without per-frame state
/// change, h50 == h51 and the mutant would pass vacuously (the
/// vacuous-pass doctrine). The digest series must contain BOTH
/// frames with DIFFERENT hashes, or the twin self-fails loud (never
/// silently loosens).
#[test]
fn contended_capture_welds_the_state_digest_at_requested_not_landed() {
    if gpu_tests_skipped() {
        eprintln!("skipping: BEVY_PLAYTEST_TEST_SKIP_GPU set");
        return;
    }
    let _slot = common::run_slot();

    let mut app = gpu_app(|app| {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
            // The discriminator: a sprite whose transform MOVES
            // every frame (+1 px off the RUN frame counter), so
            // consecutive frames' broadened state digests differ
            // and the weld-frame choice is observable.
            commands.spawn(bevy::sprite::Sprite::from_color(
                Color::srgb(0.9, 0.3, 0.4),
                Vec2::new(64.0, 64.0),
            ));
        });
        app.add_systems(
            Update,
            |state: Res<bevy_playtest::report::__internal::RunState>,
             mut q: Query<&mut Transform, With<bevy::sprite::Sprite>>| {
                for mut t in q.iter_mut() {
                    t.translation.x = state.frame as f32;
                }
            },
        );
    });
    warm_up_plugins(&mut app);
    if software_adapter(&app) {
        eprintln!("skipping: software adapter");
        return;
    }

    // Blocker at 49 occupies the wire when the witness comes due
    // at 50; the witness dispatches one tick later (contended),
    // landing at 51 - the sticky-retry discipline guarantees the
    // one-tick delay, not a dropped request.
    let sc = scenario(
        r#""captures":[
            { "frame": 49, "tag": "blocker" },
            { "frame": 50, "tag": "witness" }
        ],
           "record_digest": true"#,
    );
    let report = run_scenario(&mut app, &sc).expect("run completes");

    let row = report
        .captures
        .iter()
        .find(|c| c.tag == "witness")
        .expect("witness row exists");

    // The contention premise must hold or the twin self-fails:
    // the fast-GPU coincidence (requested == landed) is exactly
    // what makes T-ATT-8 weak, so this twin REFUSES to run on it.
    assert_ne!(
        row.requested_frame, row.landed_frame,
        "the twin requires contended scheduling (requested != landed); \
         got requested={}, landed={} - the premise broke, the twin \
         lost its discriminating power (fix the scenario, never the \
         assertion)",
        row.requested_frame, row.landed_frame
    );
    assert_eq!(row.requested_frame, 50, "hand-derived: authored 50");
    assert!(
        row.landed_frame > row.requested_frame,
        "hand-derived: the wire is busy at 50, so the witness lands \
         strictly later (got {})",
        row.landed_frame
    );

    let h50 = report
        .state_digest
        .iter()
        .find(|d| d.frame == row.requested_frame)
        .expect("digest series covers requested frame 50");
    let h_landed = report
        .state_digest
        .iter()
        .find(|d| d.frame == row.landed_frame)
        .expect("digest series covers the landed frame");
    assert_ne!(
        h50.hash, h_landed.hash,
        "the state must MOVE between the requested and landed frames or \
         the weld-frame choice is unobservable (vacuous pass - the moving \
         sprite broke or the digest ignores transforms)"
    );

    let welded = row
        .state_digest_at_frame
        .expect("record_digest run welds the row's frame digest");
    assert_eq!(
        welded, h50.hash,
        "the weld names the REQUESTED frame 50 (the author's \
         timeline), not the landed/dispatched frame {} (hash {}): visual \
         and state evidence weld at the frame the author ASKED for",
        row.landed_frame, h_landed.hash
    );
    assert_ne!(
        welded, h_landed.hash,
        "the welded hash is specifically NOT the landed frame's - \
         a lookup-by-dispatched_at mutant would produce exactly this"
    );
}
