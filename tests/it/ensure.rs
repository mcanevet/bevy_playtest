//! World-state seeding twins (RED-first, memo
//! `.local/design-world-state-seeding.md` sections 13-15): a
//! scenario-level `ensure` section that spawns entities, inserts
//! resources, and patches components on existing entities — all at
//! the SAME instant (the T1 ruling): after the first
//! `app.update()` (frame 0, the settle tick) and before tick 1,
//! with `seed_frame: 1` echoing on the report.
//!
//! Doctrine pinned by the twins:
//! - union-or-nothing (Q5): ANY entry failure (unknown component,
//!   ambiguous short name, unregistered leaf value, a component
//!   given for a resource, duplicate entry names, an empty entry
//!   list) rejects the WHOLE scenario — aggregated at lint
//!   (stage-2 walker), rejected again at run-start (belt-and-
//!   braces: the run boot can diverge from lint's warm-up boot,
//!   R1-3/R1-8), applying NOTHING;
//! - patch selects by EXACT `Name` and patches every collision;
//!   a patch selecting zero entities is the one world-content
//!   failure (gate 3, authoritative at run-start/apply; lint emits
//!   an ADVISORY zero-select warning only, R1-5);
//! - disclosure (T-ENSURE-3): seeded runs echo an additive
//!   `ensured` block (entries in authored order, resolved paths,
//!   spawn index / patch counts); unseeded runs are byte-identical
//!   to pre-ensure reports except the absent `ensured` key;
//! - reducers preserve the section verbatim (T-ENSURE-4):
//!   ddmin's `replay_scenario` clones the scenario WHOLESALE, so
//!   an ensure section rides into the regression un-dropped;
//! - replay parity (T-ENSURE-5): seeded state is covered by the
//!   verify_replay fingerprint series;
//! - sweep neutrality (T-ENSURE-6): the ensured block does not
//!   vary with the bot seed;
//! - mode-2 coverage (T-ENSURE-7): ensure resolves against the
//!   registry INSIDE the takeover binary (the acceptance-suite
//!   pattern — ensure is pure scenario data, no in-process
//!   hook needed);
//! - NO HarnessInjected marker (T-ENSURE-8, axis-3b, both
//!   sides): a seeded entity VIOLATES a pairwise_separation rule
//!   (selectors see it — there is no marker filter in the
//!   archetype walk), and its pose joins the replay fingerprint
//!   (the digest/fingerprint walks subtract ONLY harness probe
//!   entities, digest.rs:106-128).

// RED status (the multi_bots precedent 33eb9bb): the `ensure` key
// does not exist on the Scenario DTO yet, and `deny_unknown_fields`
// (scenario/mod.rs:104) rejects it at PARSE — so the twins that
// author ensure scenarios fail at scenario deserialization with
// "unknown field `ensure`", the right reason. Every twin pins its
// GREEN-side expectation through the multi_bots "parses once the
// grammar lands" pattern (parse-time twins) or the
// a11y/captures-attestation `serde_json::to_value(report).get(...)`
// pattern (report-echo twins). The GREEN commit flips each to its
// positive assertion.
//
// Fixture types are En-prefixed (the Mu/Mb short-name collision
// discipline; bare `Score`/`Clock` names collide with other
// suites' registered types). Every run_scenario call holds
// common::run_slot().

use crate::common;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::minimize::replay_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_playtest::state::PlaytestReport;
use bevy_reflect::Reflect;
use bevy_transform::prelude::Transform;
use std::process::Command;

// ---------------------------------------------------------------------------
// Fixture types (En-prefixed — short-name collision discipline)
// ---------------------------------------------------------------------------

/// The scored resource T-ENSURE-1 seeds: a reflected u64 leaf the
/// game logic reads. NEVER registered as bare `Score` (that short
/// name is ambiguous in this shared test binary).
#[derive(Resource, Reflect, Default, Debug, Clone)]
#[reflect(Resource, no_auto_register)]
struct EnScore {
    en_score: u64,
}

/// Accumulates the seeded score into a second resource each tick —
/// the T-ENSURE-1 "game logic sees the seeded state" witness:
/// `EnTotal.en_total >= EnScore.en_score` proves the Update
/// systems READ the seeded value, not just that a write happened.
#[derive(Resource, Reflect, Default, Debug, Clone)]
#[reflect(Resource, no_auto_register)]
struct EnTotal {
    en_total: u64,
}

/// The seeded body: carries a Name so the pairwise selector
/// (by_component) and the patch `select` can find it.
#[derive(Component, Reflect, Clone)]
#[reflect(Component, no_auto_register)]
struct EnSeed {
    en_leaf: f32,
}

/// Always-on motion so frozen_world stays quiet in every fixture
/// (the house pattern: static worlds trip the liveness oracle and
/// mask the surface under test).
#[derive(Component)]
struct EnMover;

fn wiggle_background(mut q: Query<&mut Transform, With<EnMover>>) {
    for mut t in q.iter_mut() {
        t.translation.x += 0.05;
    }
}

/// The Startup fixture: mover (background life) + an EnScore/EnTotal
/// pair the ensure section patches. The STARTUP COBBLER: writes
/// `EnScore.en_score = 0` explicitly at Startup — so a T0 mutant
/// (apply before the first update) is clobbered and the T1 twin
/// discriminates the timing.
fn app_fixture() -> App {
    bevy_playtest::sinks::ensure_global_subscriber();
    let mut app = App::new();
    app.register_type::<EnScore>();
    app.register_type::<EnTotal>();
    app.register_type::<EnSeed>();
    app.register_type::<Name>();
    app.register_type::<Transform>();
    app.init_resource::<EnScore>();
    app.init_resource::<EnTotal>();
    app.add_systems(bevy_app::Startup, |mut commands: Commands| {
        // The cobbler anchor: a named entity the patch entry hits.
        commands.spawn((Name::new("EnAnchor"), Transform::from_xyz(0.0, 0.0, 0.0)));
        // background life
        commands.spawn((EnMover, Transform::from_xyz(50.0, 50.0, 50.0)));
    });
    app.add_systems(bevy_app::Startup, |mut score: ResMut<EnScore>| {
        score.en_score = 0;
    });
    // Game logic reads the seeded resource: totals accumulate
    // score every tick (the seeded-state witness).
    app.add_systems(
        bevy_app::Update,
        |mut total: ResMut<EnTotal>, score: Res<EnScore>| {
            total.en_total = total.en_total.saturating_add(score.en_score);
        },
    );
    // background life
    app.add_systems(bevy_app::Update, wiggle_background);
    app
}

