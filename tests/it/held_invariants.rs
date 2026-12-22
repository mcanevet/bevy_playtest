//! `held_invariants` report section (the passing-invariant trace): the
//! pass-side evidence trace — one compact object per PASSING
//! resource_check / component_check / nodes_in_bounds invariant.
//!
//! Fixture doctrine mirrors `resource_check.rs`: frame-counter time
//! (60 tps ⇒ dt = 1/60), the scenario JSON harness, and
//! `common::run_slot()` around every `run_scenario` call.
//!
//! Suite separated from `resource_check.rs` on purpose: this is a
//! NEW report surface, own file per the work-split (no collisions
//! with other agents' edits to that suite).

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_playtest::report::HeldInvariant;
use bevy_playtest::run_scenario;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

use crate::common;

const DT: f32 = 1.0 / 60.0;

// ---------------------------------------------------------------------------
// Game-side resources
// ---------------------------------------------------------------------------

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct HeldEconomy {
    coins: i64,
}

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct HeldClock {
    elapsed_s: f32,
}

fn tick_clock(mut clock: ResMut<HeldClock>) {
    clock.elapsed_s += DT;
}

fn grow_economy(mut eco: ResMut<HeldEconomy>) {
    eco.coins += 1;
}

fn wander(mut q: Query<&mut Transform>) {
    for mut t in q.iter_mut() {
        t.translation.x = t.translation.x.sin() + 0.01;
    }
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn scenario_with_invariants(invariants: &str) -> bevy_playtest::scenario::Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":4.0,"tps":60,
            "invariants":[{{{invariants}}}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

fn economy_app(economy: fn(ResMut<HeldEconomy>)) -> App {
    let mut app = App::new();
    app.register_type::<HeldEconomy>();
    app.register_type::<HeldClock>();
    app.register_type::<Transform>();
    app.insert_resource(HeldEconomy::default());
    app.insert_resource(HeldClock::default());
    app.add_systems(Update, (economy, tick_clock, wander));
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    app
}

const COINS_NONNEGATIVE: &str = r#"
    "name": "coins_nonnegative",
    "rule": "resource_check",
    "resource": "HeldEconomy",
    "path": "coins",
    "check": "ge",
    "value": 0"#;

const COINS_EVENTUALLY_RICH: &str = r#"
    "name": "coins_eventually_rich",
    "rule": "resource_check",
    "resource": "HeldEconomy",
    "path": "coins",
    "check": "ge",
    "value": 100,
    "eventually_s": 3.0"#;

// ---------------------------------------------------------------------------
// resource_check: always-mode fields
// ---------------------------------------------------------------------------

/// A passing always-mode `resource_check` carries its extrema and the
/// margin frame: the "how close did it get" evidence a passing run
/// previously discarded.
#[test]
fn always_check_reports_extrema_and_margin_frame() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    crate::golden::check(
        "held_invariants__always_check_reports_extrema_and_margin_frame",
        &report,
    );
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "coins_nonnegative")
        .expect("held entry for passing invariant");
    assert_eq!(held.rule, "resource_check");
    assert_eq!(held.target, "HeldEconomy.coins");
    assert_eq!(held.predicate.as_deref(), Some("ge 0"));
    // Recorders observe post-update: by the first observation the
    // economy has already grown once, so the minimum sampled value
    // is 1 (not the pre-run 0). The extrema describe OBSERVED
    // frames — the frames the audit would call observable.
    assert_eq!(held.observed_min, Some(1.0));
    assert!(held.observed_max.unwrap() > held.observed_min.unwrap());
    // Observed every simulated frame (resource present from frame 0).
    assert_eq!(held.frames_matched, report.frame_count);
    // ge 0: worst = the MIN (closest to violating) = the first
    // observed frame of a monotonically growing economy.
    assert_eq!(held.worst_frame, Some(0));
    assert!(held.met_at_frame.is_none());
    assert!(held.deadline_frame.is_none());
}

/// A FAILING invariant appears in violations, never in
/// held_invariants — the two sections partition by verdict.
#[test]
fn failing_invariant_is_not_held() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    // ge 1000000 can never hold: always-mode violation.
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "impossible", "rule": "resource_check",
               "resource": "HeldEconomy", "path": "coins",
               "check": "ge", "value": 1000000"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(report.held_invariants.is_empty());
}

