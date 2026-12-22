//! Multi-bot scenario twins (RED-first, memo
//! `.local/design-multi-bot-scenarios.md`): the co-op grammar —
//! `bots: Vec<BotConfig>` alongside the singular `bot` — driving
//! TWO independent scripted players against one merged input
//! stream, exactly like two physical keyboards on one machine.
//!
//! RED status (litmus-first, committed before the grammar): every
//! twin below calls for the MULTI-BOT surface, and pre-grammar the
//! `bots` key itself rejects — `deny_unknown_fields` "unknown
//! field `bots`" at parse. Each twin asserts the FEATURE outcome it
//! will watch once the grammar exists, so the RED mode is the
//! load-rejection flavor (the captures-phase-1 precedent e086f19e:
//! absence-of-grammar, right-reason RED). The verbatim RED modes
//! are recorded in `.local/red-twin-record-multi-bots.md`.
//!
//! Fixture discipline: Mb-prefixed types (the Score-collision
//! lesson), run_slot gated (run_scenario holds process-global
//! exclusive capture state). T-multi-1 is feature-gated behind
//! `input-readers` like the bei_reader suite (the census it reads
//! only exists under the feature).

use crate::common;

use bevy::prelude::*;
use bevy_app::App;
use bevy_input::keyboard::KeyboardInput;
use bevy_input::ButtonState;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::validate_scenario;
use bevy_playtest::scenario::Scenario;

// NOTE (deliberate, per the RED discipline): no WindowEvent import
// here — the wrapped-form delivery is already pinned by the
// wrapped_keyboard suite; this suite pins the MERGED-stream
// semantics (attribution, order, per-bot edges), which live on the
// raw `KeyboardInput` channel.

// ---------------------------------------------------------------------------
// Fixture: a minimal TWO-KEYBOARD app — two avatars, disjoint key
// sets, ButtonInput-driven movement. TRINC-shaped: each "player"
// owns a rig; the merged stream moves both.
// ---------------------------------------------------------------------------

#[derive(Component)]
struct MbAvatar {
    player: usize,
}

/// Movement mapping: player 0 on KeyD, player 1 on ArrowRight
/// (disjoint key sets — the couch-co-op convention); every mapped
/// key advances +X, so both players march toward the door.
fn mb_move_keys(player: usize) -> Vec<KeyCode> {
    match player {
        0 => vec![KeyCode::KeyD],
        _ => vec![KeyCode::ArrowRight],
    }
}

fn mb_movement_system(
    mut avatars: Query<(&MbAvatar, &mut Transform)>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    for (avatar, mut t) in avatars.iter_mut() {
        for k in &mb_move_keys(avatar.player) {
            if keys.pressed(*k) {
                t.translation.x += 1.0;
            }
        }
    }
}

/// Two avatars, one per rig, at distinct start positions.
fn mb_two_avatar_app() -> App {
    mb_two_avatar_app_at(-10.0, 10.0)
}

/// Two avatars at caller-chosen x positions (the doorway fixture
/// needs them neck-and-neck).+x-far/-x-far symmetric variants are
/// not needed: the movement rig always marches +X.
fn mb_two_avatar_app_at(x0: f32, x1: f32) -> App {
    bevy_playtest::report::__internal::ensure_global_subscriber();
    let mut app = App::new();
    app.add_systems(Startup, move |mut commands: Commands| {
        commands.spawn(Transform::from_xyz(0.0, 0.0, 0.0));
        commands.spawn((MbAvatar { player: 0 }, Transform::from_xyz(x0, 0.0, 0.0)));
        commands.spawn((MbAvatar { player: 1 }, Transform::from_xyz(x1, 0.0, 0.0)));
    });
    app.add_systems(Update, mb_movement_system);
    app
}

/// A two-bot scenario: bot 0 on player-0 keys, bot 1 on player-1
/// keys, both acting at the SAME frames (the interleave proof).
fn mb_two_bot_scenario() -> Scenario {
    serde_json::from_str(
        r#"{
        "name": "mb-interleave",
        "bots": [
            {"type": "scripted",
             "key_presses": [
                {"frame": 10, "key": "d", "hold_frames": 5},
                {"frame": 12, "key": "d", "hold_frames": 3}
             ]},
            {"type": "scripted",
             "key_presses": [
                {"frame": 10, "key": "right", "hold_frames": 5},
                {"frame": 12, "key": "right", "hold_frames": 3}
             ]}
        ],
        "duration_s": 1.0, "tps": 60
    }"#,
    )
    .expect("RED twin scenario parses once the multi-bot grammar lands")
}

