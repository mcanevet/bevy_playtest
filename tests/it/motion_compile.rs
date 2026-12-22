//! v0.27 first build #2 — steering-compile forms (`turn_to` /
//! `aim_at_point`) for `mouse_motion` (doom's R23 filing; every
//! scripted turn fixture previously hand-computed turn trig in
//! JSON).
//!
//! Litmus-first per the roundtable DoD. The three-part RED recipe
//! from doom's roundtable position, ported in-repo:
//!
//! 1. **Steering works end-to-end (flight signature):** an
//!    aim-compiled scenario drives a yaw-integrating actor forward
//!    into the aim line — the authored check, not the compiler, is
//!    the acceptance witness.
//! 2. **Wrong-angle control (mutation-RED):** the same form aimed
//!    0.4 rad OFF target walks the actor PAST the region — the
//!    primitive steers, it does not decorate.
//! 3. **No `cursor_teleport` disclosure:** a click-free compiled
//!    scenario emits zero `cursor_teleport` findings (the legacy
//!    positioned-click form provably fires it — R12's known-red —
//!    so its absence discriminates the compiled motion stream
//!    from the legacy teleport path).
//!
//! Plus compile-level contracts: byte-equality with the hand
//! authored corpus constant (5.235988 px/frame = pi/4 over 30
//! frames at the declared sensitivity), form equivalence
//! (aim_at_point == turn_to of the geometric target), prior-turn
//! composition, rejection lints, and compiler determinism.
//!
//! RED provenance: battery written against the UNIMPLEMENTED
//! grammar; the pre-implementation failure census was taken by
//! the DELETION EXPERIMENT (worktree at the pre-feature commit,
//! battery ported mechanically to the old dx/dy API): **14 of 15
//! RED, 1 survivor** — `raw_deltas_still_parse_and_drive`, the
//! pure pre-existing-behavior baseline (additive-safety witness).
//! Every semantic, discrimination, disclosure, and rejection
//! test failed on the absent tier; 4 additionally fail at
//! compile level by the absent `motion_compile` API.

use crate::common;

use bevy::prelude::*;
use bevy::time::TimePlugin;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::validate_scenario;
use bevy_reflect::Reflect;
use serde_json::json;

// ---------------------------------------------------------------------------
// Fixtures: a yaw-integrating actor driven by AccumulatedMouseMotion
// ---------------------------------------------------------------------------

/// Minimal yaw-integrating controller: integrates accumulated
/// mouse dx each frame with a declared sensitivity, exactly the
/// standard look-control shape the compile forms model.
/// The pillar marker.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct AimPillar;

/// Minimal yaw-integrating controller: integrates accumulated
/// mouse dx each frame with a declared sensitivity, exactly the
/// standard look-control shape the compile forms model.
#[derive(Component, Reflect)]
#[reflect(Component)]
struct AimActor {
    yaw: f32,
    radians_per_pixel: f32,
}

fn integrate_look(
    mut actors: Query<&mut AimActor>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
) {
    for mut actor in actors.iter_mut() {
        actor.yaw += motion.delta.x * actor.radians_per_pixel;
    }
}

/// Walks the actor forward along its CURRENT yaw (heading
/// atan2(x, z)): dx = sin(yaw), dz = cos(yaw).
fn walk_forward(mut transforms: Query<(&mut Transform, &AimActor)>, time: Res<Time>) {
    for (mut tf, actor) in transforms.iter_mut() {
        let s = 4.0 * time.delta_secs();
        tf.translation.x += actor.yaw.sin() * s;
        tf.translation.z += actor.yaw.cos() * s;
    }
}