/// A config error (unknown resource) excludes the invariant from the
/// held section: an oracle_error already failed the run; a "held"
/// entry would be evidence for a check that never judged anything.
#[test]
fn config_error_excludes_held_entry() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "typo", "rule": "resource_check",
               "resource": "NoSuchResource", "path": "coins",
               "check": "ge", "value": 0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(report.held_invariants.is_empty());
}

/// A vacuous invariant (resource never inserted) carries a
/// vacuous_invariant finding and gets NO held entry: it proved
/// nothing, and the finding already fails the run.
#[test]
fn vacuous_invariant_gets_no_held_entry() {
    let _slot = common::run_slot();
    let mut app = App::new();
    app.register_type::<HeldEconomy>();
    app.register_type::<HeldClock>();
    app.register_type::<Transform>();
    // The CLOCK runs (so the run itself is healthy); only
    // HeldEconomy is missing: the check's resource never arrives.
    app.insert_resource(HeldClock::default());
    app.add_systems(Update, (tick_clock, wander));
    app.world_mut().spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_NONNEGATIVE)).unwrap();
    assert!(report.status.is_game_failure());
    assert!(report.held_invariants.is_empty());
}

/// Eventually-mode: met_at_frame + deadline_frame are reported, with
/// the audited ceiling formula (eventually_s × tps, ceiled). A late
/// satisfier shows its first-held frame so a pass at frame 299 of
/// 300 is finally distinguishable from a pass at frame 3.
///
/// Note: the run's overall status can still be Fail (liveness
/// oracles against a bare test app); the held section reports
/// EVIDENCE for the passing invariant, independent of the run-wide
/// verdict — the deadline demotes only THIS invariant's entry.
#[test]
fn eventually_check_reports_met_and_deadline_frames() {
    let _slot = common::run_slot();
    let mut app = economy_app(grow_economy);
    let report = run_scenario(&mut app, &scenario_with_invariants(COINS_EVENTUALLY_RICH)).unwrap();
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "coins_eventually_rich")
        .expect("held entry for passing eventually check");
    assert_eq!(held.deadline_frame, Some(180));
    let met = held.met_at_frame.expect("predicate held in time");
    assert!(
        met <= 180,
        "met_at_frame {met} exceeds the 180-frame deadline"
    );
    // The observed max should be the final grown value (≥ threshold).
    assert!(held.observed_max.unwrap() >= 100.0);
    assert_eq!(held.frames_matched, report.frame_count);
    // ge: worst = min sample = 0.0 at frame 0 for a growing economy.
    assert_eq!(held.worst_frame, Some(0));
}

/// The wire round-trip: the section deserializes with additive-field
/// discipline (older-reader simulation — absent section parses as
/// empty; present section parses field-by-field).
#[test]
fn held_section_round_trips_through_serde() {
    let entry = HeldInvariant {
        name: "demo".to_string(),
        rule: "resource_check".to_string(),
        target: "HeldEconomy.coins".to_string(),
        predicate: Some("ge 0".to_string()),
        frames_matched: 1200,
        observed_min: Some(25.0),
        observed_max: Some(132.0),
        worst_frame: Some(480),
        met_at_frame: None,
        deadline_frame: None,
        eventually_s: None,
        entity_judgments: None,
        peak_entities: None,
        peak_entities_frame: None,
        nearest_margin: None,
        nearest_margin_frame: None,
    };
    let json = serde_json::to_string(&entry).unwrap();
    let back: HeldInvariant = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, entry.name);
    assert_eq!(back.frames_matched, 1200);
    assert_eq!(back.worst_frame, entry.worst_frame);
    // Old-report compatibility: a REAL pre-section report (built by
    // the current `crashed_empty`, which omits the section entirely
    // thanks to skip_serializing_if) round-trips into this struct —
    // the additive-field discipline within schema_version 2.
    let old = bevy_playtest::report::PlaytestReport::crashed_empty();
    let json = serde_json::to_string(&old).unwrap();
    let back: bevy_playtest::report::PlaytestReport = serde_json::from_str(&json).unwrap();
    assert!(back.held_invariants.is_empty());
    assert_eq!(back.schema_version, 2);
    // Component-tier wire contract: the component fields' wire names
    // and types round-trip exactly (the entry shapes finding 1's
    // all-selector fix emits depend on).
    let component_entry = HeldInvariant {
        name: "marker".to_string(),
        rule: "component_check".to_string(),
        target: "HeldMarker.translation.z".to_string(),
        predicate: Some("ge 0".to_string()),
        frames_matched: 240,
        observed_min: None,
        observed_max: None,
        worst_frame: None,
        met_at_frame: Some(100),
        deadline_frame: Some(180),
        eventually_s: Some(3.0),
        entity_judgments: Some(240),
        peak_entities: Some(4),
        peak_entities_frame: Some(57),
        nearest_margin: Some(0.0107),
        nearest_margin_frame: Some(12),
    };
    let json = serde_json::to_string(&component_entry).unwrap();
    let back: HeldInvariant = serde_json::from_str(&json).unwrap();
    assert_eq!(back.entity_judgments, Some(240));
    assert_eq!(back.peak_entities, Some(4));
    assert_eq!(back.peak_entities_frame, Some(57));
    assert!((back.nearest_margin.unwrap() - 0.0107).abs() < 1e-9);
    assert_eq!(back.nearest_margin_frame, Some(12));
    assert_eq!(back.met_at_frame, Some(100));
    assert_eq!(back.deadline_frame, Some(180));
}

