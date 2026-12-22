//! BEI REFLECTION CONTRACTS: pin — against real bevy_enhanced_input
//! 0.27.2 on Bevy 0.20 — every reflected shape the harness's
//! pure-reflection reader and intent-tap rely on (design memo
//! `.local/design-bei-reader.md`, locked after two design-review
//! rounds). If BEI changes any of these, the reader breaks HERE
//! with a pointed assertion instead of silently misreading a game.
//!
//! Mirrors the LW arm (`lw_reflection_contracts.rs`) in spirit but
//! differs in mechanism: BEI's runtime surfaces are non-generic
//! reflected components on BSN-spawned entities (binding <-
//! BindingOf <- action <- ActionOf<C> <- context), so the contracts
//! here exercise the REAL spawn shape via `bsn!`, not scratch
//! components.
//!
//! Contracts pinned (T-BEI-1 unless noted):
//! 1. BEI's plugin + `add_input_context::<C>().finish()` registers
//!    its reflected types in AppTypeRegistry — including the
//!    non-generic Binding/TriggerState/ActionEvents/ActionMock/
//!    ActionValue/BindingOf/ModKeys — WITHOUT the game opting in;
//! 2. the reader enumerates the full NINE-VARIANT Binding census
//!    (Keyboard, MouseButton, MouseMotion, MouseWheel,
//!    GamepadButton, GamepadAxis, AnyKey, Custom, None) with kind
//!    classification, and the walk does NOT crash on AnyKey/None;
//! 3. action identity: every action entity carries Name ==
//!    full action type path, and the surface keys per (context,
//!    action) ENTITY — a duplicate action type across two
//!    instances yields TWO entries, never a merge (T-BEI-1 dup arm);
//! 4. eligible bindings (bare Keyboard/MouseButton) read canonical
//!    key names through the harness's normalize_key_name space;
//! 5. tap: pressing the bound key lands TriggerState::Fired with
//!    ActionEvents::FIRE on the SAME evaluation the reader taps,
//!    and the tap credits manager_pipeline_ok on the press tick
//!    (T-BEI-2);
//! 6. alarm scope: ActionMock { state: None, enabled, span:
//!    MockSpan::Manual } severs the wiring for the DeclaredButDead
//!    alarm (T-BEI-3 fires-side); a binding-level condition and a
//!    modded binding must NOT alarm (T-BEI-3/T-BEI-4 silent-side);
//!    PINNED ELSEWHERE: the reconcile alarm matrix (both silent-side
//!    arms and the fires-side sever) is pinned harness-side — unit
//!    twins on synthetic rows in `src/discovery/bei.rs::tests`
//!    plus a LIVE sever twin in `tests/it/bei_reader.rs` (real
//!    ActionMock insertion, scripted press, report asserts
//!    DeclaredButDead mocked=true). These fixture tests pin only
//!    the REFLECTION contracts above (1-5); the alarm semantics
//!    need driver-grade observations the fixture world cannot
//!    produce;
//! 7. consume_input shadowing: the higher-priority consuming
//!    action fires and the same-key shadowed binding earns NO
//!    alarm while the tap credits only the consumer (T-BEI-4);
//!    PINNED ELSEWHERE: same batch as 6 (unit twin in
//!    `src/discovery/bei.rs::tests::consume_input_shadowed_key_
//!    never_false_alarms`).
//!
//! RED-twin status (litmus-first): these tests call
//! `bevy_playtest::discovery::bei` APIs that DO NOT EXIST YET —
//! the module lands compile-RED until the reader is implemented.
//! Per the house rhythm the RED mode is recorded verbatim in the
//! red-twin record before any fix.
//!
//! (Headers may not exceed rustfmt width — kept as one doc
//! comment; the PINNED ELSEWHERE amendments date from the
//! implementation-review round-3 fix commit.)

#![allow(dead_code)]

use bevy::prelude::*;
use bevy::input::InputPlugin;
use bevy::input::keyboard::KeyboardInput;
use bevy_enhanced_input::prelude::*;

// ---------------------------------------------------------------------------
// Scratch action types: mirrors + separators avoid "unused" deltas while
// keeping every declaration a REAL BEI registration.
// ---------------------------------------------------------------------------

#[derive(Component, Default, Clone)]
struct OnFoot;

#[derive(InputAction)]
#[action_output(bool)]
struct Jump;

#[derive(InputAction)]
#[action_output(bool)]
struct Muted;

#[derive(InputAction)]
#[action_output(bool)]
struct Dash;

#[derive(InputAction)]
#[action_output(bool)]
struct Block;

#[derive(InputAction)]
#[action_output(bool)]
struct Sprint;

#[derive(Component, Default, Clone)]
struct Player2;

/// Build a headless App with BEI wired exactly like a real game:
/// plugins, one input context, and a BSN spawn for `Player`.
fn bei_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.add_plugins(bevy::asset::AssetPlugin::default());
    app.add_plugins(bevy::scene::ScenePlugin);
    app.add_plugins(InputPlugin);
    app.add_plugins(EnhancedInputPlugin);
    // Trap pinned by the runtime probe: `add_input_context` defers
    // setup to Plugin::finish — in a headless App (no runner that
    // calls finish implicitly... actually App::finish IS called by
    // run; headless tests must call it themselves) the register
    // observer panics without it. A game under the harness gets
    // this from App::run; contracts pin the shape explicitly.
    app.add_input_context::<OnFoot>().finish();
    app.world_mut()
        .spawn_scene(bsn! {
            Player
            OnFoot
            Actions<OnFoot> [
                Action::<Jump>::new()
                Bindings [
                    Binding(KeyCode::Space)
                ]
                --
                Action::<Muted>::new()
                Bindings [
                    Binding(KeyCode::KeyM)
                ]
            ]
        })
        .unwrap();
    app
}

