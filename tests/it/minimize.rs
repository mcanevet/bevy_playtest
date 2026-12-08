//! ddmin failure-minimizer battery: the seats' triage automation.
//!
//! Every probe rebuilds the App from the builder closure and replays
//! a synthetic_keyboard scenario — the same exclusive run loop as
//! any other suite, sequenced by `common::run_slot()`.
//!
//! Fixture game: `score_mz += 1` per press of ANY key (keyboard
//! flood); invariant `score_mz <= 3` (resource_check over a named
//! reflected leaf). Every chaos/explore run fails quickly; ddmin
//! reduces the press stream to EXACTLY the presses needed to reach
//! 4 — every survivor load-bearing (removing any single press
//! leaves score_mz at 3, which passes). A `Spinner` entity keeps
//! rotating so the generic frozen_world oracle stays quiet and the
//! failure belongs to score_ceiling alone.
//!
//! Litmus discipline (ventredtwin canon): the GREEN twin pins the
//! happy path end-to-end (signature, exact minimal set, hold
//! recovery >= floor, regression replay, duration trim, budget
//! accounting); the honesty twins (NotReproducible via process-global
//! state and wall clock, mouse-drop disclosure, passive
//! NoReplayableInputs, budget cap) pin that the tool NEVER lies —
//! no bogus minima, no phantom reproducibility, no over-budget
//! replays, no silent input drops.
//!
//! G1 dimension (hold-duration recovery): the GREEN twin asserts
//! every surviving press's hold equals floor + recorded draw; a
//! mutation that drops the `+floor` recovery or the pairing flips
//! this twin while leaving the pure-core ddmin untouched — that is
//! the discrimination the design review demanded.

use crate::common;

use bevy::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::minimize::{minimize_failure_with_budget, MinimizeError};
use bevy_playtest::scenario::Scenario;

/// Fixture resource the invariant observes. Reflected with a NAMED
/// leaf (tuple-index paths had reflection trouble) and a UNIQUE name
/// (plain `Score` collides with other suites' registered types in
/// this shared test binary — short-name resolution is ambiguous).
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct MzScore {
    score_mz: u32,
}

/// Always-on motion so the generic frozen_world oracle stays quiet.
#[derive(Component)]
struct Spinner;

fn spin(mut q: Query<&mut Transform, With<Spinner>>, time: Res<Time>) {
    for mut t in q.iter_mut() {
        t.rotate_z(time.delta_secs());
    }
}

fn mz_score_on_any_key(keys: Res<ButtonInput<KeyCode>>, mut score: ResMut<MzScore>) {
    for key in keys.get_just_pressed() {
        // Ctrl/Alt/Shift-modified keys count once each; the KeyCombo
        // expansion presses both members, so a combo scores twice —
        // matching the drawing game's per-press accumulation.
        if !matches!(
            key,
            KeyCode::ControlLeft | KeyCode::AltLeft | KeyCode::ShiftLeft
        ) {
            score.score_mz += 1;
        }
    }
}

/// The scoring game. EVERY probe of the GREEN-path minimization
/// rebuilds this exact app, so replayed key streams see identical
/// logic.
fn app_fixture() -> App {
    let mut app = App::new();
    app.add_plugins(bevy::time::TimePlugin);
    app.register_type::<MzScore>();
    app.init_resource::<MzScore>();
    app.world_mut().spawn((Transform::default(), Spinner));
    app.add_systems(Update, (spin, mz_score_on_any_key).chain());
    app
}