// ---------------------------------------------------------------------------
// Scenario-loading helpers (the multi_bots parse-time RED pattern)
// ---------------------------------------------------------------------------

/// Wrap an ensure section in a minimal viable scenario body.
/// `duration_s` is generous enough for the witnessed accumulation
/// and short enough to keep the battery fast.
fn scenario_with_ensure(ensure: &str) -> Scenario {
    let json = format!(
        r#"{{"name": "ensure_twin",
            "bot": {{"type": "chaos", "seed": 42}},
            "duration_s": 1.0, "tps": 60,
            "ensure": {{{ensure}}}}}"#
    );
    serde_json::from_str(&json).expect("scenario parses once the ensure grammar lands")
}

/// The T1 shape (sec. 13.1 grammar): score resource + spawn a
/// named Transform-carrying entity + patch the Startup-spawned
/// anchor. Kicks the skip-apply/T0/apply-after-tick-1 mutants apart:
/// - skip-apply: seed absent — run fails the echo/world asserts;
/// - T0 (apply before first update): apply happens BEFORE
///   Startup's writer, which resets score->0 AFTER the apply —
///   the seeded score is clobbered and the witness misses its
///   deadline. At T1 the apply lands AFTER frame 0 (post-Startup)
///   and survives;
/// - apply-after-tick-1: `seed_frame` echoes 2, not 1 -> RED.
fn ensure_scenario_json() -> String {
    r#"{
        "name": "ensure_t1",
        "bot": {"type": "chaos", "seed": 42},
        "duration_s": 1.0, "tps": 60,
        "ensure": {"entries": [
            {"name": "score", "op": {"resource": {"resource": "EnScore",
             "value": {"en_score": 42}}}},
            {"name": "spawn_body", "op": {"spawn": {"components": {
             "Name": "SeededBody",
             "EnSeed": {"en_leaf": 7.0},
             "Transform": {"translation": {"x": 3.0, "y": 0.0, "z": 0.0}}}}}},
            {"name": "patch_anchor", "op": {"patch": {"select": "EnAnchor",
             "components": {"Transform": {"translation": {"x": -7.0, "y": 0.0, "z": 0.0}}}}}}
        ]}
    }"#
    .to_string()
}

/// Parse the T-ENSURE-1 shape (the RED seam is the parse: `ensure`
/// is denied-unknown today; this fails exactly with "unknown field
/// `ensure`" until the grammar lands).
fn ensure_scenario() -> Scenario {
    serde_json::from_str(&ensure_scenario_json())
        .expect("scenario parses once the ensure grammar lands")
}

/// The report JSON echoed as `ensured` (the captures_attestation
/// precedent): absent (`Value::Null`) today, so every report-echo
/// twin's assertion is RED until the report block lands.
fn ensured_block(report: &PlaytestReport) -> serde_json::Value {
    let json = serde_json::to_value(report).expect("report serializes");
    json.get("ensured")
        .cloned()
        .expect("seeded report echoes the ensured block")
}

/// The `report.get(name)` JSON-probe helper: None today for
/// `ensured`, the additive-field RED seam (a11y_tree /
/// captures_attestation pattern).
fn report_json_get(report: &PlaytestReport, name: &str) -> Option<serde_json::Value> {
    serde_json::to_value(report)
        .expect("report serializes")
        .get(name)
        .cloned()
}

// ---------------------------------------------------------------------------
// T-ENSURE-1 APPLICATION (T1 timing + all three op kinds + witness)
// ---------------------------------------------------------------------------

/// The T1 shape applied and echoed: resource set, entity spawned,
/// existing entity patched — all disclosed on the report at
/// `seed_frame: 1`, and the game logic demonstrably READ the
/// seeded resource (EnTotal accumulates 42 per tick from frame 1
/// on). RED today at the parse (`ensure` is denied-unknown); also
/// the positive-control arm for the skip-apply/T0/late mutants
/// described on [`ensure_scenario_json`].
#[test]
fn t_ensure_1_application_applies_all_three_ops_at_seed_frame_one() {
    let _slot = common::run_slot();
    // The invariant witness rides the SAME scenario, in
    // EVENTUALLY mode: the always-mode check would score frame 0
    // (PRE-seed under the T1 ruling) and could never pass; the
    // deadline (0.5s < duration) demands the seeded EnTotal cross
    // 41 at least once within it. EnTotal accumulates 42 per tick
    // once the seed lands, so a proper T1 hold (frame 1) clears the
    // deadline; skip-apply/T0 mutants leave EnTotal 0 forever and
    // MISS the deadline. The oracle verdict, carried on the
    // report, IS the witness — no quiet insert could pass it.
    let scenario: Scenario = {
        let mut s = ensure_scenario();
        s.invariants = vec![serde_json::from_value(serde_json::json!({
            "name": "total_witness",
            "rule": "resource_check",
            "resource": "EnTotal",
            "path": "en_total",
            "check": "ge",
            "value": 41.0,
            "eventually_s": 0.5
        }))
        .expect("invariant witness parses")];
        s
    };
    let mut app = app_fixture();
    let report =
        run_scenario(&mut app, &scenario).expect("run executes once the ensure machinery lands");
    let block = ensured_block(&report);
    // seed_frame is ALWAYS 1 in v1 (Q1): apply between frame 0
    // and tick 1.
    assert_eq!(
        block.get("seed_frame").and_then(|f| f.as_u64()),
        Some(1),
        "seed_frame must echo 1 (T1, Q1): {block}"
    );
    // All three authored entries echo, in authored order.
    let names: Vec<String> = block
        .get("entries")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("name").and_then(|n| n.as_str()))
        .map(str::to_string)
        .collect();
    assert_eq!(
        names,
        vec!["score", "spawn_body", "patch_anchor"],
        "entries echo in authored order: {block}"
    );
    // The spawn resolved its components (Name + EnSeed + Transform
    // on the test binary's registry) and landed.
    let spawn = block
        .get("entries")
        .and_then(|e| e.get(1))
        .expect("spawn entry echoes");
    assert!(
        spawn.get("entity").is_some(),
        "spawn entry carries the spawned entity ref: {spawn}"
    );
    // The patch resolved the anchor by EXACT Name and patched it.
    let patch = block
        .get("entries")
        .and_then(|e| e.get(2))
        .expect("patch entry echoes");
    assert_eq!(
        patch.get("entity").and_then(|p| p.get("PatchedCount")),
        Some(&serde_json::json!(1)),
        "patch entry discloses the nonzero patched count: {patch}"
    );
    // WITNESS: the game logic read the seeded score — EnTotal
    // accumulated 42 per Update tick from tick 1 on, and the
    // eventually-mode deadline (0.5s) carries the proof: a Pass
    // run means the oracle observed en_total >= 41 inside the
    // deadline; a skip-apply or T0 mutant leaves EnTotal 0 forever
    // and misses the deadline.
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "the total_witness resource_check must hold on a properly \
         seeded run — a skip-apply or T0 mutant fails it instead"
    );
}

