//! Behavioral battery for the `eventually_enters` rule: the
//! at-least-once region-membership oracle (the pass-side
//! counterpart of `forbidden_region`). A selected entity must
//! enter the declared region at least once inside the declared
//! after_s/before_s window (frame-clock seconds, default
//! 0..duration — a defaulted window is PRINTED in every
//! finding). No episodes, no soak: the grazing one-frame clip
//! counts exactly as much as a committed stay.
//!
//! Two RED shapes are pinned: the never-arriving-courier miss
//! (an obligated actor never arrives — the run must FAIL, never
//! read green) and the fly-over false-confidence case (drift-in
//! legitimately satisfies the
//! no-order form). The order-scoped form pins the
//! per-entity-obligation doctrine: an entity entering without
//! ever matching the order selector must not discharge another
//! entity's obligation.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

/// Marker component acting as the target selector. Uniquely
/// named: other suites register their own markers, and
/// short-name resolution is ambiguous across same-named types.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub(crate) struct EeCourier;

/// The order-scoped obligation marker: only courier entities
/// carrying this are OBLIGATED to enter (the per-entity
/// obligation form).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct EeTasked;

fn scenario_with_invariant(inv: &str) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":2.0,"tps":60,
            "invariants":[{{{inv}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

/// The destination box: centered at x=1.0, extending 0.5 along
/// x/z and 1.0 along y.
const DEST_REGION: &str = r#"
    "region": {"center": [1.0, 0.5, 0.0], "half_extents": [0.5, 1.0, 0.5]}"#;

// ---------------------------------------------------------------------------
// RED/GREEN litmus pair: the never-arriving-courier miss
// ---------------------------------------------------------------------------

/// THE miss shape (RED): the courier is recalled at spawn and
/// never travels — the run ends with the destination unreached.
/// The run must FAIL (the false-confidence class this rule
/// kills), with the miss carrying the nearest-approach and
/// last-position triage evidence and the effective window
/// printed.
#[test]
fn never_arriving_courier_fails_gating() {
    let _slot = common::run_slot();
    let mut app = stationary_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    crate::golden::check(
        "eventually_enters__never_arriving_courier_fails_gating",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "eventually_enters")
        .expect("expected an eventually_enters miss finding");
    // The effective window is printed: the DEFAULT is 0..2.0 —
    // a defaulted window is a printed fact, never an assumption.
    assert!(v.detail.contains("0.000s–2.000s"), "{}", v.detail);
    assert!(v.detail.contains("ever entered"), "{}", v.detail);
    assert!(v.detail.contains("nearest-approach"), "{}", v.detail);
    // The triage evidence: the miss meta carries the effective
    // window and a roster with the courier's last position.
    let meta = v.meta.as_ref().expect("miss finding carries _meta");
    let ee = meta
        .eventually_enters_miss
        .as_ref()
        .expect("miss meta block");
    assert_eq!(ee.after_s, 0.0);
    assert_eq!(ee.before_s, 2.0);
    assert_eq!(ee.roster.len(), 1);
    // Spawned at x=-1.0; the region's near face is at x=0.5, so
    // the nearest distance is 1.5 (the box-distance doctrine).
    assert!((ee.roster[0].nearest_distance.unwrap() - 1.5).abs() < 0.2);
    assert!(!ee.roster_truncated);
}

/// The GREEN half: the same courier DRIFTS into the destination
/// mid-run (one frame inside suffices — at-least-once means the
/// grazing clip counts). The run passes, and the held record
/// carries the satisfied evidence: entry frame and position, and
/// the first-entry span.
#[test]
fn drifting_in_courier_passes_with_evidence() {
    let _slot = common::run_slot();
    let mut app = drifting_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    assert!(report
        .violations
        .iter()
        .all(|v| v.rule != "eventually_enters"));
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "courier_arrives")
        .expect("held record for the satisfied obligation");
    assert!(held.ee_entry_frame.expect("entry frame evidence") > 0);
    assert!(held
        .ee_entry_position
        .expect("entry position evidence")
        .iter()
        .all(|p| p.is_finite()));
    assert!(held.ee_entry_span_frames.is_some());
    assert!(held.frames_matched > 0);
    assert!(held.entity_judgments.is_some_and(|j| j > 0));
    // The pass-side predicate names the windowed obligation.
    assert!(held
        .predicate
        .as_deref()
        .is_some_and(|p| p.contains("inside once")));
}

/// The stationary fixture: one courier parked OUTSIDE the region
/// forever — the never-arriving shape. The x-wiggle keeps
/// frozen_world quiet (a constant transform is a freeze).
fn stationary_fixture() -> App {
    let mut app = App::new();
    app.register_type::<EeCourier>();
    app.register_type::<Transform>();
    app.add_systems(Update, wiggling_park);
    app.world_mut()
        .spawn((EeCourier, Transform::from_xyz(-1.0, 0.5, 0.0)));
    app
}

/// Drift toward the destination: x advances 0.02/frame from
/// -1.0, entering the region's near face (x=0.5) around frame 75
/// — comfortably inside the default 0..2.0s window.
fn drifting_fixture() -> App {
    let mut app = App::new();
    app.register_type::<EeCourier>();
    app.register_type::<Transform>();
    app.add_systems(Update, drift_to_dest);
    app.world_mut()
        .spawn((EeCourier, Transform::from_xyz(-1.0, 0.5, 0.0)));
    app
}

fn wiggling_park(mut q: Query<&mut Transform, With<EeCourier>>, mut phase: Local<f32>) {
    *phase += 0.37;
    for mut t in q.iter_mut() {
        t.translation.z = phase.sin() * 0.01;
    }
}

fn drift_to_dest(mut q: Query<&mut Transform, With<EeCourier>>) {
    for mut t in q.iter_mut() {
        t.translation.x = (t.translation.x + 0.02).min(1.5);
    }
}

// ---------------------------------------------------------------------------
// Window semantics
// ---------------------------------------------------------------------------

/// A declared window the entry happens AFTER: drift-in arrives
/// at ~1.25s but the window closes at 1.0s — the entry never
/// happened AS JUDGED. Gating miss with the authored window
/// printed (not the default).
#[test]
fn entry_after_the_window_is_a_miss() {
    let _slot = common::run_slot();
    let mut app = drifting_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}, "after_s": 0.0, "before_s": 1.0"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "eventually_enters")
        .expect("window-miss finding");
    assert!(v.detail.contains("0.000s–1.000s"), "{}", v.detail);
}

// ---------------------------------------------------------------------------
// Order-scoped form: per-entity obligations
// ---------------------------------------------------------------------------

/// Two couriers, one tasked: the UNtasked courier enters (drift-in),
/// the tasked one parks. Entering without matching the order
/// selector must NOT discharge the tasked entity's obligation —
/// the run fails and the roster names the TASKED entity.
#[test]
fn untasked_entry_does_not_discharge_tasked_obligation() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EeCourier>();
    app.register_type::<EeTasked>();
    app.register_type::<Transform>();
    // Only the UNTASKED courier drifts: `drift_to_dest` selects
    // With<EeCourier>, so a shared query would drag the tasked
    // courier into the region too — discharging the very
    // obligation the test pins. Disjoint movement keeps the
    // tasked entity parked outside.
    app.add_systems(Update, (untasked_drift_to_dest, tasked_park));
    // Parked first in spawn order: roster ordering is
    // nearest-first, not spawn-first — asserted by distance.
    app.world_mut()
        .spawn((EeCourier, EeTasked, Transform::from_xyz(-1.0, 0.5, 0.0)));
    app.world_mut()
        .spawn((EeCourier, Transform::from_xyz(0.9, 0.5, 0.0)));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "tasked_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               "order_selector": {{"with_component": {{"name": "EeTasked"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "eventually_enters")
        .expect("order-scoped miss finding");
    let meta = v.meta.as_ref().expect("miss meta");
    let ee = meta
        .eventually_enters_miss
        .as_ref()
        .expect("miss meta block");
    // Exactly the obligated entity in the roster: 1 obligated,
    // 1 never-entering.
    assert_eq!(ee.obligated_entities, Some(1));
    assert_eq!(ee.roster.len(), 1);
}