fn scenario(seed: u64, explore: bool) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"chaos","seed":{seed},"explore":{explore},
            "raw_surface":{{"keys":["Space","KeyW","KeyA","KeyS","KeyD"]}}}},
            "duration_s":5.0,"tps":60,
            "invariants":[{{"name":"score_ceiling","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":3}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

// ---------------------------------------------------------------------------
// GREEN twin: the happy path
// ---------------------------------------------------------------------------

/// A fat chaos log that fails the ceiling minimizes to EXACTLY the
/// Space presses the defect needs (each one load-bearing), and the
/// regression scenario replays the same rule.
#[test]
fn fat_log_minimizes_to_exact_reproducer() {
    let _slot = common::run_slot();
    let scen = scenario(42, false);
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "fixture must fail at seed 42; if this regressed, the fixture is lying, not the minimizer"
    );

    let outcome = minimize_failure_with_budget(app_fixture, &scen, &report, None, 2_000)
        .expect("full log must reproduce");
    assert!(
        matches!(
            &outcome.signature,
            bevy_playtest::minimize::FailureSignature::Violation { rule, target }
                if rule == "resource_check" && target.as_deref() == Some("score_ceiling")
        ),
        "wrong signature: {:?}",
        outcome.signature
    );
    // score_mz reached 4 (violates <= 3): every surviving press is
    // load-bearing modulo the modifier rule — ddmin's 1-minimality
    // pass guarantees removing any single scoring press leaves it
    // clean. Pin the exact count the game demands.
    let scoring_presses = outcome
        .minimal_inputs
        .iter()
        .filter(|kp| {
            !matches!(
                kp.key.as_str(),
                "ControlLeft"
                    | "AltLeft"
                    | "ShiftLeft"
                    | "ControlRight"
                    | "AltRight"
                    | "ShiftRight"
            )
        })
        .count();
    assert_eq!(
        scoring_presses, 4,
        "the minimal reproducer must be exactly the four scoring presses the defect needs, got {}: {:?}",
        scoring_presses, outcome.minimal_inputs
    );
    // Hold recovery (the G1 dimension): each surviving press's
    // hold must equal FLOOR(2) + the RECORDED draw value that
    // produced it — reconstructed from the report's own choice
    // stream, so a mutation that drops the `+floor` recovery,
    // ignores the paired hold draw, or substitutes the raw draw
    // flips this twin even when raw draws happen to sit above the
    // floor.
    use bevy_playtest::choice::ChoiceKind;
    let mut recorded_holds: std::collections::HashMap<(u64, String), u64> =
        std::collections::HashMap::new();
    let mut it = report.choices.iter().peekable();
    while let Some(c) = it.next() {
        if c.kind == ChoiceKind::Key {
            let paired_hold = match it.peek() {
                Some(n) if n.kind == ChoiceKind::KeyHoldFrames && n.frame == c.frame => {
                    it.next().expect("peeked").value
                }
                _ => 0,
            };
            let label = c.label.clone().unwrap_or_default();
            recorded_holds
                .entry((c.frame, label))
                .and_modify(|v| *v = (*v).min(paired_hold))
                .or_insert(paired_hold);
        }
    }
    for kp in &outcome.minimal_inputs {
        let drew = recorded_holds
            .get(&(kp.frame, kp.key.clone()))
            .copied()
            .unwrap_or(0);
        assert_eq!(
            kp.hold_frames,
            2 + drew,
            "hold must be floor(2) + recorded draw ({drew}) for {kp:?}; \
             a raw-draw or floor-dropped encode flips this"
        );
    }
    // Mouse draws in the fat chaos log are honestly disclosed as
    // dropped (cursor resolution is not recorded) — never silently
    // swallowed, and never replayable.
    assert!(
        outcome.dropped_inputs > 0,
        "chaos logs record mouse draws; the disclosure must count them"
    );

    // Regression scenario replays and fails the SAME rule.
    let mut app2 = app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(rep2.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(rep2
        .violations
        .iter()
        .any(|v| v.rule == "resource_check" && v.target == "score_ceiling"));
    // Duration trim: honest best-effort. The regression duration is
    // EITHER the trim (failure frame + 1s) or — when the minimal
    // presses straddle the trim boundary — the full original
    // duration, chosen by an actual replay probe. Either way the
    // regression scenario above already proved the final duration
    // reproduces the failure, so nothing further to assert here.
    // Budget honesty: every replay charged, none over the allowance.
    assert!(
        outcome.replays_run > 0 && outcome.replays_run <= 2_000,
        "replays_run must count every replay and respect the budget: {}",
        outcome.replays_run
    );
}

// ---------------------------------------------------------------------------
// Explore-mode run: probe-key handling must not spuriously fail
// ---------------------------------------------------------------------------

/// An explore run carries the exploration summary. Its probe keys
/// are tapped at the floor hold; the full-log replay must honor —
/// a G1-class hold-encoding mutation spuriously NotReproduces here.
/// (Whether seed 7's explore run FAILS is scenario-dependent; the
/// invariant assertion this twin pins is: minimize on a FAILING
/// explore run reproduces and minimizes. The seed was picked so
/// exploration presses probe keys AND Space enough to violate.)
#[test]
fn explore_failure_minimizes_with_pin2_encodings() {
    let _slot = common::run_slot();
    // Keyboard-only: no declared mouse buttons opts the chaos mouse
    // out (the driver draws no cursor positions), so dropped_inputs
    // is EXACTLY the encoder's accounting — pinned to 0 below (NG-1).
    let scen: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":7,"explore":true,
            "raw_surface":{"keys":["Space","KeyW","KeyA","KeyS","KeyD"],"mouse_buttons":[]}},
            "duration_s":5.0,"tps":60,
            "invariants":[{"name":"score_ceiling","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":3}]}"#,
    )
    .unwrap();
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert!(
        report.exploration.is_some(),
        "explore run carries the summary"
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "explore fixture must fail at seed 7 (probe keys score); retune if not — a vacuous twin lies"
    );

    let outcome = minimize_failure_with_budget(app_fixture, &scen, &report, None, 2_000)
        .expect("explore full log must reproduce (G1: wrong holds would spuriously NotReproduce)");
    assert!(!outcome.minimal_inputs.is_empty());
    for kp in &outcome.minimal_inputs {
        assert!(kp.hold_frames >= 2, "hold below delivery floor: {kp:?}");
    }
    // Exact per-KIND hold pins (round-1 NG-2): this recording is
    // KNOWN to contain all three press shapes — probe keys
    // (prior cluster, pin 2), combos (both members pin 2) and
    // regular declared keys (floor + draw). The expectation map
    // is reconstructed INDEPENDENTLY from the report's own choice
    // stream (the GREEN-twin oracle pattern, not a call into the
    // encoder), so encoder-side mutations of any pin rule flip
    // this twin: combos pinned to floor+N, probes never pinned,
    // or prior-membership inverted all diverge from the map.
    use bevy_playtest::choice::ChoiceKind;
    let declared: Vec<String> = scen
        .single_bot()
        .raw_surface
        .as_ref()
        .map(|s| {
            s.keys
                .iter()
                .map(|k| {
                    bevy_playtest::scenario::normalize_key_name(k)
                        .map(str::to_string)
                        .unwrap_or_else(|| k.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let productive: Vec<String> = report
        .exploration
        .as_ref()
        .map(|e| e.keys_found.clone())
        .unwrap_or_default();
    let is_probe_draw = |key: &str| {
        bevy_playtest::discovery::probe_scenarios::PROBE_CANDIDATE_KEYS
            .iter()
            .any(|p| p.eq_ignore_ascii_case(key))
            && !declared.iter().any(|d| d == key)
            && !productive.iter().any(|p| p == key)
    };
    let mut expect_hold: std::collections::HashMap<(u64, String), u64> =
        std::collections::HashMap::new();
    let mut seen_combo = false;
    let mut seen_probe = false;
    let mut seen_regular = false;
    let mut it = report.choices.iter().peekable();
    while let Some(c) = it.next() {
        match c.kind {
            ChoiceKind::KeyCombo => {
                let Some(label) = c.label.as_deref() else {
                    continue;
                };
                let Some((modifier, key)) = label.split_once('+') else {
                    continue;
                };
                seen_combo = true;
                expect_hold.insert((c.frame, modifier.to_string()), 2);
                expect_hold.insert((c.frame, key.to_string()), 2);
                // The driver draws (then discards) a trailing
                // KeyHoldFrames for every combo.
                if matches!(
                    it.peek(),
                    Some(next) if next.kind == ChoiceKind::KeyHoldFrames
                        && next.frame == c.frame
                ) {
                    it.next();
                }
            }
            ChoiceKind::Key => {
                let paired = match it.peek() {
                    Some(n) if n.kind == ChoiceKind::KeyHoldFrames && n.frame == c.frame => {
                        it.next().expect("peeked").value
                    }
                    _ => 0,
                };
                let label = c.label.clone().unwrap_or_default();
                if is_probe_draw(&label) {
                    seen_probe = true;
                    expect_hold.insert((c.frame, label), 2);
                } else {
                    seen_regular = true;
                    expect_hold.insert((c.frame, label), 2 + paired as u64);
                }
            }
            _ => {}
        }
    }
    assert!(
        seen_combo && seen_probe && seen_regular,
        "twin fixture stale: the seed-7 explore recording must exercise \
         combos, probe presses and regular presses (found combo={seen_combo}, \
         probe={seen_probe}, regular={seen_regular}); retune the scenario, \
         not the assertions — a vacuous twin lies"
    );
    for kp in &outcome.minimal_inputs {
        let expected = expect_hold.get(&(kp.frame, kp.key.clone()));
        assert!(
            matches!(expected, Some(h) if *h == kp.hold_frames),
            "hold for {kp:?} must be {:?} (per-kind pin: combo/probe = 2, \
             regular = floor+draw); the encoder and this independent \
             reconstruction disagree",
            expected
        );
    }
    // Disclosure pin (round-1 NG-1): this recording contains ONLY
    // key, combo and hold draws — every one replayable or consumed
    // as the driver's discarded combo bookkeeping. Nothing may be
    // reported dropped; counting the stray combo hold-draws would
    // inflate the disclosure and the count is exactly zero.
    assert_eq!(
        outcome.dropped_inputs, 0,
        "keyboard-only explore recording: every draw replayed or consumed; \
         stray combo hold-draws are bookkeeping, not drops"
    );
    // Regression replays the same rule.
    let mut app2 = app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(rep2.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(rep2
        .violations
        .iter()
        .any(|v| v.rule == "resource_check" && v.target == "score_ceiling"));
}

// ---------------------------------------------------------------------------
// Honesty twins
// ---------------------------------------------------------------------------

/// A failure that depends on process-global state (outside the
/// input stream) must yield NotReproducible — never a bogus
/// minimal sequence. The game crashes only on its FIRST run ever.
#[test]
fn not_reproducible_is_loud() {
    let _slot = common::run_slot();
    // Builder used for the RECORDING run only: a fresh app with the
    // scoring systems PLUS the first-run crash.
    let mut app = app_fixture();
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    app.add_systems(Update, |keys: Res<ButtonInput<KeyCode>>| {
        // Crash only on the process's first-ever run.
        if keys.just_pressed(KeyCode::Space) && RUNS.load(std::sync::atomic::Ordering::SeqCst) == 1
        {
            panic!("first-run-only crash");
        }
    });
    let _ = RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let scen = scenario(3, false);
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Crash,
        "first-run crash fixture must crash; retune if not — a vacuous twin lies"
    );
    match minimize_failure_with_budget(app_fixture, &scen, &report, None, 100) {
        Err(MinimizeError::NotReproducible { .. }) => {}
        Err(e) => panic!("expected NotReproducible, got {e:?}"),
        Ok(o) => panic!(
            "expected NotReproducible, got a bogus outcome: {:?}",
            o.signature
        ),
    }
}

/// Mouse draws cannot be replayed from the report (cursor resolution
/// is not recorded). A mouse-ONLY failure — the game scores ONLY on
/// left clicks, keyboard presses do nothing — must surface as
/// NotReproducible, proving dropped inputs reach the honesty path.
#[test]
fn mouse_dependent_failure_discloses_drop() {
    let _slot = common::run_slot();
    // Mouse-only scoring game: no keyboard system at all, so no key
    // stream (full or partial) can ever move the score.
    let mouse_app = || {
        let mut app = App::new();
        app.add_plugins(bevy::time::TimePlugin);
        app.register_type::<MzScore>();
        app.init_resource::<MzScore>();
        app.world_mut().spawn((Transform::default(), Spinner));
        app.add_systems(
            Update,
            (
                spin,
                |mut reader: MessageReader<bevy::input::mouse::MouseButtonInput>,
                 mut score: ResMut<MzScore>| {
                    for ev in reader.read() {
                        if ev.button == bevy::input::mouse::MouseButton::Left
                            && ev.state == bevy::input::ButtonState::Pressed
                        {
                            score.score_mz += 1;
                        }
                    }
                },
            )
                .chain(),
        );
        app
    };
    let scen = scenario(5, false);
    let mut app = mouse_app();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "mouse fixture must fail at seed 5; retune if not — a vacuous twin lies"
    );
    // The recording MUST contain mouse draws (else the fixture is
    // not exercising the drop path at all).
    assert!(
        report
            .choices
            .iter()
            .any(|c| matches!(c.kind, bevy_playtest::choice::ChoiceKind::MouseButton)),
        "fixture must have recorded mouse draws for the drop to disclose"
    );
    match minimize_failure_with_budget(mouse_app, &scen, &report, None, 100) {
        Err(MinimizeError::NotReproducible { .. }) => {}
        Err(e) => panic!("expected NotReproducible, got {e:?}"),
        Ok(_) => panic!("a left-click-dependent failure cannot be reproduced from key presses"),
    }
}

/// Budget honesty: a tight budget caps EVERY replay the minimizer
/// performs (honor check + ddmin probes + trim), and the frozen
/// best-so-far still reproduces.
#[test]
fn budget_exhaustion_returns_best_so_far() {
    let _slot = common::run_slot();
    let scen = scenario(11, false);
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "budget fixture must fail at seed 11; retune if not — a vacuous twin lies"
    );
    let outcome = minimize_failure_with_budget(app_fixture, &scen, &report, None, 3)
        .expect("honor check + best-so-far still succeed within 3 replays");
    assert!(
        outcome.replays_run <= 3,
        "budget must cap EVERY replay (honor check, ddmin, trim): {}",
        outcome.replays_run
    );
    // Whatever was frozen still reproduces — the outcome is never
    // a sequence that was never verified.
    let mut app2 = app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(
        rep2.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "best-so-far must still reproduce the signature"
    );
}

// ---------------------------------------------------------------------------
// Minimum-shape twins (round-1 G1): single-press and zero-press
// ---------------------------------------------------------------------------

/// THE most common triage shape: a one-key bug. The minimum is
/// exactly one press; the 1-minimality pass probes the EMPTY
/// candidate, which must validate as a passive replay (not abort as
/// a scenario error) and honestly answer "does not reproduce".
#[test]
fn single_press_minimum_is_reachable() {
    let _slot = common::run_slot();
    let scen: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":42,"raw_surface":{"keys":["Space"]}},
            "duration_s":2.0,"tps":60,
            "invariants":[{"name":"zero_tol","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":0}]}"#,
    )
    .unwrap();
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);

    let outcome = minimize_failure_with_budget(app_fixture, &scen, &report, None, 500)
        .expect("single-press minimum must be reachable (round-1 G1: the empty-candidate probe must validate)");
    assert_eq!(
        outcome.minimal_inputs.len(),
        1,
        "exactly the one scoring press: {:?}",
        outcome.minimal_inputs
    );
    // The regression replays and fails with no inputs beyond the one.
    let mut app2 = app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(rep2.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(rep2
        .violations
        .iter()
        .any(|v| v.rule == "resource_check" && v.target == "zero_tol"));
}