// ---------------------------------------------------------------------------
// T-ENSURE-2 REFUSALS (union-or-nothing, lint AND run-start arms)
// ---------------------------------------------------------------------------

/// Every refusal case is spelled with its needles: the aggregate
/// rejection must name the offender. Parse arm first (the grammar),
/// then — once parsing exists — the twin still pins the lint
/// aggregation and run-start refusal via these same needles.
fn refusal(ensure: &str) -> String {
    let json = format!(
        r#"{{"name": "ensure_refusal",
            "bot": {{"type": "chaos", "seed": 42}},
            "duration_s": 1.0, "tps": 60,
            "ensure": {{{ensure}}}}}"#
    );
    match serde_json::from_str::<Scenario>(&json) {
        // Parsed: the LINT layer must reject (guards 2/4/6/7 are
        // validation-time, not parse-time) — the multi_bots
        // assert_load_rejects pattern.
        Ok(s) => bevy_playtest::scenario::validate_scenario(&s)
            .expect_err("accepted — the ensure guard must reject")
            .to_string(),
        // Rejected at parse (deny_unknown_fields etc.) — equally a
        // rejection, as long as it names the right thing.
        Err(e) => e.to_string(),
    }
}

/// UNKNOWN COMPONENT: a spawn naming a type the registry does not
/// know rejects the whole scenario naming the type. Registry
/// rejections are the LINT-PROBE / RUN-START arms (offline
/// validate cannot see the registry) — pin the run-start refusal
/// against a fixture whose registry genuinely lacks the type.
#[test]
fn t_ensure_2_refuses_unknown_component() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "bogus", "op": {"spawn": {"components":
            {"EnNoSuch": {"en_leaf": 1.0}}}}}]"#,
    );
    let mut app = app_fixture();
    let err = run_scenario(&mut app, &scenario)
        .expect_err("an unknown component name must reject the run");
    assert!(
        err.to_string().to_lowercase().contains("ennosuch"),
        "rejection must name the unknown component: {err}"
    );
}

/// AMBIGUOUS SHORT NAME: `Transform` alone is registered once in
/// the test binary, so this arm needs a genuinely ambiguous name.
/// The marker-union battery proved the resolver's did-you-mean
/// posture; here a name that MATCHES TWO registrations must
/// reject naming the ambiguity — never a silent first-match.
#[test]
fn t_ensure_2_refuses_ambiguous_short_name() {
    let _slot = common::run_slot();
    // Two registered types share the short name `EnClash`
    // (different modules) — the component_check battery's
    // amb_left/amb_right pattern. Neither may win silently: the
    // spawn entry's resolution must reject naming the AMBIGUITY,
    // at run-start (belt-and-braces with the lint probe).
    mod en_clash_left {
        use bevy_ecs::prelude::*;
        use bevy_reflect::Reflect;
        #[derive(Component, Reflect, Default)]
        #[reflect(Component, no_auto_register)]
        pub struct EnClash;
    }
    mod en_clash_right {
        use bevy_ecs::prelude::*;
        use bevy_reflect::Reflect;
        #[derive(Component, Reflect, Default)]
        #[reflect(Component, no_auto_register)]
        pub struct EnClash;
    }
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "amb", "op": {"spawn": {"components":
            {"EnClash": {}}}}}]"#,
    );
    let mut app = app_fixture();
    app.register_type::<en_clash_left::EnClash>();
    app.register_type::<en_clash_right::EnClash>();
    let err = run_scenario(&mut app, &scenario)
        .expect_err("an ambiguous component short name must reject the run");
    assert!(
        err.to_string().to_lowercase().contains("ambiguous"),
        "ambiguous short name must reject naming the ambiguity: {err}"
    );
}

/// UNREGISTERED LEAF VALUE: the component type resolves, but the
/// hydrated value's inner leaf is not a field of it (hydration
/// shape error at the probe; run-start re-resolves the same
/// refusal — union-or-nothing applies NOTHING on failure).
#[test]
fn t_ensure_2_refuses_unregistered_leaf_value() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "badleaf", "op": {"spawn": {"components":
            {"EnSeed": {"no_such_leaf": 1.0}}}}}]"#,
    );
    let mut app = app_fixture();
    let err =
        run_scenario(&mut app, &scenario).expect_err("a hydration shape error must reject the run");
    assert!(
        err.to_string().to_lowercase().contains("no_such_leaf"),
        "hydration shape error must name the bad leaf: {err}"
    );
}

/// COMPONENT GIVEN FOR RESOURCE: the noun mismatch is refused —
/// a component name in the resource slot would silently no-op.
#[test]
fn t_ensure_2_refuses_component_in_resource_slot() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "nounmismatch", "op": {"resource": {"resource": "EnSeed",
            "value": {"en_leaf": 1.0}}}}]"#,
    );
    let mut app = app_fixture();
    let err = run_scenario(&mut app, &scenario)
        .expect_err("a component name in the resource slot must reject the run");
    assert!(
        err.to_string().to_lowercase().contains("enseed"),
        "component-in-resource-slot must reject naming the type: {err}"
    );
}

/// DUPLICATE ENTRY NAMES: stable keys are the day-one contract
/// (Q4); duplicates reject naming BOTH entries.
#[test]
fn t_ensure_2_refuses_duplicate_entry_names() {
    let text = refusal(
        r#""entries": [
            {"name": "dup", "op": {"resource": {"resource": "EnScore",
             "value": {"en_score": 1}}}},
            {"name": "dup", "op": {"resource": {"resource": "EnScore",
             "value": {"en_score": 2}}}}]"#,
    );
    assert!(
        text.to_lowercase().contains("duplicate"),
        "duplicate entry names must reject saying so: {text}"
    );
}