// ---------------------------------------------------------------------------
// Component-tier fixtures
// ---------------------------------------------------------------------------

/// Selector marker for the component tier (mirrors `component_check.rs`:
/// a reflected marker so the judge resolves entities by type name).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct HeldMarker;

/// Slow forward drift: z advances 0.01/frame from 1.0. Under a
/// `ge 0` always-check the value holds every frame and the FIRST
/// observed frame is already the worst (minimum) sample.
fn drift_forward(mut q: Query<&mut Transform, With<HeldMarker>>) {
    for mut t in q.iter_mut() {
        t.translation.z += 0.01;
    }
}

fn marker_app(movement: fn(Query<&mut Transform, With<HeldMarker>>)) -> App {
    let mut app = App::new();
    app.register_type::<HeldMarker>();
    app.register_type::<Transform>();
    app.add_systems(Update, movement);
    app.world_mut()
        .spawn((HeldMarker, Transform::from_xyz(0.0, 1.0, 1.0)));
    app
}

const MARKER_Z_NONNEGATIVE: &str = r#"
    "name": "marker_z_nonnegative",
    "rule": "component_check",
    "target_selector": {"with_component": {"name": "HeldMarker"}},
    "path": "translation.z",
    "check": "ge",
    "value": 0.0"#;

// ---------------------------------------------------------------------------
// component_check: held fields (workload + nearest margin)
// ---------------------------------------------------------------------------

/// A passing always-mode `component_check` names what was judged:
/// entity-judgment totals, peak scope, and the nearest-margin
/// sample — the component tier's analogue of the resource tier's
/// extrema-and-margin-frame story.
#[test]
fn component_check_reports_workload_and_nearest_margin() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(&mut app, &scenario_with_invariants(MARKER_Z_NONNEGATIVE)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "marker_z_nonnegative")
        .expect("held entry for passing component_check");
    assert_eq!(held.rule, "component_check");
    assert_eq!(held.target, "HeldMarker.translation.z");
    assert_eq!(held.predicate.as_deref(), Some("ge 0"));
    // One entity judged every frame: frames_matched == the run's
    // frame count, every frame was a judged frame, and the run-total
    // judgment count equals frames × entities.
    assert_eq!(held.frames_matched, report.frame_count);
    assert_eq!(held.entity_judgments, Some(report.frame_count));
    assert_eq!(held.peak_entities, Some(1));
    assert_eq!(held.peak_entities_frame, Some(0));
    // Numeric arc (the TRINC dogfood gap, RED twin): a
    // component_check whose resolved leaf is numeric reports the
    // run's extrema — min/max across every (frame, entity)
    // sample, frame-stamped, plus the margin frame by the
    // resource tier's direction rule. RED against the current
    // resource_check-only extrema gate, which ships None here.
    // Epsilon sized for f32 accumulation, comfortably above the
    // representational error so drift-constant tweaks don't
    // silently exhaust the headroom.
    let eps = 1e-4;
    assert!(
        (held.observed_min.unwrap() - 1.01).abs() < eps,
        "observed_min should be the first observed frame's post-drift z, got {:?}",
        held.observed_min
    );
    let expected_max = 1.0 + 0.01 * report.frame_count as f32;
    let expected_max = expected_max as f64;
    assert!(
        (held.observed_max.unwrap() - expected_max).abs() < 1e-2,
        "observed_max should be the last frame's post-drift z ≈ {expected_max}, got {:?}",
        held.observed_max
    );
    // ge 0: worst = the MIN sample's frame (the resource tier's
    // direction rule) = the first observed frame.
    assert_eq!(held.worst_frame, Some(0));
    // z starts at 1.0 and grows: the closest any judged entity came
    // to breaching `ge 0` is the FIRST observed frame's sample
    // (post-drift 1.0 + 0.01; later frames only get further).
    assert!((held.nearest_margin.unwrap() - 1.01).abs() < eps);
    assert_eq!(held.nearest_margin_frame, Some(0));
}

