//! Scripted gamepad delivery twins: pin that a SCENARIO-AUTHORED
//! gamepad connect / button / axis reaches the game through the REAL
//! bevy_input gamepad pipeline, exactly as keys and mouse kinds do.
//!
//! Why gamepad is its own twin file (the `input_scroll.rs` doctrine):
//! every input KIND is its own delivery story, and gamepad's is the
//! most layered of all - the bot must PLAY THE BACKEND ROLE (spawn
//! the pad entity and author `GamepadConnectionEvent`, exactly as
//! bevy_gilrs does via `commands.spawn_empty()` + a connection
//! message, gilrs_system.rs:23-25), then feed
//! `RawGamepadEvent::Button`/`Axis` (the raw gilrs-parity form).
//! The engine's own PreUpdate pair does the rest:
//! `gamepad_connection_system` inserts `Name`+`Gamepad` on the
//! referenced entity (gamepad.rs:1511) and, ordered `.after` it,
//! `gamepad_event_processing_system` (gamepad.rs:1589) folds the
//! raw events into the `Gamepad` component's analog/digital state
//! and emits the derived `Gamepad*ChangedEvent` channels. So the
//! dual delivery here is: RAW = `RawGamepadEvent` (what a backend
//! writes; bevy's own tests inject through this channel,
//! gamepad.rs:2226+), DERIVED = the `Gamepad` component state +
//! `GamepadButtonStateChangedEvent`/`GamepadAxisChangedEvent`
//! streams (what games actually read). Unlike keys/mouse there is
//! no wrapped `WindowEvent` form - gamepads are device events with
//! no window-side projection - and no `ButtonInput` resource: the
//! digital state lives ON the `Gamepad` component, so the
//! input-trace ledger has no gamepad channel to check (the same
//! "no trace entry" finding as motion/scroll, documented in the
//! schema page).
//!
//! Facts baked into these twins (verified against vendored
//! bevy_input 0.20.1):
//! - `Gamepad::analog` stores the RAW authored value
//!   (`filtered_value.raw`, gamepad.rs:1627) when the AxisSettings
//!   filter passes; games polling `Gamepad::get` see authored
//!   numbers verbatim.
//! - The filter (gamepad.rs:1295) compares the CLAMPED value:
//!   deadzone +/-0.05 folds to 0, livezone +/-1.0 saturates to
//!   +/-1.0, registration threshold 0.01 (change smaller than that
//!   vs the stored value is swallowed). The DERIVED event channel
//!   carries the SCALED value (deadzone-remapped to 0..1,
//!   `linear_remapping`, gamepad.rs:1318) - so the twins assert
//!   `get()` for raw and recompute the remap expression for the
//!   event values.
//! - `Axis::get` clamps to [-1,1] on READ (axis.rs:52-59; `set`
//!   stores verbatim, axis.rs:48-50); `ButtonSettings`: digital
//!   pressed when raw >= 0.75, released when raw <= 0.65 (both
//!   inclusive, gamepad.rs:889-898) - so a scripted
//!   press writes 1.0 and a release writes 0.0.
//! - FRAME DISCIPLINE: the pad entity must exist with its
//!   `Gamepad` component BEFORE `gamepad_event_processing_system`
//!   runs, and that system is ordered `.after` the connection
//!   system within one PreUpdate - but the bot's button/axis
//!   events written in Update are processed in the NEXT frame's
//!   PreUpdate (the same one-frame offset the keyboard/mouse bots
//!   document). Connect at frame C, pad usable from C+1; the
//!   twins pin exactly that.
//!
//! RED-then-GREEN doctrine: every twin in this file FAILED on the
//! pre-implementation tree (the scenario fields do not parse -
//! grammar-absence RED via `deny_unknown_fields`, recorded
//! verbatim in .local/red-twin-record-gamepad.md) and PASSES with
//! the implementation. Assertions are exact (no inequality floors)
//! per the house BN-m lesson.

#![cfg(feature = "takeover")]

use crate::common;