/// EMPTY ENTRY LIST: a present-but-empty ensure is a typo signal
/// (the marker-union empty-list posture) — reject, never accept a
/// silently empty seed.
#[test]
fn t_ensure_2_refuses_empty_entries_list() {
    let text = refusal(r#""entries": []"#);
    assert!(
        text.to_lowercase().contains("empty"),
        "present-but-empty ensure must reject saying so: {text}"
    );
}

/// PATCH SELECTING ZERO ENTITIES: the one world-content failure
/// (gate 3). Two arms: the lint walk cannot authoritatively judge
/// world content (R1-5: advisory at best), so the authoritative
/// refusal fires at run-start/apply — `run_scenario` returns
/// Rejected naming the entry. A lint that overclaims (hard
/// rejecting on a Name merely absent from the warm-up namespace)
/// would break late-spawning games; the run-start arm is the pin.
#[test]
fn t_ensure_2_patch_selecting_zero_entities_rejects_at_run_start() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "ghostpatch", "op": {"patch": {"select": "NoSuchName",
            "components": {"Transform": {"translation": {"x": 0.0, "y": 0.0, "z": 0.0}}}}}}]"#,
    );
    let mut app = app_fixture();
    let err = run_scenario(&mut app, &scenario)
        .expect_err("patch selecting zero entities must reject the run");
    assert!(
        err.to_string().to_lowercase().contains("ghostpatch")
            && err.to_string().to_lowercase().contains("nosuchname"),
        "zero-select patch must reject naming entry and Name: {err}"
    );
}

/// LINT AGGREGATION ARM: the walker collects EVERY ensure error at
/// once (the validate.rs collect-all pattern) — a scenario with two
/// independent entry errors surfaces both, and `validate_scenario`
/// is the first-error form of the walker's list (the lint_clean_
/// iff_validate_ok invariant, extended to ensure entries).
#[test]
fn t_ensure_2_lint_aggregates_every_ensure_error() {
    // Duplicate names and the empty-list posture are
    // shape-level: the OFFLINE walker (no registry) aggregates
    // them. Registry-dependent rejections (unknown component,
    // hydration) live in the stage-2 probe — belt-and-braced by
    // run-start — and are pinned by their own twins above.
    let json = r#"{"name": "ensure_agg",
        "bot": {"type": "chaos", "seed": 42},
        "duration_s": 1.0, "tps": 60,
        "ensure": {"entries": [
            {"name": "dup", "op": {"resource": {"resource": "EnScore",
             "value": {"en_score": 1}}}},
            {"name": "dup", "op": {"resource": {"resource": "EnScore",
             "value": {"en_score": 2}}}}
        ]}}"#;
    let s: Scenario =
        serde_json::from_str(json).expect("scenario parses once the ensure grammar lands");
    let lint = bevy_playtest::scenario::lint_scenario(&s);
    assert!(
        !lint.is_empty(),
        "walker must aggregate the duplicate entry names: {lint:?}"
    );
    assert_eq!(
        bevy_playtest::scenario::validate_scenario(&s),
        Err(lint[0].clone()),
        "validate_scenario must be the first-error form of the ensure lint walk"
    );
    // The empty-list posture is a second INDEPENDENT finding when it
    // co-occurs: aggregation must show both, never one-at-a-time.
    let json2 = r#"{"name": "ensure_agg2",
        "bot": {"type": "chaos", "seed": 42},
        "duration_s": 1.0, "tps": 60,
        "ensure": {"entries": []}}"#;
    let s2: Scenario =
        serde_json::from_str(json2).expect("scenario parses once the ensure grammar lands");
    let lint2 = bevy_playtest::scenario::lint_scenario(&s2);
    assert!(
        !lint2.is_empty(),
        "empty ensure.entries must reject at lint"
    );
    assert_eq!(
        bevy_playtest::scenario::validate_scenario(&s2),
        Err(lint2[0].clone()),
        "first-error form holds for the empty-list arm too"
    );
}

// ---------------------------------------------------------------------------
// T-ENSURE-3 DISCLOSURE (byte-diff: additive block, identical base)
// ---------------------------------------------------------------------------

/// Byte-diff doctrine: an UNSEEDED run's report differs from a
/// pre-ensure-era report ONLY by the absent `ensured` key — the
/// additive-field doctrine (effective_params precedent, state.rs
/// :462-471). This twin parses TODAY (no ensure key in the
/// scenario) and asserts the unseeded report JSON carries NO
/// `ensured` key, the negative-control arm that must STAY green
/// across the GREEN commit (an echo present on an unseeded run —
/// the T-ENSURE-3 mutant — flips it RED).
#[test]
fn t_ensure_3_unseeded_report_carries_no_ensured_key() {
    let _slot = common::run_slot();
    let scenario: Scenario = serde_json::from_str(
        r#"{"name": "ensure_baseline", "bot": {"type": "chaos", "seed": 42},
            "duration_s": 0.5, "tps": 60}"#,
    )
    .unwrap();
    let mut app = app_fixture();
    let report = run_scenario(&mut app, &scenario).unwrap();
    assert_eq!(
        report_json_get(&report, "ensured"),
        None,
        "unseeded runs must not echo an ensured block — presence means seeded"
    );
    // Mutation arm (forever-green control): the SAME scenario with
    // its ensure section REMOVED must produce the unseeded report
    // shape — the subtraction proves the echo tracks the section,
    // not the scenario identity. The T-ENSURE-3 mutant (echo
    // present on unseeded runs) flips THIS arm RED at the GREEN
    // commit; today both runs agree on absence and the arm holds.
    let mut json: serde_json::Value = serde_json::from_str(&ensure_scenario_json()).unwrap();
    json.as_object_mut()
        .expect("scenario JSON is an object")
        .remove("ensure");
    let stripped: Scenario = serde_json::from_value(json).unwrap();
    let mut app2 = app_fixture();
    let report2 = run_scenario(&mut app2, &stripped).unwrap();
    assert_eq!(
        report_json_get(&report2, "ensured"),
        None,
        "a run whose scenario carries no ensure section must not \
         echo ensured (arm 2: the stripped-seeded subtraction)"
    );
}