/// The TRINC-shaped walk proof (RED twin): a gating
/// `eventually_s component_check` on a drifting translation leaf.
/// The PASS proves the crossing; the held record must ALSO state
/// the numeric arc — how far the walk went and when it peaked —
/// the regression evidence TRINC's milestone reviews lean on
/// ("the avatar reached x = +N, at frame F"), not just
/// "some obligation held". RED against the current
/// resource_check-only extrema gate, which discards the arc.
#[test]
fn eventually_s_component_check_reports_the_walk_arc() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "walk_crosses_floor", "rule": "component_check",
               "target_selector": {"with_component": {"name": "HeldMarker"}},
               "path": "translation.z", "check": "gt", "value": -250.0,
               "eventually_s": 3.0"#,
        ),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "walk_crosses_floor")
        .expect("held entry for passing eventually_s component_check");
    // The obligation story: crossed (held from the first frame — the
    // drift starts above the floor) within the deadline.
    assert_eq!(held.met_at_frame, Some(0));
    assert_eq!(held.deadline_frame, Some(180));
    assert!(held.frames_matched > 0);
    // The arc: the extrema of the observed series, frame-stamped.
    // RED twin — currently None on every component_check row.
    assert!(
        held.observed_min.is_some(),
        "eventually_s component_check must ship the walk's min"
    );
    assert!(
        held.observed_max.is_some(),
        "eventually_s component_check must ship the walk's max"
    );
    // gt -250: worst = the MIN sample's frame (the direction rule).
    assert!(
        held.worst_frame.is_some(),
        "eventually_s component_check must ship the margin frame"
    );
}

/// Multi-entity semantics (RED twin): with two matched markers at
/// DIFFERENT leaf values, the extrema are the cross-entity min/max
//    — min/max across (frames × entities), the v1 semantics — so
/// the held record names the population's true envelope, not one
/// entity's private arc.
#[test]
fn component_check_extrema_span_the_selector_population() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    // A second marker at a LOWER z: the union's min must come from
    // THIS entity, the max from the drifting one.
    app.world_mut()
        .spawn((HeldMarker, Transform::from_xyz(0.0, 1.0, 0.5)));
    let report = run_scenario(&mut app, &scenario_with_invariants(MARKER_Z_NONNEGATIVE)).unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "marker_z_nonnegative")
        .expect("held entry for passing component_check");
    assert_eq!(held.peak_entities, Some(2));
    let eps = 1e-4;
    // RED twin — observed_min/observed_max are currently None on
    // every component_check row.
    assert!(
        (held.observed_min.unwrap() - 0.51).abs() < eps,
        "cross-entity min: the lower-z marker's first sample, got {:?}",
        held.observed_min
    );
    let expected_max = 1.0 + 0.01 * report.frame_count as f32;
    let expected_max = expected_max as f64;
    assert!(
        (held.observed_max.unwrap() - expected_max).abs() < 1e-2,
        "cross-entity max: the drifting marker's last sample, got {:?}",
        held.observed_max
    );
    // ge 0: worst = the MIN sample's frame = the lower-z marker's
    // first observed frame.
    assert_eq!(held.worst_frame, Some(0));
}

// ---------------------------------------------------------------------------
// component_check extrema: finite-only fold (adversarial round-1 NIT 1)
// ---------------------------------------------------------------------------