use bevy::ecs::message::MessageReader;
use bevy::input::gamepad::{Gamepad, GamepadAxis, GamepadButton};
use bevy::prelude::*;
use bevy_playtest::replay::run_scenario_verified;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

/// Observability for the two game-readable streams:
/// (a) per-frame `Gamepad` component polls (the canonical game API -
/// `pad.pressed(..)`, `pad.get(..)`), and
/// (b) the derived `GamepadButtonStateChangedEvent` /
/// `GamepadAxisChangedEvent` channels. With no host gamepad backend
/// (GilrsPlugin disabled in the fixture, headless takeover), the bot
/// is the SOLE producer - every observation is bot-attributable.
#[derive(Resource, Default, Debug)]
struct PadProbe {
    /// Updates in which at least one `Gamepad` component existed.
    pad_present_updates: u32,
    /// Updates where South polled digital `pressed`.
    south_pressed_updates: u32,
    /// Updates where `just_pressed` held for South (fresh-press frames).
    south_just_pressed_updates: u32,
    /// Derived-channel button-state events: (update index, pressed?).
    south_state_events: Vec<(u64, bool)>,
    /// Derived-channel axis-change events: (update index, value).
    axis_events: Vec<(u64, GamepadAxis, f32)>,
}

/// Polls AFTER the engine's PreUpdate processing pass, in Update:
/// a raw event the bot writes in Update f is folded by PreUpdate of
/// f+1 and is observable to this probe in Update f+1 - the same
/// one-frame offset the report documents for keyboard/mouse. The
/// update index is self-counted (the probe owns its tick counter);
/// the driver performs exactly one `app.update()` per scenario tick.
fn pad_probe(
    mut tick: Local<u64>,
    mut probe: ResMut<PadProbe>,
    pads: Query<&Gamepad>,
    mut state_events: MessageReader<bevy::input::gamepad::GamepadButtonStateChangedEvent>,
    mut axis_events: MessageReader<bevy::input::gamepad::GamepadAxisChangedEvent>,
) {
    let frame = *tick;
    *tick += 1;

    if !pads.is_empty() {
        probe.pad_present_updates += 1;
    }
    for pad in pads.iter() {
        if pad.pressed(GamepadButton::South) {
            probe.south_pressed_updates += 1;
        }
        if pad.just_pressed(GamepadButton::South) {
            probe.south_just_pressed_updates += 1;
        }
    }
    for ev in state_events.read() {
        if ev.button == GamepadButton::South {
            probe
                .south_state_events
                .push((frame, ev.state.is_pressed()));
        }
    }
    for ev in axis_events.read() {
        probe.axis_events.push((frame, ev.axis, ev.value));
    }
}

/// The shared app graph for the GREEN delivery twins:
/// DefaultPlugins minus winit (every input twin's headless shape)
/// AND minus `GilrsPlugin` - with a live backend the host OS's pads
/// would join the world and break bot-sole-producer attribution
/// (and determinism). This is also the recommended consumer shape
/// for headless runs; the schema page documents it.
fn gamepad_fixture_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    app.add_plugins(
        bevy::DefaultPlugins
            .build()
            .disable::<bevy_winit::WinitPlugin>()
            .disable::<bevy::gilrs::GilrsPlugin>(),
    );
    app.insert_resource(PadProbe::default());
    app.add_systems(bevy::app::Update, pad_probe);
    app.add_systems(bevy::app::Startup, |mut commands: Commands| {
        commands.spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    });
    app.add_systems(bevy::app::Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.05;
        }
    });
    app
}

// ---------------------------------------------------------------------------
// T-gc-1: connection pin
// ---------------------------------------------------------------------------