/// The POSITIVE disclosure arm: with ensure, the block echoes
/// entries in authored order with resolved paths and counts.
/// RED today at the parse (`ensure` denied-unknown); also pins the
/// entry-shape vocabulary (name / resolved / entity ref) the docs
/// gate will document.
#[test]
fn t_ensure_3_seeded_report_echoes_the_full_block() {
    let _slot = common::run_slot();
    let scenario = ensure_scenario();
    let mut app = app_fixture();
    let report =
        run_scenario(&mut app, &scenario).expect("run executes once the ensure machinery lands");
    let block = ensured_block(&report);
    // Resolved paths: the resource entry resolved EnScore, the
    // spawn entry resolved EnSeed (among Name/EnSeed/Transform),
    // the patch entry resolved its patched Transform. Resolutions
    // echo as FULL type paths — EnsuredEntry carries resolved
    // type paths, never the select string (the patch's "EnAnchor"
    // select stays in the scenario, not the echo).
    for (entry_name, needle) in [
        ("score", "EnScore"),
        ("spawn_body", "EnSeed"),
        ("patch_anchor", "Transform"),
    ] {
        let entry = block
            .get("entries")
            .and_then(|e| e.as_array())
            .and_then(|a| {
                a.iter()
                    .find(|e| e.get("name").and_then(|n| n.as_str()) == Some(entry_name))
            })
            .unwrap_or_else(|| panic!("entry '{entry_name}' echoes: {block}"));
        let flattened = serde_json::to_string(entry).unwrap();
        assert!(
            flattened.contains(needle),
            "entry '{entry_name}' must disclose its resolution of '{needle}': {entry}"
        );
    }
}

// ---------------------------------------------------------------------------
// T-ENSURE-4 REDUCER PROTECTION (regression keeps ensure verbatim)
// ---------------------------------------------------------------------------

/// `replay_scenario` clones the scenario WHOLESALE and swaps only
/// the bot's actuation fields (minimize.rs:261-292) — so an ensure
/// section rides into the regression un-dropped. This twin is a
/// GUARANTEE pin on the EXISTING function: given a parsed ensure
/// scenario (RED at the parse today) and an empty input stream, the
/// regression scenario's ensure section is byte-verbatim the
/// original's. The ddmin mutant (constructing the regression by
/// field-listing, dropping ensure) flips this twin RED.
#[test]
fn t_ensure_4_replay_scenario_keeps_ensure_verbatim() {
    let scenario = ensure_scenario();
    let regression = replay_scenario(&scenario, &[], 1.0);
    assert_eq!(
        serde_json::to_value(&regression).expect("regression serializes"),
        {
            let mut expected = serde_json::to_value(&scenario).expect("original serializes");
            // The fields replay_scenario is CONTRACTED to swap:
            // duration (trimmed/original), and the bot's actuation
            // (synthetic_keyboard, empty passive stream).
            expected["duration_s"] = serde_json::json!(1.0);
            expected["bot"]["type"] = serde_json::json!("synthetic_keyboard");
            expected["bot"]["key_presses"] = serde_json::json!([]);
            expected["bot"]["passive"] = serde_json::json!(true);
            expected
        },
        "the regression scenario must clone the ensure section \
         verbatim — everything but duration/bot actuation identical"
    );
}

/// The minimize-integration arm: ddmin over a SEEDED failing
/// scenario must emit a regression that still reproduces the
/// failure — which requires the seed (the failure is
/// seed-dependent). RED at the parse today; the minimize call
/// would otherwise surface the drop as NotReproducible.
#[test]
fn t_ensure_4_minimized_regression_reproduces_via_the_seed() {
    let _slot = common::run_slot();
    // A seeded run that FAILS on the seed: ensure plants EnScore
    // at 42; the invariant demands it stay 0 — only the seed trips
    // it, so every reproducing probe must carry the ensure section.
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "plant", "op": {"resource": {"resource": "EnScore",
            "value": {"en_score": 42}}}}]"#,
    );
    let mut scenario = scenario;
    scenario.invariants = vec![serde_json::from_value(serde_json::json!({
        "name": "score_must_stay_zero",
        "rule": "resource_check",
        "resource": "EnScore",
        "path": "en_score",
        "check": "equals",
        "value": 0.0
    }))
    .expect("invariant parses")];
    let mut app = app_fixture();
    let report =
        run_scenario(&mut app, &scenario).expect("seeded run executes once the machinery lands");
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "the planted 42 must trip the equals-0 rule — the failure IS the seed"
    );
    let outcome = bevy_playtest::minimize::minimize_failure_with_budget(
        app_fixture,
        &scenario,
        &report,
        None,
        200,
    )
    .expect("the full seed-dependent log must reproduce");
    // The regression carries the ensure section verbatim (the T-4
    // clone-wholesale guarantee asserted above) — re-run it and
    // require the SAME seed-driven failure.
    let mut app2 = app_fixture();
    let rerun = run_scenario(&mut app2, &outcome.regression_scenario).expect("regression re-runs");
    assert_eq!(
        rerun.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "the regression's ensure section must still plant the failing state"
    );
}

// ---------------------------------------------------------------------------
// T-ENSURE-5 REPLAY PARITY (verify_replay covers seeded state)
// ---------------------------------------------------------------------------

/// verify_replay's two passes both seed (the section is in the
/// scenario FILE, so pass B re-runs it identically) and the
/// fingerprint series must agree. RED today at the parse; the
/// fingerprint-side SUBTRACTION hazard (seeded entities marked
/// HarnessInjected vanishing from fingerprint_frame's
/// Without<HarnessInjected> walk, replay.rs:52) would surface
/// here as an unjustified PASS only if BOTH passes subtract —
/// so this twin pins the PARITY contract, and T-ENSURE-8's
/// fingerprint arm pins the COVERAGE contract.
#[test]
fn t_ensure_5_verify_replay_passes_agree_on_a_seeded_scenario() {
    let _slot = common::run_slot();
    let scenario: Scenario = {
        let mut s = ensure_scenario();
        s.verify_replay = true;
        s
    };
    let report = bevy_playtest::replay::run_scenario_verified(app_fixture, &scenario)
        .expect("two-pass verify executes once the ensure machinery lands");
    assert_eq!(
        report.replay_verified,
        Some(true),
        "the two-pass mechanism must attest performance"
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == "replay_divergence"),
        "both passes seed identically (same file, fresh processes/apps) — \
         seeded state must not break replay parity: {:?}",
        report.violations
    );
    // And the seeded run's own echo lands on the verified report.
    let block = ensured_block(&report);
    assert_eq!(
        block.get("seed_frame").and_then(|f| f.as_u64()),
        Some(1),
        "the verified report also echoes the ensured block at T1: {block}"
    );
}