/// RED twin (adversarial review round 1, NIT 1): a NON-FINITE leaf
/// sample must not poison the component_check extrema. Under `ne`
/// (the only predicate a NaN value holds — ordered comparisons
/// fail NaN, but `ne` uses !approx_eq, and (NaN − thr).abs() is
/// NaN, so NaN > eps is false and ne HOLDS) a NaN leaf used to
/// seed the extrema map and then FREEZE it for the whole run: NaN
/// comparisons are false so neither extremum could ever be
/// replaced again, and the arc silently died — observed_min/
/// observed_max = NaN on a PASSING run. The Transform cannot carry
/// the NaN (the finite_transforms oracle fires loudly, failing the
/// run), so the twin plants it on a custom reflected component's
/// leaf — the shape the reviewer proved the hole with. The sibling
/// The same doctrine applies here:
/// `observe_cc_extrema` — non-finite samples are never folded.
#[test]
fn component_check_extrema_ignore_non_finite_samples() {
    let _slot = common::run_slot();
    #[derive(Component, Reflect, Default)]
    #[reflect(Component)]
    struct HeldFp {
        hp: f32,
    }
    let mut app = marker_app(drift_forward);
    app.register_type::<HeldFp>();
    // The drifting marker carries a finite hp arc; a second marker
    // carries NaN on the same leaf — `ne -250` holds for BOTH (NaN
    // ne -250 holds via !approx_eq), so the run PASSES and folds
    // every sample, including the NaN that must be discarded.
    app.world_mut().spawn((
        HeldMarker,
        HeldFp { hp: 10.0 },
        Transform::from_xyz(0.0, 1.0, 1.0),
    ));
    app.world_mut().spawn((
        HeldMarker,
        HeldFp { hp: f32::NAN },
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "nan_does_not_poison_arc", "rule": "component_check",
               "target_selector": {"with_component": {"name": "HeldFp"}},
               "path": "hp", "check": "ne", "value": -250.0"#,
        ),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "nan_does_not_poison_arc")
        .expect("held entry for passing component_check");
    // The finite marker's arc must survive the NaN neighbor
    // untouched: hp stays 10.0 every frame, so min == max == 10.0,
    // neither poisoned to NaN.
    assert_eq!(held.observed_min, Some(10.0));
    assert_eq!(held.observed_max, Some(10.0));
    // ne ⇒ no direction rule ⇒ no worst frame.
    assert_eq!(held.worst_frame, None);
}

/// A FAILING component_check lands in violations, never in the
/// held section — the partition-by-verdict doctrine holds for the
/// component tier exactly as for the resource tier.
#[test]
fn failing_component_check_is_not_held() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "impossible", "rule": "component_check",
               "target_selector": {"with_component": {"name": "HeldMarker"}},
               "path": "translation.z", "check": "lt", "value": -100.0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(report.held_invariants.is_empty());
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "component_check" && v.target == "impossible"));
}

/// An unknown selector component is a config error: the run fails
/// with an oracle_error and the invariant never reaches the held
/// section — a held entry would be evidence for a check that never
/// judged anything.
#[test]
fn component_check_config_error_excludes_held_entry() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "typo", "rule": "component_check",
               "target_selector": {"with_component": {"name": "NoSuchComponent"}},
               "path": "translation.z", "check": "ge", "value": 0.0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(report.held_invariants.is_empty());
}

/// A vacuous component_check (selector matches nothing all run)
/// carries a vacuous_invariant finding and no held entry. The shape
/// needs a REGISTERED-but-unspawned component: an unregistered name
/// is a config error instead.
#[test]
fn vacuous_component_check_gets_no_held_entry() {
    let _slot = common::run_slot();
    #[derive(Component, Reflect, Default)]
    #[reflect(Component)]
    struct SpawnlessMarker;
    let mut app = marker_app(drift_forward);
    app.register_type::<SpawnlessMarker>();
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "ghost_scope", "rule": "component_check",
               "target_selector": {"with_component": {"name": "SpawnlessMarker"}},
               "path": "translation.z", "check": "ge", "value": 0.0"#,
        ),
    )
    .unwrap();
    assert!(report.status.is_game_failure());
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target == "ghost_scope"),
        "expected a vacuous_invariant finding among {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.clone(), v.target.clone()))
            .collect::<Vec<_>>()
    );
    assert!(!report
        .held_invariants
        .iter()
        .any(|h| h.name == "ghost_scope"));
}

// ---------------------------------------------------------------------------
// nodes_in_bounds: held fields (workload, no margin)
// ---------------------------------------------------------------------------