/// Both couriers tasked, both arrive — the satisfied
/// order-scoped pass.
#[test]
fn tasked_couriers_both_arriving_passes() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EeCourier>();
    app.register_type::<EeTasked>();
    app.register_type::<Transform>();
    app.add_systems(Update, (drift_to_dest,));
    app.world_mut()
        .spawn((EeCourier, EeTasked, Transform::from_xyz(-1.0, 0.5, 0.0)));
    app.world_mut()
        .spawn((EeCourier, EeTasked, Transform::from_xyz(-1.1, 0.5, 0.0)));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "tasked_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               "order_selector": {{"with_component": {{"name": "EeTasked"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
}

fn tasked_park(mut q: Query<&mut Transform, With<EeTasked>>, mut phase: Local<f32>) {
    *phase += 0.37;
    for mut t in q.iter_mut() {
        t.translation.z = phase.sin() * 0.01;
    }
}

/// Drift applies to couriers WITHOUT the task marker only —
/// the untasked-entry test's movement split.
fn untasked_drift_to_dest(mut q: Query<&mut Transform, (With<EeCourier>, Without<EeTasked>)>) {
    for mut t in q.iter_mut() {
        t.translation.x = (t.translation.x + 0.02).min(1.5);
    }
}

/// A plain transform holder keeping the world observable —
/// no marker, no region interaction.
fn bystander_wiggle(mut q: Query<&mut Transform>, mut phase: Local<f32>) {
    *phase += 0.37;
    for mut t in q.iter_mut() {
        t.translation.z = phase.sin() * 0.01;
    }
}