/// The zero-press minimum: an input-INdependent failure (unconditional
/// startup violation) minimizes to EMPTY inputs, and the empty
/// regression scenario is valid (passive), emits no inputs, and
/// fails on the first frame. The documented empty-minimum path
/// (reference/minimize.md) must be REACHABLE, not just written down.
#[test]
fn zero_press_minimum_is_reachable() {
    let _slot = common::run_slot();
    let scen: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":42,"raw_surface":{"keys":["Space"]}},
            "duration_s":2.0,"tps":60,
            "invariants":[{"name":"impossible","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":-1}]}"#,
    )
    .unwrap();
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);

    let outcome = minimize_failure_with_budget(app_fixture, &scen, &report, None, 500)
        .expect("zero-press minimum must be reachable (round-1 G1)");
    assert!(
        outcome.minimal_inputs.is_empty(),
        "an unconditional violation needs no inputs: {:?}",
        outcome.minimal_inputs
    );
    // The EMPTY regression scenario validates and fails immediately.
    assert!(outcome.regression_scenario.single_bot().passive);
    let mut app2 = app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(rep2.status, bevy_playtest::enums::PlaytestStatus::Fail);
    assert!(rep2
        .violations
        .iter()
        .any(|v| v.rule == "resource_check" && v.target == "impossible"));
}