/// A passing always-mode `nodes_in_bounds` (with_component selector)
/// reports the judge's workload — entity judgments, peak scope, its
/// frame — but no nearest margin: bounds judge containment in a
/// box, not a thresholded leaf.
#[test]
fn nodes_in_bounds_reports_workload_without_margin() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "markers_stay_close", "rule": "nodes_in_bounds",
               "target_selector": {"with_component": {"name": "HeldMarker"}},
               "min_z": -10.0, "max_z": 10.0"#,
        ),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "markers_stay_close")
        .expect("held entry for passing nodes_in_bounds");
    assert_eq!(held.rule, "nodes_in_bounds");
    // The selector component is the judged scope, not a leaf.
    assert_eq!(held.target, "HeldMarker");
    assert_eq!(held.frames_matched, report.frame_count);
    assert_eq!(held.entity_judgments, Some(report.frame_count));
    assert_eq!(held.peak_entities, Some(1));
    assert_eq!(held.peak_entities_frame, Some(0));
    // No thresholds judged ⇒ no predicate, no margin.
    assert!(held.predicate.is_none());
    assert!(held.nearest_margin.is_none());
    assert!(held.nearest_margin_frame.is_none());
    assert!(held.observed_min.is_none());
}

/// The all-selector `nodes_in_bounds` shape: no writer ever inserts
/// it into `WatchedInvariants.matched` (the scheduled judge cannot
/// touch that bookkeeping), so the collector MUST admit it on
/// judged-frames evidence alone — `frames_judged > 0` is its sole
/// vacuity test. Regression pin: this entry was previously computed
/// by the judge, accumulated by the fold, then silently discarded by
/// the collector's matched-set guard (evidence-less pass — the exact
/// hole this slice closes).
#[test]
fn all_selector_nodes_in_bounds_gets_held_entry() {
    let _slot = common::run_slot();
    let mut app = marker_app(drift_forward);
    let report = run_scenario(
        &mut app,
        &scenario_with_invariants(
            r#""name": "everything_stays_close", "rule": "nodes_in_bounds",
               "min_z": -10.0, "max_z": 10.0"#,
        ),
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::report::PlaytestStatus::Pass);
    let held = report
        .held_invariants
        .iter()
        .find(|h| h.name == "everything_stays_close")
        .expect("held entry for passing all-selector nodes_in_bounds");
    assert_eq!(held.rule, "nodes_in_bounds");
    // Documented leaf target for the all-selector: the whole world
    // is the judged scope.
    assert_eq!(held.target, "all");
    assert_eq!(held.frames_matched, report.frame_count);
    // One judged entity (the marker) every frame.
    assert_eq!(held.entity_judgments, Some(report.frame_count));
    assert_eq!(held.peak_entities, Some(1));
    assert!(held.nearest_margin.is_none());
    assert!(held.predicate.is_none());
}

// ---------------------------------------------------------------------------
// Sizing: 20 invariants ≈ 3 KB (the documented constant-size claim)
// ---------------------------------------------------------------------------

/// The documented sizing claim, made executable: 20 serialized
/// held-invariant objects stay in the low-KB range — the reason the
/// section ships default-on with no opt-in tier.
#[test]
fn twenty_held_invariants_serialize_under_4kb() {
    let mut entries = Vec::new();
    for i in 0..20 {
        entries.push(HeldInvariant {
            name: format!("lumen_never_negative_{i}"),
            rule: "resource_check".to_string(),
            target: "demo_game::economy::Economy.lumen".to_string(),
            predicate: Some("ge 0".to_string()),
            frames_matched: 1200,
            observed_min: Some(25.0),
            observed_max: Some(132.0),
            worst_frame: Some(480),
            met_at_frame: None,
            deadline_frame: None,
            eventually_s: None,
            entity_judgments: None,
            peak_entities: None,
            peak_entities_frame: None,
            nearest_margin: None,
            nearest_margin_frame: None,
        });
    }
    let json = serde_json::to_string(&entries).unwrap();
    // The documented estimate is ≈3 KB for 20 invariants. Allow generous headroom to
    // a hard bound of 4 KB so formatting drift doesn't flake CI.
    assert!(
        json.len() < 4 * 1024,
        "20 held_invariants serialized to {} bytes (> 4 KB)",
        json.len()
    );
}

// ---------------------------------------------------------------------------
// BatteryConfig::new (the constructor fix)
// ---------------------------------------------------------------------------

/// deferral note wanted — WITHOUT a trait Default (the `binary`
/// field has no sensible default; the rationale stands, only the
/// convenience was missing).
#[test]
fn battery_config_new_matches_run_defaults() {
    let cfg = bevy_playtest::battery::BatteryConfig::new("/path/to/game");
    assert_eq!(cfg.binary, "/path/to/game");
    assert_eq!(cfg.scenario, bevy_playtest::battery::BUILTIN_BATTERY);
    assert_eq!(
        cfg.timeout_secs,
        bevy_playtest::battery::DEFAULT_TIMEOUT_SECS
    );
    assert_eq!(cfg.seed_override, None);
}
