//! Unconsumed-messages twins (RED-first): the `unconsumed_messages`
//! audit (rider H) — an always-on, end-of-run INFORMATIONAL
//! structural oracle. A game-owned `Message` channel the game
//! WRITES (a system holding `MessageWriter<T>` /
//! `ResMut<Messages<T>>` access) that NOTHING reads (no system
//! holding read-without-write access on the `Messages<T>`
//! resource) is dead wiring between systems: the internal
//! analogue of declared-but-dead input bindings.
//!
//! RED status: behavior-absence — the twins assert the FEATURE
//! outcome (a finding named for the channel, informationally,
//! never gating) and fail today because nothing implements it.
//! Negative twins (live-consumed, late-read, engine-exempt) pass
//! trivially in RED, as negative twins do in behavior-absence
//! mode; the record at .local/red-twin-record-unconsumed-messages.md
//! pins the exact RED inventory.
//!
//! Mechanics the twins pin (bevy_ecs-0.20.1 receipts):
//! - `MessageWriter<T>` is `ResMut<Messages<T>>` inside
//!   (src/message/message_writer.rs:30), and `Access::add_write`
//!   ALSO sets the read bit (src/query/access.rs:294-297) — so a
//!   WRITER's implied read must never acquit a channel: the
//!   consumer signal is read-without-WRITE.
//! - `MessageReader<T>` holds read-only `Res<Messages<T>>`
//!   access — the positive consumption witness.
//! - The judgment is END OF RUN and whole-run (total writers > 0,
//!   total readers == 0): a message written frame 0 and first read
//!   frames later must NOT flag (the LATE-READ twin).
//! - A REGISTERED-but-never-WRITTEN channel must NOT fire (T-H-9):
//!   `app.add_message::<T>()` eagerly registers the `Messages<T>`
//!   resource (bevy_app-0.20.1 sub_app.rs:391) — registration alone
//!   is not a writer; the finding needs a system holding the access
//!   WRITE bit (`Commands::write_message` command writes carry NO
//!   system access bit, bevy_ecs-0.20.1 system/commands/command.rs:
//!   313-318 — a documented residual hole, not a writer witness).
//! - Observed blindness is fail-open: observers' access sets are
//!   `pub(crate)` in bevy 0.20 (invisible to the schedule walk —
//!   the static_scan precedent), so with ANY observer present the
//!   per-channel findings are withheld and ONE informational
//!   `unconsumed_messages_blind` memo discloses why.
//!
//! Fixture discipline: uniquely-named types (the Anchor-collision
//! lesson), run_slot-gated (run_scenario holds process-global
//! exclusive capture state), wiggle-quiet (frozen_world must stay
//! silent so the only findings are the rule's own).

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::message::{MessageReader, MessageWriter, Messages};
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

/// The dead-wire fixture: written every frame, never read.
#[derive(Message)]
struct HsDeadSignal;

/// The discrimination fixture: written AND read — live wiring.
#[derive(Message)]
struct HsLiveSignal;

/// The ResMut-writer fixture: the detection is ACCESS-level (the
/// write bit), not param-type-level — a plain `ResMut<Messages<T>>`
/// writer without a `MessageWriter` must still count as a writer.
#[derive(Message)]
struct HsPlainWritten;

/// The late-read fixture: written early, read late — the whole-run
/// judgment must not flag it.
#[derive(Message)]
struct HsLateSignal;

/// The registered-never-written fixture (T-H-9): the channel is
/// registered (add_message) but NO system holds a write bit on it —
/// a mere registration must never read as a writer.
#[derive(Message)]
struct HsSilentChannel;

/// A marker component for the observer twin (any observer blinds
/// the walk — `On<Add<...>>` here only for the trigger's sake).
#[derive(Component)]
struct HsObserved;

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"chaos","seed":42,"passive":true},
            "duration_s":0.5,"tps":60}"#,
    )
    .expect("scenario parses")
}

fn base_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    // The frozen_world silencer: a small per-frame change unrelated
    // to any judged channel (the dangling_ref battery's beacon
    // wiggle doctrine — the rule's findings stay the only findings).
    app.add_systems(Update, |mut q: Query<&mut Transform>, mut t: Local<f32>| {
        *t += 0.05;
        for mut tr in q.iter_mut() {
            tr.translation.y = 0.01 * t.sin();
        }
    });
    // Something observable for the vacuous_run guard.
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));
    app
}

// ---------------------------------------------------------------------------
// T-H-1 (litmus): the game writes HsDeadSignal every frame; no
// system ever reads it. An informational unconsumed_messages
// finding naming the channel must appear — and must NOT gate:
// the run still reads Pass.
// ---------------------------------------------------------------------------