/// T-gc-1 (RED twin): a scenario-authored `gamepad_connects` entry
/// must materialize a real `Gamepad` component - through the
/// engine's own `gamepad_connection_system`, driven by the bot's
/// backend-parity connection event. Exactly one pad; present from
/// the update AFTER the authored connect frame (the event written
/// in Update C is consumed by PreUpdate C+1 - the twins pin the
/// offset, not an inequality). With no gilrs backend the bot is
/// the sole connect source: count == 1 proves attribution.
#[test]
fn scripted_gamepad_connect_materializes_engine_pad() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"pad-connect","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"gamepad_connects":[{"frame":10,"name":"bevy-playtest pad"}],"key_presses":[{"frame":20,"key":"w"}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let mut app = gamepad_fixture_app();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    crate::golden::check(
        "input_gamepad__scripted_gamepad_connect_materializes_engine_pad",
        &report,
    );

    let probe = app.world().resource::<PadProbe>();
    // 120 ticks at 60 tps; the pad is observable from update 11
    // onward (connect authored at 10, processed in PreUpdate 11).
    assert_eq!(
        probe.pad_present_updates,
        120 - 11,
        "scripted gamepad connect regression: pad was present in only {} \
         updates of 120 - expected exactly 109 (connect at frame 10, \
         processed by the engine in PreUpdate of frame 11; every \
         subsequent update). The bot must spawn the pad entity and write \
         the GamepadConnectionEvent the engine's connection system \
         consumes (backend parity with bevy_gilrs).",
        probe.pad_present_updates
    );
    // And only ONE pad ever - a duplicate spawn would double every
    // per-pad observation.
    let mut pads = app.world_mut().query::<&Gamepad>();
    let count = pads.iter(app.world()).count();
    assert_eq!(
        count, 1,
        "expected exactly one connected pad at run end, got {count}"
    );
}

// ---------------------------------------------------------------------------
// T-gb-1: button pin (raw form -> Gamepad digital state + derived channel)
// ---------------------------------------------------------------------------

/// T-gb-1 (RED twin): a scenario-authored `gamepad_buttons`
/// press+hold+release must reach the REAL pipeline both ways a game
/// reads it:
/// (a) the `Gamepad` component's digital state - `pressed` for
/// exactly the authored hold window (digital pressed when raw >=
/// 0.75; the bot writes 1.0 on press, 0.0 on release), one
/// `just_pressed` update; and
/// (b) the derived `GamepadButtonStateChangedEvent` channel -
/// exactly one Pressed and one Released for South, and no others.
/// Exact assertions: 2 state events total, not "some".
#[test]
fn scripted_gamepad_button_drives_digital_state_and_events() {
    let _slot = common::run_slot();
    // Connect at 10; press South at 20 for 5 updates (release at 25).
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"pad-button","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"gamepad_connects":[{"frame":10}],"gamepad_buttons":[{"frame":20,"button":"south","hold_frames":5}],"key_presses":[{"frame":20,"key":"w"}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let mut app = gamepad_fixture_app();
    run_scenario(&mut app, &scenario).expect("run completes");

    let probe = app.world().resource::<PadProbe>();
    // (a) Component digital state: pressed in updates 21..=25
    // (press written Update 20, processed PreUpdate 21; release
    // written Update 25, processed PreUpdate 26). Digital state
    // persists across the hold window (ButtonInput semantics),
    // not per-frame repeats.
    assert_eq!(
        probe.south_pressed_updates, 5,
        "scripted gamepad button regression: South polled pressed for {} \
         updates - expected exactly 5 (hold_frames 5 from frame 20). The \
         digital state must persist across the hold window, not require \
         per-frame repeats.",
        probe.south_pressed_updates
    );
    assert_eq!(
        probe.south_just_pressed_updates, 1,
        "South must be just_pressed on exactly ONE update (the \
         transition), got {} - a per-frame repeat would keep \
         re-triggering the fresh-press signal and games polling \
         just_pressed would multi-fire.",
        probe.south_just_pressed_updates
    );
    // (b) Derived channel: one Pressed + one Released, and nothing
    // else (e.g. no spurious repeats).
    assert_eq!(
        probe.south_state_events,
        vec![(21, true), (26, false)],
        "expected exactly 2 South state events (Pressed at 21, Released \
         at 26) - the derived GamepadButtonStateChangedEvent stream must \
         carry one transition per authored press/release, nothing more."
    );
}