// ---------------------------------------------------------------------------
// T-multi-2: interleave proof + tape fidelity
// ---------------------------------------------------------------------------

/// Probe counting raw `KeyboardInput` presses per canonical key,
/// in arrival order (author order: bot 0 before bot 1).
#[derive(Resource, Default)]
struct MbKeyOrderProbe {
    pressed: Vec<String>,
}

fn mb_key_order_probe(
    mut probe: ResMut<MbKeyOrderProbe>,
    mut events: MessageReader<KeyboardInput>,
) {
    for ev in events.read() {
        if ev.state == ButtonState::Pressed {
            probe.pressed.push(format!("{:?}", ev.key_code));
        }
    }
}

/// T-multi-2: both bots press DIFFERENT keys at the same frame;
/// the merged stream shows BOTH presses on that frame, in author
/// order (bot 0 before bot 1). The one-frame-lag contract holds
/// per-stream: the ButtonInput translation lands the next
/// PreUpdate, and BOTH avatars move under their own rig's keys.
#[test]
fn t_multi_2_interleaved_presses_share_one_stream_in_author_order() {
    let _slot = common::run_slot();
    let scenario = mb_two_bot_scenario();

    let mut app = mb_two_avatar_app();
    app.insert_resource(MbKeyOrderProbe::default());
    app.add_systems(Update, mb_key_order_probe);
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    crate::golden::check(
        "multi_bots__t_multi_2_interleaved_presses_share_one_stream_in_author_order",
        &report,
    );

    // Both rigs' keys reach the engine channel — the trace is the
    // delivery witness (undelivered would disclose).
    for code in ["KeyD", "ArrowRight"] {
        let entry = report
            .input_trace
            .iter()
            .find(|t| t.code == code && t.frame == 10)
            .or_else(|| report.input_trace.iter().find(|t| t.code == code));
        assert!(
            entry.is_some(),
            "the merged stream must carry {code} (T-multi-2 interleave): trace {:?}",
            report.input_trace
        );
    }
    // Author order: bot 0's same-frame press precedes bot 1's.
    // Frame 10 carries KeyD then ArrowRight, frame 12 the same
    // pair again.
    let probe = app.world().resource::<MbKeyOrderProbe>();
    let idx = |needle: &str| probe.pressed.iter().position(|p| p == needle);
    let (d, right) = (idx("KeyD"), idx("ArrowRight"));
    assert!(
        d.is_some() && right.is_some(),
        "both presses seen: {:?}",
        probe.pressed
    );
    assert!(
        d.unwrap() < right.unwrap(),
        "author order: bot 0's KeyD precedes bot 1's ArrowRight (got {:?})",
        probe.pressed
    );
    assert_eq!(
        probe.pressed,
        vec!["KeyD", "ArrowRight", "KeyD", "ArrowRight"],
        "the merged tape in author order, frame 10 then frame 12: {:?}",
        probe.pressed
    );

    // BOTH avatars moved under the merged stream — the co-op wire.
    // Each started at its own x and marched +X: 5 frames of D and
    // 3 more (plus one-frame ButtonInput lag) both move everyone.
    let mut avatars = app.world_mut().query::<(&MbAvatar, &Transform)>();
    let xs: Vec<(usize, f32)> = avatars
        .iter(app.world())
        .map(|(a, t)| (a.player, t.translation.x))
        .collect();
    let x_of = |player: usize| {
        xs.iter()
            .find(|(p, _)| *p == player)
            .map(|(_, x)| *x)
            .expect("avatar present")
    };
    assert!(
        x_of(0) > -10.0 && x_of(1) > 10.0,
        "both avatars must advance (T-multi-2 drives two players): [{}, {}]",
        x_of(0),
        x_of(1)
    );

    // P1 (round-1, the memo's law-3 discrimination arm): a ONE-BOT
    // control pressing the SAME two keys at the SAME frames must
    // produce a BYTE-IDENTICAL input_trace — the merged stream is
    // the only game-visible artifact, and it cannot tell two
    // keyboards from one. Bot attribution is author-side only.
    // This is the anti-"the harness did something special for
    // fleets" control: whatever the multi-bot path emits must be
    // exactly what the battle-tested single-bot pipeline emits for
    // the same physical inputs.
    let control: Scenario = serde_json::from_str(
        r#"{
        "name": "mb-interleave-control",
        "bot": {"type": "scripted",
             "key_presses": [
                {"frame": 10, "key": "d", "hold_frames": 5},
                {"frame": 12, "key": "d", "hold_frames": 3},
                {"frame": 10, "key": "right", "hold_frames": 5},
                {"frame": 12, "key": "right", "hold_frames": 3}
             ]},
        "duration_s": 1.0, "tps": 60
    }"#,
    )
    .expect("one-bot control parses (singular form is valid)");
    let mut ctrl_app = mb_two_avatar_app();
    ctrl_app.insert_resource(MbKeyOrderProbe::default());
    ctrl_app.add_systems(Update, mb_key_order_probe);
    let ctrl_report = run_scenario(&mut ctrl_app, &control).expect("control run completes");
    // Byte-compare the SERIALIZED traces (the report file's own
    // bytes — stronger than field-by-field, and the honest
    // definition of "byte-identical").
    let trace_bytes = |r: &bevy_playtest::report::PlaytestReport| {
        serde_json::to_vec(r.input_trace.as_slice()).expect("trace serializes")
    };
    assert_eq!(
        trace_bytes(&report),
        trace_bytes(&ctrl_report),
        "law-3: the merged tape is key-order-only — one bot pressing \
         the same keys at the same frames must leave a byte-identical \
         trace (multi: {:?}, control: {:?})",
        report.input_trace,
        ctrl_report.input_trace
    );
    // And the merged MESSAGE order matched too (the probe tape):
    // author order in the fleet equals chronological order in the
    // control (same frames, same keys).
    assert_eq!(
        ctrl_app.world().resource::<MbKeyOrderProbe>().pressed,
        vec!["KeyD", "ArrowRight", "KeyD", "ArrowRight"],
        "the control's message order matches the fleet's author order"
    );
}

