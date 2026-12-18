//! Order-fragility oracle twins: deterministic schedule shuffle seeds
//! detect game behavior depending on unconstrained system order, stay
//! quiet on deterministic ordering, and leave the default path untouched.

use crate::common;

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_playtest::order_fragility::run_scenario_order_checked;
use bevy_playtest::rules::Rule;
use bevy_playtest::scenario::Scenario;
use bevy_playtest::state::PlaytestReport;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
struct OrderCounter(i64);

fn bump(mut counter: ResMut<OrderCounter>) {
    counter.0 += 1;
}

fn double(mut counter: ResMut<OrderCounter>) {
    counter.0 *= 2;
}

static NONDET_CALLS: AtomicI64 = AtomicI64::new(0);

fn nondeterministic_counter(mut counter: ResMut<OrderCounter>) {
    counter.0 = NONDET_CALLS.fetch_add(1, Ordering::SeqCst);
}

fn reflect_counter(app: &mut App) {
    app.init_resource::<OrderCounter>();
    app.init_resource::<bevy_ecs::reflect::AppTypeRegistry>();
    {
        let registry = app.world().resource::<bevy_ecs::reflect::AppTypeRegistry>();
        registry.0.write().register::<OrderCounter>();
    }
    app.world_mut().spawn(Transform::default());
}

fn order_fragile_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    reflect_counter(&mut app);
    // Both systems mutate the same resource with no relative ordering:
    // bump-then-double yields 2, double-then-bump yields 1.
    app.add_systems(Update, (bump, double));
    app
}

fn order_deterministic_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    reflect_counter(&mut app);
    app.add_systems(Update, (bump, double).chain());
    app
}

fn nondeterministic_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    reflect_counter(&mut app);
    app.add_systems(Update, nondeterministic_counter);
    app
}

fn crashing_app() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Transform::default());
    });
    app.add_systems(Update, || panic!("order fragility crash fixture"));
    app
}

fn scenario(extra: &str) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":0.05,"tps":60{extra}}}"#
    ))
    .expect("scenario parses")
}

fn order_findings(report: &PlaytestReport) -> Vec<&bevy_playtest::state::ViolationEntry> {
    report
        .violations
        .iter()
        .filter(|v| v.rule == "order_fragility")
        .collect()
}

#[test]
fn order_fragile_systems_are_detected_with_stable_rule_target_detail() {
    let _slot = common::run_slot();
    let scenario = scenario(r#","order_fragility":{"seeds":[1,2,3,4,5,6,7,8]}"#);
    let report = run_scenario_order_checked(order_fragile_app, &scenario).unwrap();
    assert_eq!(report.order_fragility_checked, Some(true));
    let findings = order_findings(&report);
    assert!(
        !findings.is_empty(),
        "unconstrained conflicting systems must diverge under at least one seed: {:?}",
        report
            .violations
            .iter()
            .map(|v| (v.rule.name(), &v.target))
            .collect::<Vec<_>>()
    );
    for finding in &findings {
        assert!(
            finding.target.starts_with("seed:"),
            "stable per-seed target: {}",
            finding.target
        );
        assert!(
            finding.detail.contains("shuffle_seed"),
            "{}",
            finding.detail
        );
        assert!(
            finding.detail.contains("state-digest frame"),
            "{}",
            finding.detail
        );
        assert!(
            finding.detail.contains("informational initially"),
            "{}",
            finding.detail
        );
    }
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "order_fragility is informational initially"
    );
    let rule = Rule::from_name("order_fragility").expect("registered rule");
    assert!(rule.is_informational());
    assert!(!rule.meaning().is_empty());
}

#[test]
fn deterministic_order_stays_quiet_across_seeds() {
    let _slot = common::run_slot();
    let scenario = scenario(r#","order_fragility":{"seeds":[1,2,3,4]}"#);
    let report = run_scenario_order_checked(order_deterministic_app, &scenario).unwrap();
    assert_eq!(report.order_fragility_checked, Some(true));
    assert!(
        order_findings(&report).is_empty(),
        "explicitly chained systems must not trigger order_fragility: {:?}",
        order_findings(&report)
            .iter()
            .map(|v| &v.detail)
            .collect::<Vec<_>>()
    );
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Pass);
}