#[test]
fn dead_channel_fires_informationally_naming_the_message_type() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsDeadSignal>();
    app.add_systems(Update, |mut writer: MessageWriter<HsDeadSignal>| {
        writer.write(HsDeadSignal);
    });
    let report = run_scenario(&mut app, &scenario()).unwrap();
    crate::golden::check(
        "unconsumed_messages__dead_channel_fires_informationally_naming_the_message_type",
        &report,
    );
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "unconsumed_messages" && v.detail.contains("HsDeadSignal"))
        .expect("expected an unconsumed_messages finding naming HsDeadSignal");
    // Informational: the finding reports, the status stays green.
    assert_eq!(report.status, PlaytestStatus::Pass);
    // The finding must attribute the message TYPE (dead wiring is
    // useless without naming which channel died).
    assert!(
        v.target.contains("HsDeadSignal"),
        "finding target names the message type: {}",
        v.target
    );
}

// ---------------------------------------------------------------------------
// T-H-2 (discrimination/negative): a written AND read channel is
// live wiring — never a finding.
// ---------------------------------------------------------------------------

#[test]
fn consumed_channel_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsLiveSignal>();
    app.add_systems(
        Update,
        (
            |mut writer: MessageWriter<HsLiveSignal>| {
                writer.write(HsLiveSignal);
            },
            |mut reader: MessageReader<HsLiveSignal>| {
                for _e in reader.read() {}
            },
        ),
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule.as_str().starts_with("unconsumed_messages")),
        "a written-and-read channel is live wiring: {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-H-3 (writer-not-acquit / access-level detection): a plain
// `ResMut<Messages<HsPlainWritten>>` writer (no MessageWriter)
// must still count as a writer — the detection rides the ACCESS
// write bit, not the param type. Kills two mutations: a
// MessageWriter-type-sniffing detector, and a detector that lets
// the writer's implied read bit (access.rs:294-297) acquit the
// channel.
// ---------------------------------------------------------------------------