// ---------------------------------------------------------------------------
// T-multi-3: same-key contention (D-1, per-bot messages)
// ---------------------------------------------------------------------------

#[derive(Resource, Default, Debug)]
struct MbEdgeProbe {
    events: Vec<(String, ButtonState)>,
}

fn mb_edge_probe(mut probe: ResMut<MbEdgeProbe>, mut events: MessageReader<KeyboardInput>) {
    for ev in events.read() {
        probe.events.push((format!("{:?}", ev.key_code), ev.state));
    }
}

/// T-multi-3: two bots press the SAME key at the same frame with
/// EQUAL holds — per-bot physical parity (memo D-1) means TWO
/// Pressed and TWO Released messages, exactly like two people
/// hammering the same key on two keyboards. A single
/// refcount-suppressed pair would be a stream no hardware can
/// produce.
#[test]
fn t_multi_3_same_key_overlap_emits_per_bot_messages() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{
        "name": "mb-same-key",
        "bots": [
            {"type": "scripted",
             "key_presses": [{"frame": 10, "key": "space", "hold_frames": 5}]},
            {"type": "scripted",
             "key_presses": [{"frame": 10, "key": "space", "hold_frames": 5}]}
        ],
        "duration_s": 1.0, "tps": 60
    }"#,
    )
    .expect("scenario parses once the multi-bot grammar lands");

    let mut app = mb_two_avatar_app();
    app.insert_resource(MbEdgeProbe::default());
    app.add_systems(Update, mb_edge_probe);
    run_scenario(&mut app, &scenario).expect("run completes");

    let probe = app.world().resource::<MbEdgeProbe>();
    let space_events: Vec<(String, ButtonState)> = probe
        .events
        .iter()
        .filter(|(code, _)| code == "Space")
        .cloned()
        .collect();
    let pressed = space_events
        .iter()
        .filter(|(_, s)| *s == ButtonState::Pressed)
        .count();
    let released = space_events
        .iter()
        .filter(|(_, s)| *s == ButtonState::Released)
        .count();
    assert_eq!(
        (pressed, released),
        (2, 2),
        "D-1 per-bot parity: two overlapping same-key holds emit 2 Pressed + 2 \
         Released (two physical keyboards), got {space_events:?}"
    );
}