#[test]
fn shuffle_seeds_are_deterministic() {
    let _slot = common::run_slot();
    let scenario = scenario(r#","order_fragility":{"seeds":[1,2,3,4,5,6,7,8]}"#);
    let first = run_scenario_order_checked(order_fragile_app, &scenario).unwrap();
    let second = run_scenario_order_checked(order_fragile_app, &scenario).unwrap();
    let first_findings: Vec<_> = order_findings(&first)
        .into_iter()
        .map(|v| (v.target.clone(), v.first_frame, v.detail.clone()))
        .collect();
    let second_findings: Vec<_> = order_findings(&second)
        .into_iter()
        .map(|v| (v.target.clone(), v.first_frame, v.detail.clone()))
        .collect();
    assert!(!first_findings.is_empty());
    assert_eq!(
        first_findings, second_findings,
        "same seeds must produce identical findings, frames and hashes"
    );
    assert_eq!(
        first.state_digest, second.state_digest,
        "canonical digest series must be identical run to run"
    );
}

#[test]
fn default_path_is_unchanged_and_emits_no_order_fields() {
    let _slot = common::run_slot();
    let scenario = scenario("");
    let mut app = order_fragile_app();
    let report = bevy_playtest::driver::run_scenario(&mut app, &scenario).unwrap();
    assert!(order_findings(&report).is_empty());
    assert_eq!(report.order_fragility_checked, None);
    assert_eq!(report.schedule_shuffle_seed, None);
    let json = serde_json::to_string(&report).unwrap();
    assert!(
        !json.contains("order_fragility_checked") && !json.contains("schedule_shuffle_seed"),
        "absent opt-in fields must not change default report bytes: {json}"
    );
}

#[test]
fn direct_shuffle_seed_knob_applies_deterministically() {
    let _slot = common::run_slot();
    let scenario = scenario(r#","schedule_shuffle_seed":1"#);
    let mut app = order_fragile_app();
    let report = bevy_playtest::driver::run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(report.schedule_shuffle_seed, Some(1));
    assert_eq!(report.order_fragility_checked, None);
}

#[test]
fn hidden_nondeterminism_is_inconclusive_not_an_order_accusation() {
    let _slot = common::run_slot();
    NONDET_CALLS.store(0, Ordering::SeqCst);
    let scenario = scenario(r#","order_fragility":{"seeds":[1,2]}"#);
    let builds = AtomicUsize::new(0);
    let report = run_scenario_order_checked(
        || {
            builds.fetch_add(1, Ordering::SeqCst);
            nondeterministic_app()
        },
        &scenario,
    )
    .unwrap();
    assert_eq!(report.order_fragility_checked, Some(false));
    assert!(
        order_findings(&report).is_empty(),
        "nondeterminism must not be misattributed to system order: {:?}",
        order_findings(&report)
            .iter()
            .map(|v| &v.detail)
            .collect::<Vec<_>>()
    );
    let inconclusive: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "order_fragility_inconclusive")
        .collect();
    assert_eq!(inconclusive.len(), 1, "{:?}", report.violations);
    assert_eq!(inconclusive[0].target, "run");
    assert!(
        inconclusive[0].detail.contains("canonical control")
            || inconclusive[0].detail.contains("canonical-repeat"),
        "{}",
        inconclusive[0].detail
    );
    assert!(
        inconclusive[0].detail.contains("withheld"),
        "{}",
        inconclusive[0].detail
    );
    assert_eq!(
        builds.load(Ordering::SeqCst),
        2,
        "canonical + control only; seed runs are skipped once inconclusive"
    );
    let rule = Rule::from_name("order_fragility_inconclusive").expect("registered rule");
    assert!(rule.is_informational());
}

#[test]
fn canonical_crash_is_exempt_and_never_stamps_checked_true() {
    let _slot = common::run_slot();
    let scenario = scenario(r#","order_fragility":{"seeds":[1,2]}"#);
    let builds = AtomicUsize::new(0);
    let report = run_scenario_order_checked(
        || {
            builds.fetch_add(1, Ordering::SeqCst);
            crashing_app()
        },
        &scenario,
    )
    .unwrap();
    assert_eq!(report.status, bevy_playtest::enums::PlaytestStatus::Crash);
    assert_eq!(report.order_fragility_checked, Some(false));
    assert!(order_findings(&report).is_empty());
    assert_eq!(
        builds.load(Ordering::SeqCst),
        1,
        "crash-exempt: no control or seed passes run"
    );
}

#[test]
fn order_fragility_validation_rejects_dishonest_configs() {
    for (extra, needle) in [
        (
            r#","single_threaded":false,"order_fragility":{}"#,
            "single_threaded",
        ),
        (
            r#","simulated_time":false,"order_fragility":{}"#,
            "simulated_time",
        ),
        (
            r#","verify_replay":true,"order_fragility":{}"#,
            "verify_replay",
        ),
        (
            r#","order_fragility":{},"schedule_shuffle_seed":1"#,
            "schedule_shuffle_seed",
        ),
        (r#","order_fragility":{"seeds":[]}"#, "at least one"),
        (r#","order_fragility":{"seeds":[3,3]}"#, "duplicate"),
    ] {
        let scenario = scenario(extra);
        let err = bevy_playtest::scenario::validate_scenario(&scenario)
            .expect_err(&format!("must reject {extra}"))
            .to_string();
        assert!(err.contains(needle), "error should mention {needle}: {err}");
    }
    let parsed: Scenario = serde_json::from_str(
        r#"{"bot":{"type":"explorer"},"duration_s":1.0,"order_fragility":{}}"#,
    )
    .unwrap();
    assert_eq!(parsed.order_fragility.unwrap().seeds, vec![1]);
}