#[test]
fn resmut_written_channel_fires_and_writer_read_bit_does_not_acquit() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsPlainWritten>();
    app.add_systems(Update, |mut msgs: ResMut<Messages<HsPlainWritten>>| {
        msgs.write(HsPlainWritten);
    });
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages" && v.detail.contains("HsPlainWritten")),
        "a ResMut<Messages<T>> writer with no reader is still dead wiring: {:?}",
        report.violations
    );
    assert_eq!(report.status, PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// T-H-4 (observer blindness, fail-open): the dead-channel fixture
// PLUS one observer. Observer access sets are invisible in bevy
// 0.20 (pub(crate); the static_scan precedent), so the per-channel
// finding is WITHHELD and exactly one informational
// unconsumed_messages_blind memo discloses the blindness — never a
// false accusation, never silence about the blindness itself.
// ---------------------------------------------------------------------------

#[test]
fn observer_presence_withholds_findings_and_discloses_the_blindness() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsDeadSignal>();
    app.add_systems(Update, |mut writer: MessageWriter<HsDeadSignal>| {
        writer.write(HsDeadSignal);
    });
    app.add_observer(|_trigger: On<Add<HsObserved>>| {});
    app.world_mut().spawn(HsObserved);
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages"),
        "per-channel findings are withheld when observers exist (fail-open): {:?}",
        report.violations
    );
    let memo = report
        .violations
        .iter()
        .find(|v| v.rule == "unconsumed_messages_blind")
        .expect("the blindness memo must disclose why the audit withheld");
    assert!(
        memo.detail.contains("HsDeadSignal"),
        "the memo names the candidate channel(s): {}",
        memo.detail
    );
    assert_eq!(report.status, PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// T-H-5 (late-read negative, whole-run judgment): written frame ~0,
// read frames LATER (a startup-frequency writer vs a late reader).
// The oracle judges whole-run totals at END OF RUN — never
// per-frame — so a late consumer must not flag.
// ---------------------------------------------------------------------------

#[test]
fn late_read_channel_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsLateSignal>();
    app.add_systems(
        Update,
        (
            |mut writer: MessageWriter<HsLateSignal>,
             state: Res<bevy_playtest::driver::RunState>| {
                if state.frame < 3 {
                    writer.write(HsLateSignal);
                }
            },
            |mut reader: MessageReader<HsLateSignal>,
             state: Res<bevy_playtest::driver::RunState>| {
                if state.frame > 10 {
                    for _e in reader.read() {}
                }
            },
        ),
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages" && v.detail.contains("HsLateSignal")),
        "whole-run judgment: an early write with a LATE read is live wiring: {:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-H-6 (exclusive-system blindness, fail-open): the dead-channel
// fixture PLUS one non-driver exclusive (`&mut World`) system.
// An exclusive system may read any channel at runtime and its
// access is opaque — per-channel findings withheld, one blind memo
// (kills: treating exclusive access as "no read").
// ---------------------------------------------------------------------------

#[test]
fn exclusive_system_withholds_findings_and_discloses_the_blindness() {
    let _slot = common::run_slot();
    let mut app = base_app();
    app.add_message::<HsDeadSignal>();
    app.add_systems(Update, |mut writer: MessageWriter<HsDeadSignal>| {
        writer.write(HsDeadSignal);
    });
    app.add_systems(Update, |_world: &mut World| {});
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages"),
        "per-channel findings are withheld when an exclusive system exists: {:?}",
        report.violations
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages_blind"),
        "the blindness memo must disclose the exclusive-system blindness: {:?}",
        report.violations
    );
    assert_eq!(report.status, PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// T-H-7 (engine exemption, negative): an ENGINE-owned channel
// (bevy_input::gamepad::GamepadConnectionEvent — machinery the
// engine's plugin owns, and a channel the harness never reads in
// this minimal app) written unread must NEVER fire: the audit
// judges GAME-owned wiring only (the census's is_engine_type
// ownership filter; every Messages<T> wrapper path starts with
// bevy_ecs::, so ownership filters the INNER type).
// ---------------------------------------------------------------------------

#[test]
fn engine_owned_channel_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    // An engine-owned channel nothing in a bare app reads (only the
    // winit runner consumes RequestRedraw). NOT a gamepad/input
    // channel: the harness's own fallback pair reads those on bare
    // apps, which would make the fixture a live channel and hide
    // what this twin pins (the ownership exemption).
    app.add_message::<bevy_window::RequestRedraw>();
    app.add_systems(
        Update,
        |mut writer: MessageWriter<bevy_window::RequestRedraw>| {
            writer.write(bevy_window::RequestRedraw);
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule.as_str().starts_with("unconsumed_messages")),
        "engine-owned channels are exempt (ownership filters the inner type): {:?}",
        report.violations
    );
    assert_eq!(report.status, PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// T-H-8 (zero-taint + determinism): the SAME dead-channel fixture
// run twice — the violations lists and digest series must be
// byte-identical across the two runs (the audit never touches the
// world: it walks schedules and resource metadata post-loop, so
// no entity, archetype, or component-count movement can leak into
// the digest), and the litmus finding must fire in both.
// ---------------------------------------------------------------------------

#[test]
fn audit_is_deterministic_and_digest_neutral() {
    let _slot = common::run_slot();
    let run_once = || {
        let mut app = base_app();
        app.add_message::<HsDeadSignal>();
        app.add_systems(Update, |mut writer: MessageWriter<HsDeadSignal>| {
            writer.write(HsDeadSignal);
        });
        let scenario: Scenario = serde_json::from_str(
            r#"{"bot":{"type":"chaos","seed":42,"passive":true},
                "duration_s":0.5,"tps":60,"record_digest":true}"#,
        )
        .expect("scenario parses");
        run_scenario(&mut app, &scenario).unwrap()
    };
    let a = run_once();
    let b = run_once();
    assert!(
        a.violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages" && v.detail.contains("HsDeadSignal")),
        "precondition: the litmus fires"
    );
    let av: Vec<(&str, &str, u64)> = a
        .violations
        .iter()
        .map(|v| (v.rule.as_str(), v.target.as_str(), v.count))
        .collect();
    let bv: Vec<(&str, &str, u64)> = b
        .violations
        .iter()
        .map(|v| (v.rule.as_str(), v.target.as_str(), v.count))
        .collect();
    assert_eq!(av, bv, "violations identical across identical runs");
    let ad: Vec<(u64, u64)> = a.state_digest.iter().map(|d| (d.frame, d.hash)).collect();
    let bd: Vec<(u64, u64)> = b.state_digest.iter().map(|d| (d.frame, d.hash)).collect();
    assert_eq!(ad, bd, "digest series identical (audit is world-neutral)");
    assert_eq!(a.status, PlaytestStatus::Pass);
}

// ---------------------------------------------------------------------------
// T-H-9 (unwritten-channel negative): a game channel that is
// REGISTERED (app.add_message eagerly inserts the Messages<T>
// resource, bevy_app-0.20.1 sub_app.rs:391) but never WRITTEN — no
// system holds the access write bit — must produce NO finding.
// The dead-wiring verdict is "written but not read"; a channel
// nothing writes is merely dormant, not dead wiring. Kills the
// mutation that drops/negates the `written` guard at the write-bit
// check (unconsumed_messages.rs ~:308): such a mutant flips this
// twin to FAIL by treating any registered channel (or any read
// access on it) as a writer, while every committed positive twin
// stays green under it.
// ---------------------------------------------------------------------------

#[test]
fn registered_never_written_channel_never_fires() {
    let _slot = common::run_slot();
    let mut app = base_app();
    // Registered, never written, never read.
    app.add_message::<HsSilentChannel>();
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule.as_str().starts_with("unconsumed_messages")),
        "a registered-but-never-written channel is dormant, not dead wiring: {:?}",
        report.violations
    );
    // And no blind memo either: nothing about this channel can be
    // claimed, withheld or otherwise — the audit has no verdict at
    // all on a channel with no writer.
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "unconsumed_messages_blind"),
        "no blindness applies to a writerless world: {:?}",
        report.violations
    );
}