// ---------------------------------------------------------------------------
// T-multi-4: two-player doorway law proof
// ---------------------------------------------------------------------------

/// T-multi-4: the TRINC doorway — two scripted avatars walk into the
/// same one-wide doorway; the lower-id-wins contention resolves
/// (avatar 0 passes, avatar 1 waits).
#[test]
fn t_multi_4_two_players_through_the_doorway_resolve_by_id() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{
        "name": "mb-doorway",
        "bots": [
            {"type": "scripted",
             "key_presses": [
                {"frame": 5, "key": "d", "hold_frames": 40}
             ]},
            {"type": "scripted",
             "key_presses": [
                {"frame": 5, "key": "right", "hold_frames": 40}
             ]}
        ],
        "duration_s": 1.0, "tps": 60
    }"#,
    )
    .expect("scenario parses once the multi-bot grammar lands");

    // Same law on a plain run, whose world we CAN inspect: both
    // scripted players live through the doorway, and the law held
    // (lower id advanced farther; neither clip through the band).
    let mut app = mb_doorway_app();
    let report = bevy_playtest::run_scenario(&mut app, &scenario).expect("run completes");
    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
        "{:?}",
        report.violations
    );
    let mut avatars = app.world_mut().query::<(&MbAvatar, &Transform)>();
    let xs: Vec<(usize, f32)> = avatars
        .iter(app.world())
        .map(|(a, t)| (a.player, t.translation.x))
        .collect();
    // P6 (round-2 pin): this is FIXTURE-INTEGRITY armor, not B1
    // coverage — the fixture avatars cannot despawn, so as an
    // aliveness law it is vacuous; what it catches is a rig
    // regression (startup systems failing to spawn both avatars)
    // that would otherwise surface as a corrupted finals read
    // below. B1 lives in the exact-finals assertions (25.0/24.0),
    // which flip under the M2 silent-drop mutant.
    assert_eq!(xs.len(), 2, "both avatars alive through the doorway run");
    let x_of = |player: usize| {
        xs.iter()
            .find(|(p, _)| *p == player)
            .map(|(_, x)| *x)
            .expect("avatar present")
    };
    // B1 (round-1): the outcome must pin BOTH avatars' finals, not
    // just the order. Under the silent-second-bot-drop mutant (M2,
    // effective_bots() yielding only entry 0) only KeyD presses:
    // avatar 1 never moves and sits at x = -14 while avatar 0
    // marches to 25 — an order-only assertion (25 > -14) happily
    // passes and the twin goes blind to the exact defect it
    // exists to catch. Exact finals: press frame 5, hold 40 →
    // movement frames 6..=45 (one-frame ButtonInput lag), spawns
    // -15/-14, 40 advance frames each; the pair is inside the
    // [20, 22) contention band on frames 40 and 41, where player 1
    // backs off 1.0 (lower id wins): x0 = -15 + 40 = 25,
    // x1 = -14 + 40 - 2 = 24. Integers, deterministically — the
    // assertion is exact, no tolerance.
    assert_eq!(
        x_of(0),
        25.0,
        "player 0 cleared the doorway: exact final (25, 40 advances)"
    );
    assert_eq!(
        x_of(1),
        24.0,
        "player 1 followed through: exact final (24, 40 advances - 2 \
         contended-frame backups); under the silent-drop mutant this is \
         -14 and the flip is loud"
    );
    assert!(
        x_of(0) > x_of(1),
        "the doorway law resolved contention: player 0 ({}) must lead player 1 ({})",
        x_of(0),
        x_of(1)
    );
}

/// The two-avatar app WITH the TRINC-shaped doorway law:
/// both players march +X from -15 and -14 into a one-wide door
/// band; when both are inside, only the LOWER player index
/// advances (their sim's law: lower id wins).
fn mb_doorway_app() -> App {
    let mut app = mb_two_avatar_app_at(-15.0, -14.0);
    app.add_systems(Update, mb_door_contention.after(mb_movement_system));
    app
}