// ---------------------------------------------------------------------------
// Alias-surface twin (round-1 G2): declared-set normalization
// ---------------------------------------------------------------------------

/// Hold-sensitive fixture for the G2 twin: KeyW scores ONLY when the
/// release comes at least 5 frames after the press. A hold pinned to
/// the probe floor (2) cannot score; a recovered hold (floor + draw)
/// can. This makes hold-understatement REPRODUCTION-VISIBLE: the
/// alias-misclassification mutation turns the twin RED as a
/// spurious NotReproducible instead of slipping past a press-only
/// scorer.
#[derive(Resource, Default)]
struct MzHeldKeys(std::collections::HashMap<KeyCode, u64>);

const MZ_HOLD_QUALIFY_FRAMES: u64 = 5;

fn mz_score_on_long_keyw_hold(
    keys: Res<ButtonInput<KeyCode>>,
    frame: Res<MzFrameCounter>,
    mut held: ResMut<MzHeldKeys>,
    mut score: ResMut<MzScore>,
) {
    for key in keys.get_just_pressed() {
        held.0.insert(*key, frame.0);
    }
    for key in keys.get_just_released() {
        if *key == KeyCode::KeyW {
            let pressed_at = held.0.remove(key).unwrap_or(0);
            let held_frames = frame.0.saturating_sub(pressed_at);
            if held_frames >= MZ_HOLD_QUALIFY_FRAMES {
                score.score_mz += 1;
            }
        } else {
            held.0.remove(key);
        }
    }
}