// ---------------------------------------------------------------------------
// Vacuity: the loud-failure doctrine
// ---------------------------------------------------------------------------

/// A target selector that never matched over the run: the
/// obligation was about nothing — `vacuous_invariant`, gating.
#[test]
fn zero_match_target_selector_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EeCourier>(); // Registered, never spawned.
    app.register_type::<Transform>();
    // A bystander without the marker: the world is observable
    // (vacuous_run stays quiet), but the target selector still
    // matches nothing — so the EE-SPECIFIC vacuity audit is the
    // path exercised, not the driver-wide zero-entity guard.
    app.add_systems(Update, bystander_wiggle);
    app.world_mut()
        .spawn((Transform::from_xyz(-1.0, 0.5, 0.0),));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "courier_arrives")
        .expect("vacuous finding for the zero-match selector");
    assert!(v.detail.contains("never had a checkable"), "{}", v.detail);
}

/// A declared order_selector that never matched: an order
/// clause about nothing obligates nothing — vacuous, gating,
/// even though the target selector matched and entities entered.
#[test]
fn never_matching_order_selector_is_vacuous() {
    let _slot = common::run_slot();
    let mut app = drifting_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "tasked_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               "order_selector": {{"with_component": {{"name": "EeTasked"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "vacuous_invariant" && v.target == "tasked_arrives")
        .expect("vacuous finding for the never-matching order selector");
    assert!(v.detail.contains("order_selector"), "{}", v.detail);
    // And NOT a satisfied pass: vacuity gates even though the
    // courier physically entered.
    assert!(!report
        .violations
        .iter()
        .any(|v| v.rule == "eventually_enters"));
}

// ---------------------------------------------------------------------------
// warn_only: the advisory downgrade
// ---------------------------------------------------------------------------