fn mb_door_contention(mut avatars: Query<(&MbAvatar, &mut Transform)>) {
    // Contention zone entered when BOTH avatars are inside the
    // band; lower id (player 0) wins — the other waits.
    // Geometry: the pair travels 1 unit apart, so a width-2 band
    // (starting x -15/-14, ~40 advance frames) guarantees a few
    // contended frames mid-run: the avatars arrive together, the
    // loser backs off each contended frame, the winner clears.
    let both_blocked = avatars
        .iter()
        .all(|(_, t)| (20.0..22.0).contains(&t.translation.x));
    if !both_blocked {
        return;
    }
    for (a, mut t) in avatars.iter_mut() {
        if a.player != 0 {
            t.translation.x -= 1.0; // loser backs off this frame
        }
    }
}

// ---------------------------------------------------------------------------
// T-multi-5: grammar guards (rejections)
// ---------------------------------------------------------------------------

fn assert_load_rejects(json: &str, needles: &[&str]) {
    let text = match serde_json::from_str::<Scenario>(json) {
        // Parsed: the LINT layer must reject (guards 2/4/6/7 are
        // validation-time, not parse-time).
        Ok(s) => validate_scenario(&s)
            .expect_err("accepted — the guard must reject")
            .to_string(),
        // Rejected at parse (deny_unknown_fields etc.) — equally a
        // rejection, as long as it names the right thing.
        Err(e) => e.to_string(),
    };
    // P3: EVERY needle must appear — a lone "bot" would match
    // serde's expected-field listing ("expected one of 'name',
    // 'bot', ...") and let a post-grammar rejection naming only
    // one field pass undetected.
    for needle in needles {
        assert!(
            text.to_lowercase().contains(&needle.to_lowercase()),
            "rejection must mention '{needle}': {text}"
        );
    }
}

/// `bot` and `bots` together: ambiguity, never guess.
#[test]
fn t_multi_5_rejects_bot_and_bots_together() {
    assert_load_rejects(
        r#"{"bot": {"type": "scripted",
                   "key_presses": [{"frame": 1, "key": "w"}]},
            "bots": [{"type": "scripted",
                      "key_presses": [{"frame": 1, "key": "w"}]}],
            "duration_s": 0.5, "tps": 60}"#,
        &["bot", "bots"],
    );
}

/// A non-scripted entry in `bots`: v1 is scripted-only, and the
/// rejection names the ENTRY INDEX.
#[test]
fn t_multi_5_rejects_explorer_entry_naming_the_index() {
    assert_load_rejects(
        r#"{"bots": [
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "w"}]},
              {"type": "explorer"}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots", "entry 1", "explorer"],
    );
}

/// An entry carrying scripted mouse inputs: v1 multi-bot drives
/// keyboards only; loud refusal over silent single-owner
/// arbitration.
#[test]
fn t_multi_5_rejects_scripted_mouse_entry() {
    assert_load_rejects(
        r#"{"bots": [{"type": "scripted",
                "key_presses": [{"frame": 1, "key": "w"}],
                "mouse_clicks": [{"frame": 2, "button": "left"}]}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots", "entry 0", "mouse"],
    );
}

/// The scroll arm of the same fleet guard: the family pins each
/// mouse input KIND separately so a future refactor that narrows
/// the guard (say, dropping `mouse_scrolls` from the emptiness
/// check while leaving clicks/motion covered) cannot pass on the
/// clicks twin's generic `"mouse"` assertion alone. The fleet
/// message itself names all three kinds.
#[test]
fn t_multi_5_rejects_scripted_mouse_scrolls_entry() {
    assert_load_rejects(
        r#"{"bots": [{"type": "scripted",
                "key_presses": [{"frame": 1, "key": "w"}],
                "mouse_scrolls": [{"frame": 2, "dx": 0.0, "dy": 1.0}]}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 0", "mouse_scrolls"],
    );
}

/// The gamepad arm of the same fleet guard: the family pins each
/// input KIND separately so a future refactor that narrows the
/// guard cannot pass on the mouse twins' generic assertions alone.
/// The fleet message names the gamepad kinds.
#[test]
fn t_multi_5_rejects_scripted_gamepad_entry() {
    assert_load_rejects(
        r#"{"bots": [{"type": "scripted",
                "key_presses": [{"frame": 1, "key": "w"}],
                "gamepad_connects": [{"frame": 2}],
                "gamepad_buttons": [{"frame": 4, "button": "south"}]}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 0", "gamepad"],
    );
}