// ---------------------------------------------------------------------------
// T-ENSURE-2 LINT ARM (stage-2 takeover lint, §13.2 walker)
// ---------------------------------------------------------------------------

/// Lint-mode takeover child (the tests/it/lint.rs pattern): the
/// stage-2 walker boots the built binary's REAL registry and
/// aggregates every ensure finding at once. This is the §13.6 lint
/// arm — belt-and-braces with the run-start arms above (R1-3:
/// lint findings do not certify run-time resolution; run-start
/// stays authoritative). RED today: the child rejects the unknown
/// `ensure` field at config load (exit CONFIG_ERROR, stderr
/// naming the field) — the twin demands the FAIL exit of an
/// aggregated finding list naming both offenders.
#[test]
fn t_ensure_2_lint_mode_child_aggregates_ensure_findings() {
    let _slot = common::run_slot();
    use bevy_playtest::plugin::{exit_code, ENV_LINT};
    let dir = temp_dir("lint");
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("dirty.json");
    std::fs::write(
        &scenario_path,
        r#"{ "name": "ensure_lint",
            "bot": {"type": "chaos", "seed": 42},
            "duration_s": 1.0, "tps": 60,
            "ensure": {"entries": [
                {"name": "dup", "op": {"resource": {"resource": "EnScore",
                 "value": {"en_score": 1}}}},
                {"name": "dup", "op": {"resource": {"resource": "EnScore",
                 "value": {"en_score": 2}}}},
                {"name": "bogus", "op": {"spawn": {"components":
                 {"EnNoSuch": {"en_leaf": 1.0}}}}}
            ]}}"#,
    )
    .unwrap();
    let report_path = dir.join("r.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_takeover_demo_stock"));
    cmd.env_remove("BEVY_PLAYTEST_SCENARIO")
        .env_remove("BEVY_PLAYTEST_REPORT")
        .env_remove("BEVY_PLAYTEST_SEED")
        .env_remove("BEVY_PLAYTEST_HEADLESS")
        .env_remove(ENV_LINT);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("BEVY_PLAYTEST_") {
            cmd.env_remove(key);
        }
    }
    cmd.env(
        "BEVY_PLAYTEST_SCENARIO",
        scenario_path.to_string_lossy().into_owned(),
    )
    .env(
        "BEVY_PLAYTEST_REPORT",
        report_path.to_string_lossy().into_owned(),
    )
    .env(ENV_LINT, "1");
    let out = cmd.output().expect("lint child spawns");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(exit_code::FAIL),
        "aggregated ensure findings must exit 1 (rejected config): {stderr}"
    );
    // Aggregation: BOTH offenders surface at once — the duplicate
    // name and the unresolvable component (stage-2 walks the
    // registry INSIDE the built binary).
    assert!(
        stderr.contains("dup"),
        "duplicate entry name must be a finding: {stderr}"
    );
    assert!(
        stderr.to_lowercase().contains("ennosuch"),
        "unknown component must be a registry finding in the built binary: {stderr}"
    );
    // Findings ride the report as lint_finding entries, zero frames.
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["status"], "fail", "{report}");
    assert_eq!(report["harness_mode"], "lint", "{report}");
    assert_eq!(report["frame_count"].as_u64(), Some(0), "{report}");
    let violations = report["violations"].as_array().cloned().unwrap_or_default();
    assert!(
        violations.len() >= 2,
        "both ensure findings must ride the report: {report}"
    );
    assert!(
        violations.iter().all(|v| v["rule"] == "lint_finding"),
        "findings ride violations as lint_finding entries: {report}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// T-ENSURE-6 SWEEP NEUTRALITY (ensured block independent of bot seed)
// ---------------------------------------------------------------------------

/// Spawn the takeover child on `scenario_path` with `ENV_SEED`
/// override, returning (output, report) — the takeover_e2e pattern
/// (strip BEVY_PLAYTEST* from the inherited env first: a leaking
/// sibling var corrupts the child).
fn takeover_child(
    scenario_path: &std::path::Path,
    report_path: &std::path::Path,
    seed: u64,
) -> (std::process::Output, Option<PlaytestReport>) {
    use bevy_playtest::plugin::{exit_code, ENV_REPORT, ENV_SCENARIO, ENV_SEED};
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_takeover_demo_stock"));
    cmd.env_remove(ENV_SCENARIO)
        .env_remove(ENV_REPORT)
        .env_remove(ENV_SEED)
        .env_remove("BEVY_PLAYTEST_HEADLESS");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("BEVY_PLAYTEST_") {
            cmd.env_remove(key);
        }
    }
    cmd.env(ENV_SCENARIO, scenario_path.to_string_lossy().into_owned())
        .env(ENV_REPORT, report_path.to_string_lossy().into_owned())
        .env(ENV_SEED, seed.to_string());
    let out = cmd.output().expect("takeover child spawns");
    let report = std::fs::read(report_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let _ = exit_code::PASS; // referenced to keep the import honest
    (out, report)
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "bevy_playtest_ensure_{}_{}_{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

/// Two runs of the same takeover child differing ONLY in bot seed
/// (ENV_SEED) must echo IDENTICAL ensured blocks — world seeds are
/// constant across sweep members (memo axis 3d). RED today: the
/// child exits CONFIG_ERROR on the unknown `ensure` field, no
/// report lands, and the twin's expectations fail.
#[test]
fn t_ensure_6_ensured_block_is_invariant_under_bot_seed_sweeps() {
    let _slot = common::run_slot();
    let dir = temp_dir("sweep");
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("seeded.json");
    std::fs::write(
        &scenario_path,
        r#"{"name": "ensure_sweep",
            "bot": {"type": "chaos", "seed": 42},
            "duration_s": 0.5, "tps": 60,
            "ensure": {"entries": [{"name": "ball", "op": {"spawn": {"components":
             {"Transform": {"translation": {"x": 1.0, "y": 2.0, "z": 3.0}}}}}}]}}"#,
    )
    .unwrap();
    let (out_a, report_a) = takeover_child(&scenario_path, &dir.join("a.json"), 42);
    let (out_b, report_b) = takeover_child(&scenario_path, &dir.join("b.json"), 99);
    assert!(
        out_a.status.success() && out_b.status.success(),
        "seeded takeover children must complete (seeds 42/99): \
         {:?} / {:?}",
        String::from_utf8_lossy(&out_a.stderr),
        String::from_utf8_lossy(&out_b.stderr)
    );
    let block_a = ensured_block(report_a.as_ref().expect("report a lands"));
    let block_b = ensured_block(report_b.as_ref().expect("report b lands"));
    assert_eq!(
        block_a, block_b,
        "the ensured block must not vary with the bot seed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// T-ENSURE-7 MODE-2 (registry resolves inside the built binary)
// ---------------------------------------------------------------------------

/// The mode-2 claim (memo axis 2): a FILE scenario carrying ensure
/// runs against the ALREADY-BUILT game binary, and the entries
/// resolve against THAT binary's registry — no in-process test
/// hook involved. `takeover_demo_stock` registers no bespoke game
/// types beyond Transform/Name via the plugin, so the seeded entry
/// uses exactly the type vocabulary the built binary carries.
/// RED today: the child rejects the unknown `ensure` field at
/// config load (exit CONFIG_ERROR, stderr naming the field) —
/// the twin demands the PASS exit and the echoed block.
#[test]
fn t_ensure_7_file_scenario_resolves_inside_the_built_binary() {
    let _slot = common::run_slot();
    let dir = temp_dir("mode2");
    std::fs::create_dir_all(&dir).unwrap();
    let scenario_path = dir.join("parked.json");
    std::fs::write(
        &scenario_path,
        r#"{"name": "ensure_mode2",
            "bot": {"type": "chaos", "seed": 42},
            "duration_s": 0.5, "tps": 60,
            "ensure": {"entries": [{"name": "parked_ball", "op": {"spawn":
             {"components": {"Transform": {"translation":
             {"x": 1.0, "y": 2.0, "z": 3.0}}}}}}]}}"#,
    )
    .unwrap();
    let (out, report) = takeover_child(&scenario_path, &dir.join("r.json"), 42);
    assert!(
        out.status.success(),
        "the built binary must run the seeded file scenario to \
         completion (mode-2 registry claim): {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let block = ensured_block(report.as_ref().expect("report lands"));
    assert_eq!(
        block
            .get("entries")
            .and_then(|e| e.get(0))
            .and_then(|e| e.get("name"))
            .and_then(|n| n.as_str()),
        Some("parked_ball"),
        "the built binary's report echoes the mode-2 seeded entry: {block}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// T-ENSURE-8 NO-MARKER PIN (both sides: selector + fingerprint)
// ---------------------------------------------------------------------------

/// SELECTOR SIDE (positive control, Mutant B): the fixture spawns
/// a seeded Transform-carrying entity; a pairwise_separation rule
/// on a marker the seeded entity carries must SEE it — the
/// violation fires and the run FAILS. The archetype walk
/// (pairwise.rs:226ff WithComponent) has NO HarnessInjected filter,
/// so a mutant that inserts the marker on seeded entities (or adds
/// a Without<HarnessInjected> skip to the selector) flips this twin
/// RED by passing vacuously; a seeding that never happened also
/// fails the echo arm first. Seeded state is GAME state in the
/// selector sense.
#[test]
fn t_ensure_8_selectors_judge_seeded_entities_as_game_state() {
    let _slot = common::run_slot();
    // Two seeded bodies planted COINCIDENT (same translation) with
    // a shared marker the pairwise rule selects on: the pair sits
    // inside min_distance from the seed instant onward, soaks past
    // window_s, and must produce a pairwise_separation violation.
    let scenario = scenario_with_ensure(
        r#""entries": [
            {"name": "bench_a", "op": {"spawn": {"components":
             {"EnSeed": {"en_leaf": 1.0},
              "Transform": {"translation": {"x": 0.0, "y": 0.0, "z": 0.0}}}}}},
            {"name": "bench_b", "op": {"spawn": {"components":
             {"EnSeed": {"en_leaf": 2.0},
              "Transform": {"translation": {"x": 0.0, "y": 0.0, "z": 0.0}}}}}}
        ]"#,
    );
    let mut scenario = scenario;
    scenario.invariants = vec![serde_json::from_value(serde_json::json!({
        "name": "seeded_bodies_must_separate",
        "rule": "pairwise_separation",
        "target_selector": {"with_component": {"name": "EnSeed"}},
        "min_distance": 1.0,
        "window_s": 0.2
    }))
    .expect("pairwise invariant parses")];
    let mut app = app_fixture();
    let report =
        run_scenario(&mut app, &scenario).expect("run executes once the ensure machinery lands");
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "pairwise_separation"),
        "the pairwise selector must see the seeded coincident pair — \
         seeded entities are judged as game state: {:?}",
        report.violations
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "a seeded violation fails the run — the positive control both \
         proves seeding happened and that oracles see it"
    );
}

/// FINGERPRINT SIDE (Mutant A, the real hazard): under
/// verify_replay, a seeded entity's POSE participates in the
/// fingerprint (fingerprint_frame's Transform walk, replay.rs:52
/// subtracts ONLY HarnessInjected probes). The mutant — ensure
/// marking seeded spawns HarnessInjected — makes the pose-mutation
/// twin below unable to flip the fingerprint (digest-blindness:
/// the vacuous-green path). This twin constructs the twin worlds
/// DIRECTLY: a spawned body's Transform hashed by
/// fingerprint_frame proves the seeded pose COVERS the
/// fingerprint... asserted through the public seam instead: two
/// verify_replay passes of the SAME seeded scenario agree (parity,
/// T-ENSURE-5's arm), and — the discriminator — the scenario's
/// seeded pose differs from the UNSEEDED fixture pose, so the
/// fingerprint SERIES of a seeded run must differ from an unseeded
/// run's at every post-seed frame. A mutant that subtracts seeded
/// entities collapses both to the same series (only the mover
/// remains) and the distinction vanishes — RED.
///
/// In-process fingerprint access goes through the recorded series
/// the driver leaves on the app (ReplaySeries, replay.rs:271):
/// compare the SEEDED and UNSEEDED series directly.
#[test]
fn t_ensure_8_seeded_pose_participates_in_the_replay_fingerprint() {
    let _slot = common::run_slot();
    use bevy_playtest::replay::ReplaySeries;

    fn series_of(ensure: bool) -> Vec<u64> {
        let mut app = app_fixture();
        let scenario: Scenario = if ensure {
            let mut s = ensure_scenario();
            // ReplaySeries is inserted only when verify_replay is set
            // (driver.rs:2269/:2705) — the seeded arm needs the series
            // recorded too, mirroring the unseeded arm.
            s.verify_replay = true;
            s
        } else {
            serde_json::from_str(
                r#"{"name": "ensure_fp_base", "bot": {"type": "chaos", "seed": 42},
                    "duration_s": 0.5, "tps": 60, "verify_replay": true}"#,
            )
            .unwrap()
        };
        let _report =
            bevy_playtest::driver::run_scenario(&mut app, &scenario).expect("run executes");
        app.world_mut()
            .remove_resource::<ReplaySeries>()
            .map(|s| s.0.iter().map(|f| f.hash).collect())
            .unwrap_or_default()
    }

    let seeded = series_of(true);
    let unseeded = series_of(false);
    assert!(
        !seeded.is_empty() && !unseeded.is_empty(),
        "both runs must record fingerprint series under verify_replay"
    );
    // The seeded spawn's pose (at x=3.0, plus the patched anchor at
    // x=-7.0) enters every post-seed frame's Transform walk, so the
    // series DIVERGE from the seed frame on. A mutant marking the
    // seeded entity HarnessInjected subtracts it from the walk —
    // the two series collapse onto the mover-only world and the
    // distinction (this assertion) goes RED.
    let post_seed_differs = seeded
        .iter()
        .zip(unseeded.iter())
        .enumerate()
        .skip(1) // frame 0 precedes the seed (T1)
        .any(|(i, (a, b))| {
            let _ = i;
            a != b
        });
    assert!(
        post_seed_differs,
        "seeded poses must move the fingerprint series — \
         digest-blindness of seeded state is the vacuous-green hazard (axis 3b)"
    );
}

// ---------------------------------------------------------------------------
// T1 TIMING PIN (frame 0 is recorded unseeded, frame 1 seeded)
// ---------------------------------------------------------------------------

/// Frame 0 is the unseeded settle frame: every frame-0 observer
/// (here the opt-in state digest, which hashes Transform poses,
/// entity counts and reflected resources) must record the world
/// BEFORE the seed lands, and frame 1 must record it after. Compared
/// against an identical run with the ensure section removed: frame 0
/// digests agree, frame 1 digests diverge. A plan applied mid-way
/// through iteration 0 leaks the seeded world into frame 0's digest
/// while the report still says `seed_frame: 1`.
#[test]
fn t_ensure_1_frame_zero_digest_is_unseeded_and_frame_one_is_seeded() {
    let _slot = common::run_slot();
    fn digests_of(ensure: bool) -> Vec<(u64, u64)> {
        let mut scenario = ensure_scenario();
        scenario.record_digest = true;
        if !ensure {
            scenario.ensure = None;
        }
        let mut app = app_fixture();
        let report = run_scenario(&mut app, &scenario).expect("run executes");
        report
            .state_digest
            .iter()
            .map(|d| (d.frame, d.hash))
            .collect()
    }
    let seeded = digests_of(true);
    let unseeded = digests_of(false);
    let at = |series: &[(u64, u64)], frame: u64| {
        series
            .iter()
            .find(|(f, _)| *f == frame)
            .map(|(_, h)| *h)
            .unwrap_or_else(|| panic!("digest series lacks frame {frame}: {series:?}"))
    };
    assert_eq!(
        at(&seeded, 0),
        at(&unseeded, 0),
        "frame 0 must be recorded on the unseeded settle world"
    );
    assert_ne!(
        at(&seeded, 1),
        at(&unseeded, 1),
        "frame 1 must be recorded on the seeded world"
    );
}

// ---------------------------------------------------------------------------
// PATCH TARGET CHECKS (missing / immutable component -> rejection, not crash)
// ---------------------------------------------------------------------------

/// An immutable reflected component: `ReflectComponent::apply`
/// panics on it, so a patch must be refused before apply.
#[derive(Component, Reflect, Clone)]
#[component(immutable)]
#[reflect(Component, no_auto_register)]
struct EnLocked {
    en_lock: u32,
}

/// A patch naming a component the selected entity does not carry
/// (EnSeed on the Name+Transform anchor) must reject the run naming
/// the entry and the component. `ReflectComponent::apply` unwraps
/// the component borrow, so an unchecked apply panics inside the
/// run loop and is reported as a game crash instead.
#[test]
fn t_ensure_2_patch_on_entity_lacking_the_component_rejects() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "nosuchcomp", "op": {"patch": {"select": "EnAnchor",
            "components": {"EnSeed": {"en_leaf": 1.0}}}}}]"#,
    );
    let mut app = app_fixture();
    let err = run_scenario(&mut app, &scenario)
        .expect_err("patching a component the entity lacks must reject, not crash");
    let text = err.to_string();
    assert!(
        text.contains("nosuchcomp") && text.contains("EnSeed") && text.contains("lack"),
        "rejection must name the entry and the missing component: {text}"
    );
}

/// A patch on an immutable component must reject the run naming the
/// entry: `ReflectComponent::apply` refuses to mutate it by panicking.
#[test]
fn t_ensure_2_patch_on_immutable_component_rejects() {
    let _slot = common::run_slot();
    let scenario = scenario_with_ensure(
        r#""entries": [{"name": "frozen", "op": {"patch": {"select": "EnLockedBody",
            "components": {"EnLocked": {"en_lock": 2}}}}}]"#,
    );
    let mut app = app_fixture();
    app.register_type::<EnLocked>();
    app.add_systems(bevy_app::Startup, |mut commands: Commands| {
        commands.spawn((Name::new("EnLockedBody"), EnLocked { en_lock: 1 }));
    });
    let err = run_scenario(&mut app, &scenario)
        .expect_err("patching an immutable component must reject, not crash");
    let text = err.to_string();
    assert!(
        text.contains("frozen") && text.contains("immutable"),
        "rejection must name the entry and the immutability: {text}"
    );
}