/// The same miss under `warn_only: true`: same evidence, the
/// advisory name, NON-GATING — the run reads Pass with the
/// advisory riding in violations[]. The author's recorded
/// choice, not a harness judgment.
#[test]
fn warn_only_downgrades_to_non_gating_advisory() {
    let _slot = common::run_slot();
    let mut app = stationary_fixture();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}, "warn_only": true"#,
            DEST_REGION
        )),
    )
    .unwrap();
    // NON-GATING: the miss is on the record, the run still Passes.
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "eventually_enters_advisory")
        .expect("advisory finding under the advisory name");
    assert!(v.detail.contains("ever entered"), "{}", v.detail);
    // Same evidence block under the advisory name.
    assert!(v
        .meta
        .as_ref()
        .and_then(|m| m.eventually_enters_miss.as_ref())
        .is_some_and(|ee| ee.before_s > 0.0));
    // And the finding_summary counts it as warn_only, not gating.
    let summary = report.finding_summary.as_ref().expect("summary computed");
    assert_eq!(summary.gating, 0);
    assert_eq!(summary.warn_only, 1);
    // The held record is EXCLUDED for the failed invariant (its
    // advisory entry means the obligation missed — no held
    // evidence may read as satisfied).
    assert!(report
        .held_invariants
        .iter()
        .all(|h| h.name != "courier_arrives"));
}

// ---------------------------------------------------------------------------
// The all-NaN corner: the wire stays finite and honest
// ---------------------------------------------------------------------------

/// A courier whose Transform is NaN at EVERY observed frame:
/// the miss must still fire (gating) with the roster entry
/// carrying NO nearest_distance/nearest_frame/last_position —
/// absent on the wire, never `null`-serialized infinities —
/// and the finite_transforms finding owning the corruption.
/// The whole report must remain STRICTLY JSON-round-trippable
/// (non-finite floats would render as `null` and poison strict
/// consumers).
#[test]
fn all_nan_translations_keep_the_wire_finite() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<EeCourier>();
    app.register_type::<Transform>();
    // A moving witness keeps the world observable (frozen_world
    // and the vacuous_run guard stay quiet); the NAN courier is
    // the one the miss is about.
    app.add_systems(Update, (nan_blitz, bystander_wiggle));
    app.world_mut()
        .spawn((EeCourier, Transform::from_xyz(f32::NAN, f32::NAN, f32::NAN)));
    app.world_mut().spawn(Transform::from_xyz(2.0, 0.5, 0.0));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariant(&format!(
            r#""name": "courier_arrives", "rule": "eventually_enters",
               "target_selector": {{"with_component": {{"name": "EeCourier"}}}},
               {}"#,
            DEST_REGION
        )),
    )
    .unwrap();
    // The run fails: at-least-once was never proved (and the
    // transforms were corrupt besides).
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Fail);
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "eventually_enters")
        .expect("the miss still fires on an all-NaN record");
    // The detail says so plainly instead of printing a phantom
    // distance.
    assert!(v.detail.contains("no finite approach"), "{}", v.detail);
    let ee = v
        .meta
        .as_ref()
        .and_then(|m| m.eventually_enters_miss.as_ref())
        .expect("miss meta block");
    assert_eq!(ee.roster.len(), 1);
    // THE wire contract: the evidence fields are ABSENT, not
    // null/infinity — the roster row never invents a distance.
    assert_eq!(ee.roster[0].nearest_distance, None);
    assert_eq!(ee.roster[0].nearest_frame, None);
    assert_eq!(ee.roster[0].last_position, None);
    assert!(!ee.roster_truncated);
    // finite_transforms owns the corruption finding.
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "finite_transforms"));
    // The whole report stays JSON-strict: no non-finite float can
    // survive a round trip (serde_json renders them null and
    // strict consumers reject the artifact).
    let json = serde_json::to_string(&report).expect("report serializes");
    let back: bevy_playtest::state::PlaytestReport =
        serde_json::from_str(&json).expect("report round-trips");
    assert_eq!(back.status, report.status);
}

/// NaN every frame: the corruption shape the all-NaN corner is
/// about (the position is re-poisoned each tick so no legitimate
/// finite observation can ever fold).
fn nan_blitz(mut q: Query<&mut Transform, With<EeCourier>>) {
    for mut t in q.iter_mut() {
        t.translation = bevy_math::Vec3::splat(f32::NAN);
    }
}