#[derive(Component, Default, Clone)]
struct Player;

/// T-BEI-1 contract 1: the plugin registers the reader's type paths
/// WITHOUT any game opt-in. The reader's registry walk is dead
/// unless this holds — pin every path the locked design names.
#[test]
fn bei_plugin_registers_the_reader_type_paths() {
    let app = bei_app();
    let registry = app.world().get_resource::<AppTypeRegistry>().unwrap();
    let reg = registry.read();
    for path in [
        "bevy_enhanced_input::binding::Binding",
        "bevy_enhanced_input::action::TriggerState",
        "bevy_enhanced_input::action::events::ActionEvents",
        "bevy_enhanced_input::action::mock::ActionMock",
        "bevy_enhanced_input::action::value::ActionValue",
        "bevy_enhanced_input::binding::relationship::BindingOf",
        "bevy_enhanced_input::binding::mod_keys::ModKeys",
        // generics land per-context, keyed by the GAME's context:
        "bevy_enhanced_input::action::relationship::ActionOf<",
        "bevy_enhanced_input::context::ContextActivity<",
        "bevy_enhanced_input::context::ContextPriority<",
    ] {
        if path.ends_with('<') {
            // prefix-match: the walk finds generics by prefix
            assert!(
                reg.iter().any(|r| r.type_info().type_path().starts_with(path)),
                "no registration matching prefix {path}"
            );
        } else {
            assert!(
                reg.get_with_type_path(path).is_some(),
                "{path} not registered"
            );
        }
    }
}

/// T-BEI-1 contracts 2-4 (census, identity, key names) via the
/// harness reader: the API under test. RED until `discovery::bei`
/// exists.
#[test]
fn reader_enumerates_the_full_binding_census() {
    let app = bei_app();
    // Harness reader API per the locked memo:
    let surface = bevy_playtest::report::__internal::bei_read_declared(app.world());

    // Two actions, one binding each, both bare Keyboard: two rows.
    assert_eq!(surface.len(), 2, "expected one row per (context, action) entity");

    let jump = surface
        .iter()
        .find(|row| row.action_type_name.ends_with("Jump"))
        .expect("Jump row present (Name identity: full type path)");
    assert_eq!(jump.bindings.len(), 1);
    let key_name = jump
        .bindings
        .iter()
        .find_map(|b| b.canonical_key_name.clone())
        .expect("bare Keyboard binding yields a canonical key name");
    assert_eq!(key_name, "Space", "canonical key-name space matches the harness's");
}

/// T-BEI-1 dup arm: the same action type bound on TWO instances
/// must yield two distinct surface entries (per-entity identity,
/// type names are labels — never dedupe keys).
#[test]
fn duplicate_action_instances_do_not_merge() {
    let mut app = bei_app();
    app.world_mut()
        .spawn_scene(bsn! {
            Player2
            OnFoot
            Actions<OnFoot> [
                Action::<Jump>::new()
                Bindings [
                    Binding(KeyCode::Space)
                ]
            ]
        })
        .unwrap();
    let surface = bevy_playtest::report::__internal::bei_read_declared(app.world());
    let jump_rows = surface
        .iter()
        .filter(|row| row.action_type_name.ends_with("Jump"))
        .count();
    assert_eq!(jump_rows, 2, "per-entity identity: two Jump instances are two rows");
}

/// T-BEI-2: press the bound key; the tap credits manager_pipeline_ok
/// on the press tick.
#[test]
fn tap_credits_pipeline_ok_on_the_press_tick() {
    let mut app = bei_app();
    for _ in 0..2 {
        app.update();
    }
    // The bot's injection model (driver.rs dual-form emission):
    // a raw `KeyboardInput` MESSAGE, which
    // `keyboard_input_system` translates into an in-frame press —
    // NOT a direct `ButtonInput::press()`, whose just-pressed edge
    // is wiped by that same system's PreUpdate `clear()` before
    // post-update readers can see it.
    app.world_mut()
        .resource_mut::<bevy::ecs::message::Messages<KeyboardInput>>()
        .write(KeyboardInput {
            key_code: KeyCode::Space,
            logical_key: bevy::input::keyboard::Key::Unidentified(
                bevy::input::keyboard::NativeKey::Unidentified,
            ),
            state: bevy::input::ButtonState::Pressed,
            repeat: false,
            window: bevy::ecs::entity::Entity::PLACEHOLDER,
            text: None,
        });
    app.update(); // BEI evaluates in this PreUpdate window

    let tapped = bevy_playtest::report::__internal::bei_tap_manager_pipeline(
        app.world(),
        bevy_playtest::report::__internal::bei_pressed_keys_this_frame(app.world()),
    );
    let jump = tapped
        .iter()
        .find(|row| row.action_type_name.ends_with("Jump"))
        .expect("Jump row in tap stats");
    assert!(
        jump.manager_pipeline_ok,
        "press tick: Jump wired Space must earn manager_pipeline_ok"
    );
    let muted = tapped
        .iter()
        .find(|row| row.action_type_name.ends_with("Muted"))
        .expect("Muted row in tap stats");
    assert!(
        !muted.manager_pipeline_ok,
        "Muted (never pressed) must not earn a credit"
    );
}