/// A bad key in entry 1: the message names the entry, not just
/// the frame.
#[test]
fn t_multi_5_rejects_bad_key_naming_the_entry() {
    assert_load_rejects(
        r#"{"bots": [
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "w"}]},
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "zzz"}]}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 1", "zzz"],
    );
}

/// A passive fleet entry declaring scripted inputs names its index.
#[test]
fn t_multi_5_rejects_passive_entry_with_inputs_naming_index() {
    assert_load_rejects(
        r#"{"bots": [
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "w"}]},
              {"type": "scripted", "passive": true,
               "key_presses": [{"frame": 1, "key": "d"}]}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 1", "passive", "inputs"],
    );
}

/// A passive fleet entry declaring an input surface names its index.
#[test]
fn t_multi_5_rejects_passive_entry_with_surface_naming_index() {
    assert_load_rejects(
        r#"{"bots": [
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "w"}]},
              {"type": "scripted", "passive": true,
               "raw_surface": {"keys": ["Space"], "mouse_buttons": []}}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 1", "passive", "input surface"],
    );
}

/// An empty scripted fleet entry names its index.
#[test]
fn t_multi_5_rejects_empty_scripted_entry_naming_index() {
    assert_load_rejects(
        r#"{"bots": [
              {"type": "scripted",
               "key_presses": [{"frame": 1, "key": "w"}]},
              {"type": "scripted"}
            ], "duration_s": 0.5, "tps": 60}"#,
        &["bots entry 1", "scripted", "requires"],
    );
}

/// Neither `bot` nor `bots`: the scenario has no actor at all.
#[test]
fn t_multi_5_rejects_neither_bot_nor_bots() {
    assert_load_rejects(r#"{"duration_s": 0.5, "tps": 60}"#, &["bot", "bots"]);
}

/// `bots: []` with no `bot`: the empty list is absent-equivalent,
/// so this falls into the neither-present rejection (OQ-2).
#[test]
fn t_multi_5_empty_bots_list_with_no_bot_rejects() {
    assert_load_rejects(
        r#"{"bots": [], "duration_s": 0.5, "tps": 60}"#,
        &["bot", "bots"],
    );
}

// ---------------------------------------------------------------------------
// T-multi-6: byte-compat negative (absent `bots` = today)
// ---------------------------------------------------------------------------

/// The SAME body without `bots` parses and drives today's
/// single-bot behavior — the migration-free witness. (The
/// battery-scale half of the witness is the existing suite staying
/// green, unchanged.)
#[test]
fn t_multi_6_absent_bots_parses_as_today() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name": "mb-single-compat",
            "bot": {"type": "scripted",
                    "key_presses": [{"frame": 5, "key": "w", "hold_frames": 10}]},
            "duration_s": 0.5, "tps": 60}"#,
    )
    .expect("single-bot scenarios keep parsing byte-identically");
    let mut app = mb_two_avatar_app();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(
        report.input_trace.iter().any(|t| t.code == "KeyW"),
        "the singular bot still drives: {:?}",
        report.input_trace
    );
}

// ---------------------------------------------------------------------------
// T-multi-1: BEI census safety under two rigs (feature-gated)
// ---------------------------------------------------------------------------

#[cfg(feature = "input-readers")]
mod bei_census {
    use super::*;
    use bevy::asset::AssetPlugin;
    use bevy::scene::ScenePlugin;
    use bevy_enhanced_input::prelude::*;

    #[derive(Component, Default, Clone)]
    struct MbRig0;

    #[derive(Component, Default, Clone)]
    struct MbRig1;

    #[derive(Component, Default, Clone)]
    struct MbRigPlayer;

    #[derive(InputAction)]
    #[action_output(bool)]
    struct MbWalk;

    #[derive(InputAction)]
    #[action_output(bool)]
    struct MbStrafe;