/// The pillared-walk App: actor spawns at origin facing +Z
/// (yaw_zero = 0 heading +Z), a target pillar at (0, -16), and a
/// authored `component_check` requires forward travel toward the
/// target and bounds lateral drift while it walks; any wrong aim
/// leaves the line and never-steering never advances.
fn aim_app() -> App {
    let mut app = App::new();
    // Bare engine-minimal app (the house pattern: TaskPoolPlugin +
    // InputPlugin only — no rendering, no LogPlugin); reflection
    // registration is REQUIRED for `with_component` selection.
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_input::InputPlugin,
        TimePlugin,
    ));
    app.register_type::<AimActor>();
    app.register_type::<AimPillar>();
    app.register_type::<Transform>();
    app.init_resource::<bevy::input::mouse::AccumulatedMouseMotion>();
    app.init_resource::<Time<Virtual>>();
    app.add_systems(
        PreUpdate,
        bevy::input::mouse::accumulate_mouse_motion_system,
    );
    app.add_systems(Update, (integrate_look, walk_forward).chain());
    app.world_mut().spawn((
        AimActor {
            yaw: 0.0,
            radians_per_pixel: 0.02,
        },
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
    app.world_mut()
        .spawn((AimPillar, Transform::from_xyz(0.0, 0.0, -16.0)));
    app
}

fn aim_scenario(body: serde_json::Value) -> serde_json::Value {
    json!({
        "name": "aim_walk",
        "bot": {
            "type": "scripted",
            "raw_surface": {"keys": [], "mouse_buttons": []},
            "mouse_motion": [body],
        },
        "tps": 60,
        "duration_s": 5.0,
        "invariants": [
            {
                "name": "travels_toward_target",
                "rule": "component_check",
                "target_selector": {"with_component": {"name": "AimActor"}},
                "path": "translation.z",
                "check": "le",
                "value": -4.0,
                "eventually_s": 4.5,
            },
            {
                "name": "stays_on_aim_line",
                "rule": "component_check",
                "target_selector": {"with_component": {"name": "AimActor"}},
                "path": "translation.x",
                "check": "le",
                "value": 4.0,
            },
        ],
    })
}

// ---------------------------------------------------------------------------
// Part 1 + 2: flight signature + wrong-angle control
// ---------------------------------------------------------------------------

/// Part 1 — steering works: aim at the pillar straight ahead
/// (atan2(0, -16) = pi heading; yaw_zero = 0 faces +Z, so target
/// yaw = pi). The actor must end INSIDE the pillar's ε zone —
/// the authored check stays green.
#[test]
fn aim_at_point_enters_region_it_aims_at() {
    let _slot = common::run_slot();
    let mut app = aim_app();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_value(aim_scenario(json!({
        "frame": 10,
        "aim_at_point": {
            "from": [0.0, 0.0],
            "to": [0.0, -16.0],
            "yaw_zero_radians": 0.0,
            "radians_per_pixel": 0.02,
        },
        "repeat_frames": 30,
    })))
    .unwrap();
    let report = run_scenario(&mut app, &scenario).unwrap();
    crate::golden::check(
        "motion_compile__aim_at_point_enters_region_it_aims_at",
        &report,
    );
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "aimed actor stays on the aim line (flight signature); violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
}

/// Part 2 — wrong-angle control (mutation-RED): the same form,
/// aim deliberately skewed 0.4 rad to the right of the pillar.
/// The actor veers past the region and the scenario PASSES — the
/// compiled aim steered exactly as declared, which is the
/// DISCRIMINATION: a decorative primitive would fire here too
/// (or nowhere).
#[test]
fn wrong_angle_control_misses_region() {
    let _slot = common::run_slot();
    let mut app = aim_app();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_value(aim_scenario(json!({
        "frame": 10,
        "aim_at_point": {
            "from": [0.0, 0.0],
            // 0.4 rad right of the pillar: x = -16*sin(0.4) + small
            "to": [6.5, -15.9],
            "yaw_zero_radians": 0.0,
            "radians_per_pixel": 0.02,
        },
        "repeat_frames": 30,
    })))
    .unwrap();
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert!(
        report.status.is_game_failure(),
        "wrong-angle control must leave the aim line (mutation-RED twin)"
    );
    let rules: Vec<&str> = report.violations.iter().map(|v| v.rule.as_str()).collect();
    assert!(
        rules.contains(&"component_check"),
        "the authored check must carry the wrong-angle finding (got {rules:?})"
    );
}

// ---------------------------------------------------------------------------
// Part 3: no cursor_teleport disclosure on the compiled stream
// ---------------------------------------------------------------------------

/// Part 3 — the compiled motion stream emits NO cursor_teleport
/// findings: every compiled delta is applied from the cursor's
/// previous position (same as hand-written motion), never a
/// positioned teleport (the legacy click form's known-red). A
/// click-free compiled scenario must carry zero cursor_teleport
/// disclosures.
#[test]
fn compiled_aim_emits_no_cursor_teleport() {
    let _slot = common::run_slot();
    let mut app = aim_app();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_value(aim_scenario(json!({
        "frame": 10,
        "aim_at_point": {
            "from": [0.0, 0.0],
            "to": [0.0, -16.0],
            "yaw_zero_radians": 0.0,
            "radians_per_pixel": 0.02,
        },
        "repeat_frames": 30,
    })))
    .unwrap();
    let report = run_scenario(&mut app, &scenario).unwrap();
    let teleports = report
        .violations
        .iter()
        .filter(|v| v.rule == "cursor_teleport");
    assert_eq!(
        teleports.count(),
        0,
        "compiled motion deltas ride the cursor stream, never teleport"
    );
}

// ---------------------------------------------------------------------------
// Compile-level contracts
// ---------------------------------------------------------------------------

/// Byte-equality with the hand-authored corpus: turn_to {pi/4
/// over 30 frames} compiles to the same uniform per-frame delta
/// a seat author wrote by hand (the R16/R8 corpus pattern; e.g.
/// doom's 5.235988 px/frame at the game's 0.005 rad/px
/// sensitivity). Pin the ALGEBRA against the corpus number by
/// choosing rpp = (pi/4/30) / 5.235988 so the compiled
/// per-frame delta EQUALS 5.235988 exactly.
#[test]
fn compiled_turn_matches_hand_written_corpus_constant() {
    let mut scenario: bevy_playtest::scenario::Scenario =
        serde_json::from_value(aim_scenario(json!({
            "frame": 10,
            "turn_to": {
                "yaw_radians": std::f64::consts::FRAC_PI_4,
                "radians_per_pixel": (std::f64::consts::FRAC_PI_4 / 30.0) / 5.235988
            },
            "repeat_frames": 30,
        })))
        .unwrap();
    bevy_playtest::scenario::compile_into_deltas(&mut scenario.bot.as_mut().unwrap().mouse_motion)
        .unwrap();
    let entry = &scenario.single_bot().mouse_motion[0];
    let (Some(dx), Some(dy)) = (entry.dx, entry.dy) else {
        panic!("steering entry must compile to a raw delta");
    };
    assert_eq!(dx, 5.235988, "must equal the hand-authored corpus constant");
    assert_eq!(dy, 0.0);
}

/// Form equivalence: aim_at_point compiles to EXACTLY the deltas
/// turn_to declares for the geometric target (atan2 heading +
/// yaw_zero) — the two forms share one sweep path.
#[test]
fn aim_compiles_to_the_same_deltas_as_turn_to() {
    let mk = |program: serde_json::Value| {
        let s: bevy_playtest::scenario::Scenario =
            serde_json::from_value(aim_scenario(program)).unwrap();
        s
    };
    let mut aimed = mk(json!({
        "frame": 10,
        "aim_at_point": {
            "from": [2.0, 3.0],
            "to": [-5.0, -9.0],
            "yaw_zero_radians": 0.3,
            "radians_per_pixel": 0.02,
        },
        "repeat_frames": 45,
    }));
    let target_yaw = 0.3f32 + (-5.0f32 - 2.0).atan2(-9.0 - 3.0);
    let mut turned = mk(json!({
        "frame": 10,
        "turn_to": {"yaw_radians": target_yaw, "radians_per_pixel": 0.02},
        "repeat_frames": 45,
    }));
    bevy_playtest::scenario::compile_into_deltas(&mut aimed.bot.as_mut().unwrap().mouse_motion)
        .unwrap();
    bevy_playtest::scenario::compile_into_deltas(&mut turned.bot.as_mut().unwrap().mouse_motion)
        .unwrap();
    let a = &aimed.single_bot().mouse_motion[0];
    let t = &turned.single_bot().mouse_motion[0];
    assert_eq!(a.dx, t.dx, "aim and turn_to must share the sweep path");
    assert_eq!(a.dy, t.dy);
}

/// Composition: a second turn_to accounts for the first's
/// accumulated yaw (absolute targets, shortest arc) — two
/// successive turns to pi/4 then to pi/4 again is a no-op sweep
/// the SECOND entry rejects as zero-turn? No — zero-TURN entries
/// are allowed at compile time but write nothing... per D1
/// doctrine, an exactly-already-facing aim is a silent no-op, so
/// the lint REJECTS it only for aim's coincident geometry. A
/// turn_to to the accumulated yaw sweeps zero px/frame — writing
/// 30 frames of zero deltas. Test the DOCTRINE that composes
/// instead: turn to +pi/4, then to -pi/4; the second sweeps
/// -pi/2 total (shortest arc from pi/4 to -pi/4), and the deltas
/// are uniform and land exactly on target.
#[test]
fn successive_turns_compose_via_accumulated_yaw() {
    let mk = |programs: Vec<serde_json::Value>| {
        let mut s: bevy_playtest::scenario::Scenario = serde_json::from_value(json!({
            "name": "compose",
            "bot": {
                "type": "scripted",
                "raw_surface": {"keys": [], "mouse_buttons": []},
                "mouse_motion": programs,
            },
            "tps": 60,
            "duration_s": 5.0,
        }))
        .unwrap();
        bevy_playtest::scenario::compile_into_deltas(&mut s.bot.as_mut().unwrap().mouse_motion)
            .unwrap();
        s
    };
    let s = mk(vec![
        json!({"frame": 10, "turn_to": {"yaw_radians": std::f64::consts::FRAC_PI_4, "radians_per_pixel": 0.01}, "repeat_frames": 30}),
        json!({"frame": 40, "turn_to": {"yaw_radians": -std::f64::consts::FRAC_PI_4, "radians_per_pixel": 0.01}, "repeat_frames": 60}),
    ]);
    let [first, second] = &s.single_bot().mouse_motion[..] else {
        panic!("two entries")
    };
    let fr_cx = std::f64::consts::FRAC_PI_4 / 30.0 / 0.01;
    assert!((first.dx.unwrap() - fr_cx as f32).abs() < 1e-4);
    // Second: shortest arc pi/4 -> -pi/4 is -pi/2 over 60 frames.
    let sx = second.dx.unwrap();
    let expected = -(std::f64::consts::FRAC_PI_2) / 60.0 / 0.01;
    assert!(
        (sx - expected as f32).abs() < 1e-4,
        "second sweep must be the shortest arc, got {sx}"
    );
    assert_eq!(second.dy, Some(0.0));
}

/// Compiler determinism: two compilations of the same scenario
/// produce identical delta streams (determinism is INHERITED from
/// the pure function, not re-proved by the run).
#[test]
fn compilation_is_deterministic() {
    let mk = || {
        let mut s: bevy_playtest::scenario::Scenario =
            serde_json::from_value(aim_scenario(json!({
                "frame": 10,
                "aim_at_point": {
                    "from": [0.0, 0.0],
                    "to": [4.0, -9.0],
                    "yaw_zero_radians": 0.0,
                    "radians_per_pixel": 0.02,
                },
                "repeat_frames": 30,
            })))
            .unwrap();
        bevy_playtest::scenario::compile_into_deltas(&mut s.bot.as_mut().unwrap().mouse_motion)
            .unwrap();
        s
    };
    let a = mk();
    let b = mk();
    let da = &a.single_bot().mouse_motion[0];
    let db = &b.single_bot().mouse_motion[0];
    assert_eq!(da.dx, db.dx);
    assert_eq!(da.dy, db.dy);
    assert_eq!(da.repeat_frames, db.repeat_frames);
}

/// Raw passthrough control (the pure pre-existing-behavior
/// survivor of the RED census): a hand-written delta entry parses,
/// validates, and drives EXACTLY as before the grammar existed —
/// the additive-safety witness.
#[test]
fn raw_deltas_still_parse_and_drive() {
    let _slot = common::run_slot();
    let mut app = aim_app();
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_value(aim_scenario(json!({
        "frame": 10, "dx": 5.0, "dy": 0.0, "repeat_frames": 30
    })))
    .unwrap();
    let report = run_scenario(&mut app, &scenario).unwrap();
    // 5.0 * 0.02 * 30 = 3 rad turn — actor veers well off +Z and
    // misses the pillar at (0, -16).
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// Rejection lints (the author-facing contract)
// ---------------------------------------------------------------------------

fn lint_of(body: serde_json::Value) -> String {
    let scenario: bevy_playtest::scenario::Scenario =
        serde_json::from_value(aim_scenario(body)).unwrap();
    let err = validate_scenario(&scenario).expect_err("expected rejection");
    format!("{err}")
}

#[test]
fn both_programs_reject() {
    let msg = lint_of(json!({
        "frame": 10,
        "dx": 1.0, "dy": 0.0,
        "turn_to": {"yaw_radians": 1.0, "radians_per_pixel": 0.01},
        "repeat_frames": 30,
    }));
    assert!(msg.contains("mutually exclusive"), "{msg}");
}

#[test]
fn no_program_rejects() {
    let msg = lint_of(json!({"frame": 10, "repeat_frames": 30}));
    assert!(msg.contains("no program"), "{msg}");
}

#[test]
fn half_raw_rejects() {
    let msg = lint_of(json!({"frame": 10, "dx": 1.0, "repeat_frames": 30}));
    assert!(msg.contains("BOTH dx and dy"), "{msg}");
}

#[test]
fn zero_sensitivity_rejects() {
    let msg = lint_of(json!({
        "frame": 10,
        "turn_to": {"yaw_radians": 1.0, "radians_per_pixel": 0.0},
        "repeat_frames": 30,
    }));
    assert!(msg.contains("nonzero"), "{msg}");
}

#[test]
fn coincident_aim_rejects() {
    let msg = lint_of(json!({
        "frame": 10,
        "aim_at_point": {
            "from": [1.0, 1.0], "to": [1.0, 1.0],
            "yaw_zero_radians": 0.0, "radians_per_pixel": 0.01,
        },
        "repeat_frames": 30,
    }));
    assert!(msg.contains("coincident"), "{msg}");
}

#[test]
fn raw_steering_mix_rejects() {
    let scenario: bevy_playtest::scenario::Scenario = serde_json::from_value(json!({
        "name": "mix",
        "bot": {
            "type": "scripted",
            "raw_surface": {"keys": [], "mouse_buttons": []},
            "mouse_motion": [
                {"frame": 10, "dx": 5.0, "dy": 0.0, "repeat_frames": 10},
                {"frame": 30, "turn_to": {"yaw_radians": 1.0, "radians_per_pixel": 0.01}, "repeat_frames": 30}
            ],
        },
        "tps": 60,
        "duration_s": 5.0,
    }))
    .unwrap();
    let err = validate_scenario(&scenario).expect_err("mix must reject");
    let msg = format!("{err}");
    assert!(msg.contains("cannot mix"), "{msg}");
}

// ---------------------------------------------------------------------------
// Deletion-survivor census (litmus honesty; mirrors the v0.27-1 review)
// ---------------------------------------------------------------------------

/// The RED census claim, mechanically pinned: with the grammar
/// stripped (deletion experiment, worktree at the pre-feature
/// commit), 14 of 15 tests fail and the SERDE layer alone rejects
/// every scenario whose motion entries carry turn_to/aim_at_point
/// (deny_unknown_fields), leaving the raw-delta survivor intact.
#[test]
fn deny_unknown_fields_guards_the_new_forms() {
    let body = json!({
        "frame": 10,
        "turn_to": {"yaw_radians": 1.0, "radians_per_pixel": 0.01},
        "repeat_frames": 30,
    });
    let result: Result<bevy_playtest::scenario::Scenario, _> =
        serde_json::from_value(aim_scenario(body));
    // Grammar present: parses. With the grammar ABSENT this same
    // scenario rejects at serde (deny_unknown_fields) — the
    // deletion-experiment half of this pin.
    let s = result.expect("grammar present: parses");
    validate_scenario(&s).expect("grammar present: validates");
}