// ---------------------------------------------------------------------------
// T-ga-1: axis pin (raw authored values, verbatim through the filter)
// ---------------------------------------------------------------------------

/// T-ga-1 (RED twin): a scenario-authored `gamepad_axes` sweep must
/// arrive VERBATIM in the analog state (`Gamepad::analog` stores
/// `filtered_value.raw` - gamepad.rs:1627), with the AxisSettings
/// filter (deadzone +/-0.05 -> 0, livezone +/-1.0 -> +/-1.0,
/// registration threshold 0.01) applied to a SAME-PAD authored
/// sequence whose values are chosen to survive the defaults: 0.5,
/// 0.75, 0.5 again (every consecutive step >= 0.01 change, none in
/// the deadzone at write time), then -1.0 (livezone saturation), then
/// 0.0 (registers as a change from -1.0 and stores raw 0.0). The
/// derived `GamepadAxisChangedEvent` channel carries the SCALED
/// deadzone-remapped value (`linear_remapping(v, 0.05..=1.0, 0..1)`
/// - gamepad.rs:1318), asserted by recomputing the same expression.
#[test]
fn scripted_gamepad_axis_delivers_raw_values_through_filter() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"pad-axis","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"gamepad_connects":[{"frame":10}],"gamepad_axes":[{"frame":30,"axis":"left_stick_x","value":0.5},{"frame":40,"axis":"left_stick_x","value":0.75},{"frame":50,"axis":"left_stick_x","value":0.5},{"frame":60,"axis":"left_stick_x","value":-1.0},{"frame":70,"axis":"left_stick_x","value":0.0}],"key_presses":[{"frame":20,"key":"w"}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let mut app = gamepad_fixture_app();
    run_scenario(&mut app, &scenario).expect("run completes");

    let probe = app.world().resource::<PadProbe>();
    // Exactly five derived events, one per authored write, on the
    // update after each authored frame, carrying the SCALED value
    // (recomputed with the engine's own remapping expression; the
    // Low/Livezone arms saturate to -1.0, the Deadzone arm to 0.0).
    let high = |v: f32| (v - 0.05) / (1.0 - 0.05);
    let expect: Vec<(u64, GamepadAxis, f32)> = vec![
        (31, GamepadAxis::LeftStickX, high(0.5)),
        (41, GamepadAxis::LeftStickX, high(0.75)),
        (51, GamepadAxis::LeftStickX, high(0.5)),
        (61, GamepadAxis::LeftStickX, -1.0),
        (71, GamepadAxis::LeftStickX, 0.0),
    ];
    assert_eq!(
        probe.axis_events, expect,
        "scripted gamepad axis regression: expected exactly 5 axis-change \
         events (one per authored write, one update after each frame, \
         SCALED deadzone-remapped values), got {:?} - sub-threshold or \
         deadzone swallowing would drop entries (no authored step is: \
         every consecutive pair differs by >= 0.01 and no authored \
         value sits in the +/-0.05 deadzone at write time).",
        probe.axis_events
    );
    // Final component state: the raw 0.0 write is stored VERBATIM
    // (the raw-vs-derived split is the gamepad dual-form finding).
    let pad = app
        .world_mut()
        .query::<&Gamepad>()
        .single(app.world())
        .expect("exactly one pad");
    assert_eq!(
        pad.get(GamepadAxis::LeftStickX),
        Some(0.0),
        "final analog state must be the authored 0.0 stored raw"
    );
}

// ---------------------------------------------------------------------------
// T-gf-1: frame-discipline pin
// ---------------------------------------------------------------------------