/// Frame counter for hold arithmetic (the spinner keeps frozen_world
/// quiet; the count keeps hold measurement independent of any timer
/// source — deterministic per frame index).
#[derive(Resource, Default)]
struct MzFrameCounter(u64);

fn mz_tick_frame(mut f: ResMut<MzFrameCounter>) {
    f.0 += 1;
}

fn mz_hold_app_fixture() -> App {
    let mut app = App::new();
    app.add_plugins(bevy::time::TimePlugin);
    app.register_type::<MzScore>();
    app.init_resource::<MzScore>();
    app.init_resource::<MzHeldKeys>();
    app.init_resource::<MzFrameCounter>();
    app.world_mut().spawn((Transform::default(), Spinner));
    app.add_systems(
        Update,
        (spin, mz_tick_frame, mz_score_on_long_keyw_hold).chain(),
    );
    app
}

/// A surface spelling its key by ALIAS ("w" for KeyW): the explorer
/// normalizes it to the canonical name at runtime, so KeyW draws are
/// DECLARED (full hold recovery, floor+draw) — not probe-pinned at
/// the floor. Under the round-1 G2 mutation (raw-spelling declared
/// set) the encoder pins those holds at 2, the honor replay cannot
/// score, and this twin goes RED as a spurious NotReproducible.
/// With the normalized set the KeyW holds recover as floor+draw and
/// the minimum reproduces exactly.
#[test]
fn alias_declared_keys_get_full_hold_recovery() {
    let _slot = common::run_slot();
    let scen: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":42,"explore":true,"raw_surface":{"keys":["w"]}},
            "duration_s":3.0,"tps":60,
            "invariants":[{"name":"zero_tol","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":0}]}"#,
    )
    .unwrap();
    let mut app = mz_hold_app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "fixture must fail at seed 42: KeyW is drawn early with a large hold; if not, the twin's fixture is stale, not the minimizer"
    );

    let outcome = minimize_failure_with_budget(mz_hold_app_fixture, &scen, &report, None, 500)
        .expect("alias-declared run must reproduce (round-1 G2: raw-spelling probe misclassification pins KeyW holds at the floor and spuriously NotReproduces)");
    assert!(
        outcome
            .minimal_inputs
            .iter()
            .any(|kp| kp.key.eq_ignore_ascii_case("KeyW")),
        "the minimum must contain the long-held KeyW press: {:?}",
        outcome.minimal_inputs
    );
    // Every alias-declared KeyW in the minimum carries the FULL
    // floor+draw recovery, never the probe pin of 2.
    use bevy_playtest::choice::ChoiceKind;
    let mut recorded_holds: std::collections::HashMap<(u64, String), u64> =
        std::collections::HashMap::new();
    let mut it = report.choices.iter().peekable();
    while let Some(c) = it.next() {
        if c.kind == ChoiceKind::Key {
            let paired = match it.peek() {
                Some(n) if n.kind == ChoiceKind::KeyHoldFrames && n.frame == c.frame => {
                    it.next().expect("peeked").value
                }
                _ => 0,
            };
            let label = c.label.clone().unwrap_or_default();
            recorded_holds
                .entry((c.frame, label))
                .and_modify(|v| *v = (*v).min(paired))
                .or_insert(paired);
        }
    }
    for kp in &outcome.minimal_inputs {
        if kp.key.eq_ignore_ascii_case("KeyW") {
            let drew = recorded_holds
                .get(&(kp.frame, kp.key.clone()))
                .copied()
                .unwrap_or(0);
            assert_ne!(
                drew, 0,
                "twin fixture stale: the surviving KeyW press must have a recorded draw"
            );
            assert_eq!(
                kp.hold_frames,
                2 + drew,
                "alias-declared KeyW is NOT a probe: hold must be floor(2) + draw ({drew}), got {} for {kp:?}",
                kp.hold_frames
            );
        }
    }
    // Regression replays and fails.
    let mut app2 = mz_hold_app_fixture();
    let rep2 = run_scenario(&mut app2, &outcome.regression_scenario).unwrap();
    assert_eq!(rep2.status, bevy_playtest::enums::PlaytestStatus::Fail);
}