    /// Two contexts, DISJOINT key sets (KeyJ/KeyK vs KeyN/KeyM) —
    /// two humans on one keyboard, TRINC's per-player rig shape.
    fn mb_bei_app() -> App {
        bevy_playtest::report::__internal::ensure_global_subscriber();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_plugins(AssetPlugin::default());
        app.add_plugins(ScenePlugin);
        app.add_plugins(bevy::input::InputPlugin);
        app.add_plugins(EnhancedInputPlugin);
        // Two contexts, DISJOINT key sets (KeyJ vs KeyK/KeyN) — two
        // humans on one keyboard, TRINC's per-player rig shape.
        // Two separate player graphs (one spawn_scene each):
        // census identity is per (context, action) ENTITY, so two
        // roots are the honest per-player shape.
        // Two contexts, DISJOINT key sets (KeyJ vs KeyK/KeyN) — two
        // humans on one keyboard, TRINC's per-player rig shape.
        // Both contexts register BEFORE the ONE `.finish()` — the
        // finish consumes the plugin's registries (a second
        // `add_input_context` after a finish would find no registry).
        app.add_input_context::<MbRig0>()
            .add_input_context::<MbRig1>()
            .finish();
        app.world_mut()
            .spawn_scene(bsn! {
                MbRigPlayer
                MbRig0
                Actions<MbRig0> [
                    Action::<MbWalk>::new()
                    Bindings [ Binding(KeyCode::KeyJ) ]
                ]
            })
            .unwrap();
        app.world_mut()
            .spawn_scene(bsn! {
                MbRigPlayer
                MbRig1
                Actions<MbRig1> [
                    Action::<MbWalk>::new()
                    Bindings [ Binding(KeyCode::KeyK) ]
                    --
                    Action::<MbStrafe>::new()
                    Bindings [ Binding(KeyCode::KeyN) ]
                ]
            })
            .unwrap();
        app
    }

    /// T-multi-1: two contexts, two disjoint key sets, two bots —
    /// each bot presses only its own rig's keys. The census must
    /// not misattribute: rows stay per (context, action) entity,
    /// reconcile reports ZERO DeclaredButDead, and BOTH rigs'
    /// actions earn manager_pipeline_ok on their press ticks.
    #[test]
    fn t_multi_1_two_rigs_census_safe_under_two_bots() {
        let _slot = common::run_slot();
        let scenario: Scenario = serde_json::from_str(
            r#"{
            "name": "mb-bei-two-rigs",
            "bots": [
                {"type": "scripted",
                 "key_presses": [
                    {"frame": 10, "key": "j", "hold_frames": 3}
                 ]},
                {"type": "scripted",
                 "key_presses": [
                    {"frame": 10, "key": "k", "hold_frames": 3},
                    {"frame": 12, "key": "n", "hold_frames": 3}
                 ]}
            ],
            "duration_s": 1.0, "tps": 60
        }"#,
        )
        .expect("scenario parses once the multi-bot grammar lands");

        let mut app = mb_bei_app();
        let report = run_scenario(&mut app, &scenario).expect("run completes");

        // Census rows: per (context, action) ENTITY pair — MbWalk
        // appears TWICE (once per rig), never merged.
        let declared = report.bei_declared.clone();
        let walk_rows = declared
            .iter()
            .filter(|d| d.action_type_name.ends_with("MbWalk"))
            .count();
        assert_eq!(
            walk_rows, 2,
            "census identity is per-entity: MbWalk on two rigs is two rows"
        );

        // Both rigs earned pipeline credit on their press ticks:
        // `fired_frames > 0` is the driver-observed fire credit.
        let stats = &report.bei_run_stats;
        let credited_walk = stats
            .iter()
            .filter(|s| s.action_type_name.ends_with("MbWalk") && s.fired_frames > 0)
            .count();
        assert_eq!(
            credited_walk, 2,
            "BOTH rigs' MbWalk fire under their own bot's key (each bot pressed \
             its own rig's key): {stats:?}"
        );
        assert!(
            stats
                .iter()
                .any(|s| s.action_type_name.ends_with("MbStrafe") && s.fired_frames > 0),
            "the second rig's MbStrafe (KeyN) also fires: {stats:?}"
        );

        // Zero alarms — no misattribution under the merged stream.
        let findings = report
            .bei_findings
            .as_ref()
            .expect("findings channel present under the feature");
        let alarms = findings
            .iter()
            .filter(|f| {
                matches!(
                    f,
                    bevy_playtest::discovery::BeiFinding::DeclaredButDead { .. }
                )
            })
            .count();
        assert_eq!(alarms, 0, "no DeclaredButDead under two rigs: {findings:?}");
    }
}