/// T-gf-1 (RED twin): referencing a pad BEFORE it is connected must
/// NOT silently no-op - the authored button event for an unconnected
/// pad is a silent hole bevy itself tolerates
/// (`gamepad_event_processing_system` skips events whose entity is
/// not in the Query - gamepad.rs:1611 `let Ok(..) else continue`),
/// so the HARNESS validation must reject at load: an event at or
/// before its pad's connect frame (processed at connect+1) is an
/// authoring error, named loudly. (Validation twin: parse succeeds,
/// validate_scenario rejects, message names the list and frame.)
#[test]
fn gamepad_event_before_connect_rejects_at_load() {
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"pad-early","bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"gamepad_connects":[{"frame":10}],"gamepad_buttons":[{"frame":9,"button":"south","hold_frames":2}],"key_presses":[{"frame":9,"key":"w"}]},"duration_s":2.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");
    let err = bevy_playtest::scenario::validate_scenario(&scenario)
        .expect_err("button before connect must reject at validation");
    let msg = err.to_string();
    assert!(
        msg.contains("gamepad_buttons") && msg.contains("frame 9"),
        "rejection must name the list and frame: {msg}"
    );
}

// ---------------------------------------------------------------------------
// T-gd-1: determinism pin
// ---------------------------------------------------------------------------

/// T-gd-1 (RED twin): the full gamepad script is REPLAY-DETERMINATE -
/// `run_scenario_verified` builds the app twice and stamps
/// `replay_verified == Some(true)`. The bot draws NO randomness for
/// gamepad input (all values authored), so both passes must digest
/// identically through the entire scripted sequence. Pins the
/// constraint "same determinism as keys/mouse" with the same witness
/// the replay tests use.
#[test]
fn scripted_gamepad_scenario_is_replay_determinate() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"pad-det","verify_replay":true,"bot":{"type":"synthetic_keyboard","seed":1,"raw_surface":{"keys":[],"mouse_buttons":[]},"gamepad_connects":[{"frame":10}],"gamepad_buttons":[{"frame":20,"button":"south","hold_frames":5},{"frame":40,"button":"dpad_up","hold_frames":1}],"gamepad_axes":[{"frame":30,"axis":"left_stick_x","value":0.5},{"frame":50,"axis":"left_stick_x","value":0.0}],"key_presses":[{"frame":20,"key":"w"}]},"duration_s":1.0,"tps":60,"invariants":[]}"#,
    )
    .expect("scenario parses");

    let report =
        run_scenario_verified(gamepad_fixture_app, &scenario).expect("verified run completes");
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "{:?}",
        report.violations
    );
    assert_eq!(
        report.replay_verified,
        Some(true),
        "the gamepad script must be replay-determinate: no nondeterminism \
         may hide in the pad-entity spawn, the event batching, or the \
         engine's processing pass"
    );
}

// ---------------------------------------------------------------------------
// T-gm-1: fleet rejection twin (the scroll precedent)
// ---------------------------------------------------------------------------

/// Load-rejection helper (the `multi_bots.rs` shape): either stage
/// counts, but EVERY needle must appear in the message.
fn assert_load_rejects(json: &str, needles: &[&str]) {
    let text = match serde_json::from_str::<Scenario>(json) {
        Ok(s) => bevy_playtest::scenario::validate_scenario(&s)
            .expect_err("accepted - the guard must reject")
            .to_string(),
        Err(e) => e.to_string(),
    };
    for needle in needles {
        assert!(
            text.contains(needle),
            "rejection must contain '{needle}': {text}"
        );
    }
}

/// T-gm-1 (RED twin): v1 multi-bot drives keyboards only; a `bots`
/// entry carrying gamepad inputs must reject at load NAMING THE
/// ENTRY and the offending list - loud refusal over silent
/// single-owner arbitration, the same fleet guard family the scroll
/// twins pinned per-kind (`t_multi_5_rejects_scripted_mouse_scrolls_
/// entry`).
#[test]
fn t_gm_1_rejects_scripted_gamepad_entry_in_fleets() {
    assert_load_rejects(
        r#"{"bots":[{"type":"synthetic_keyboard","key_presses":[{"frame":1,"key":"w"}],"gamepad_buttons":[{"frame":2,"button":"south"}]},{"type":"synthetic_keyboard","key_presses":[{"frame":1,"key":"s"}]}],"duration_s":0.5,"tps":60}"#,
        &["bots entry 0", "gamepad"],
    );
}