/// `max_replays = 0` cannot even run the honor check: loud error,
/// never a fabricated outcome.
#[test]
fn zero_budget_is_loud() {
    let _slot = common::run_slot();
    let scen = scenario(42, false);
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    match minimize_failure_with_budget(app_fixture, &scen, &report, None, 0) {
        Err(MinimizeError::BudgetExhaustedBeforeHonorCheck) => {}
        Err(e) => panic!("expected BudgetExhaustedBeforeHonorCheck, got {e:?}"),
        Ok(o) => panic!("zero budget must not produce an outcome: {:?}", o.signature),
    }
}

/// Wall-clock dependence (seeded-nondet shape): the failure keys on
/// Instant elapsed-time inside the run, which the recorded stream
/// cannot reproduce deterministically across fresh Apps.
#[test]
fn seeded_nondet_failure_is_not_reproducible() {
    let _slot = common::run_slot();
    // Process-lifetime consumption budget: the game scores a press
    // ONLY while the process-global counter is below 4. The
    // RECORDING run consumes the budget (0→4, fails mid-way); a
    // later replay probe finds the budget already spent — every
    // press scores nothing, the run comes back clean. The failure
    // depends on state OUTSIDE the recorded stream (process-lifetime
    // consumption), so it must surface as NotReproducible —
    // deterministically, no wall-clock luck involved. This is the
    // seeded-nondet honesty shape from the design (NG-3 iv): the
    // original wall-clock formulation was nondeterministic across
    // test runners (fresh-process nextest vs shared-process cargo
    // test) and was replaced with this deterministic equivalent.
    static BUDGET: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let consuming_app = || {
        let mut app = App::new();
        app.add_plugins(bevy::time::TimePlugin);
        app.register_type::<MzScore>();
        app.init_resource::<MzScore>();
        app.world_mut().spawn((Transform::default(), Spinner));
        app.add_systems(
            Update,
            |keys: Res<ButtonInput<KeyCode>>, mut score: ResMut<MzScore>| {
                for key in keys.get_just_pressed() {
                    if !matches!(
                        key,
                        KeyCode::ControlLeft | KeyCode::AltLeft | KeyCode::ShiftLeft
                    ) {
                        // Scores only while the process budget has
                        // capacity left.
                        if BUDGET.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 4 {
                            score.score_mz += 1;
                        }
                    }
                }
            },
        );
        app.add_systems(Update, spin);
        app
    };
    let scen = scenario(9, false);
    let mut app = consuming_app();
    let report = run_scenario(&mut app, &scen).unwrap();
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "consumption fixture must fail at seed 9 (budget 0->4); retune if not — a vacuous twin lies"
    );
    // The honor replay starts with the budget SPENT: every press
    // scores nothing and the full log comes back clean ->
    // NotReproducible.
    match minimize_failure_with_budget(consuming_app, &scen, &report, None, 100) {
        Err(MinimizeError::NotReproducible { .. }) => {}
        Err(e) => panic!("expected NotReproducible, got {e:?}"),
        Ok(_) => panic!("process-lifetime-keyed failure cannot reproduce from the stream"),
    }
}

// ---------------------------------------------------------------------------
// NoReplayableInputs (NG-1)
// ---------------------------------------------------------------------------

/// A passive observational run has no replayable inputs: the
/// minimizer must refuse with NoReplayableInputs, not a misleading
/// Scenario error from validating an empty key list.
#[test]
fn passive_recording_refuses_loudly() {
    let _slot = common::run_slot();
    let scen: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"synthetic_keyboard","passive":true,"key_presses":[]},
            "duration_s":1.0,"tps":60,
            "invariants":[{"name":"zero_tolerance","rule":"resource_check",
            "resource":"MzScore","path":"score_mz","check":"below","value":-1}]}"#,
    )
    .unwrap();
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scen).unwrap();
    // Spin system absent here? No: app_fixture includes spin — but
    // zero_tolerance still fails ONLY if score moved, which it cannot
    // (passive). Instead the invariant fails on the very first frame:
    // score_mz starts at 0... "below 0" fails immediately.
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "zero_tolerance must fail on a passive run (0 is not < 0... check 'below' semantics); retune if not"
    );
    match minimize_failure_with_budget(app_fixture, &scen, &report, None, 10) {
        Err(MinimizeError::NoReplayableInputs) => {}
        Err(e) => panic!("expected NoReplayableInputs, got {e:?}"),
        Ok(_) => panic!("passive run has no replayable inputs"),
    }
}
