//! Twins for the runaway bounds oracle's declared-bounds widening
//! (`src/oracles.rs` / `src/driver.rs`).
//!
//! The runaway oracle is authoring-gated: a run that declares NO
//! `nodes_in_bounds` invariant gets the byte-identical ±1000 default
//! gate, while a run that DECLARES bounds widens the gate per axis to
//! the union of the default and every declared box — so an entity
//! traveling legitimately inside a declared world is never flagged,
//! while a genuine leak beyond even the declared box still is.
//!
//! Distinguish the two `nodes_in_bounds` producers when reading a
//! report: the STRICT `invariant_eval` check (per declared invariant,
//! target = the invariant's name, box printed as `[lo,hi]x[lo,hi]...`)
//! and the RUNAWAY oracle (target = the entity's debug id, detail
//! carrying the frozen "out of bounds and still moving away after N
//! frames" fingerprint). These twins judge the runaway shape ONLY via
//! [`is_runaway_finding`].

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_playtest::report::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;

/// The dogfood-seen declared box: a 240x88-tile outdoor plane whose
/// walkable x-range reaches 3800 while every other axis sits inside
/// the default. Mirrors the measured evidence shape exactly.
const DECLARED_WIDE_SCENARIO: &str = r#"{
    "name": "declared-bounds",
    "bot": { "type": "explorer", "seed": 42 },
    "duration_s": 3.0,
    "tps": 60,
    "invariants": [
        {
            "name": "plane-bounds",
            "rule": "nodes_in_bounds",
            "min_x": -500.0,
            "max_x": 3800.0,
            "min_y": -1000.0,
            "max_y": 1000.0,
            "min_z": -1000.0,
            "max_z": 1000.0
        }
    ]
}"#;

/// The runaway oracle's finding: the frozen message shape consumed
/// downstream by seeds/fingerprints (the sweep canonicalizes its
/// target). The strict invariant_eval finding prints
/// a declared box instead; it is a DIFFERENT producer of the same rule
/// name and must not be confused with a runaway.
fn is_runaway_finding(v: &bevy_playtest::report::ViolationEntry) -> bool {
    v.rule == "nodes_in_bounds" && v.detail.contains("still moving away")
}

fn runaway_findings(report: &bevy_playtest::report::PlaytestReport) -> Vec<String> {
    report
        .diagnostics
        .iter()
        .filter(|v| is_runaway_finding(v))
        .map(|v| v.detail.clone())
        .collect()
}

// The run-slot mutex is NOT reentrant, so each run_scenario call
// acquires and releases it on its own (never nested).

/// One serialized `run_scenario` call: acquires the slot, runs,
/// releases.
fn run(app: &mut App, scenario: &Scenario) -> bevy_playtest::report::PlaytestReport {
    let _slot = common::run_slot();
    bevy_playtest::run_scenario(app, scenario).expect("run completes")
}

/// Axis a patrol walker moves along.
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn set(self, t: &mut Transform, v: f32) {
        match self {
            Axis::X => t.translation.x = v,
            Axis::Y => t.translation.y = v,
            Axis::Z => t.translation.z = v,
        }
    }
}

/// A walker with the runaway SHAPE minus any illegitimate distance:
/// it climbs outward from near the default border at 30/frame for
/// CLIMB_FRAMES (well past RUNAWAY_SECONDS = 0.5s = 30 frames at 60
/// TPS), reaching `CLIMB_FRAMES * 30` on its axis — then patrols
/// forever inside [PATROL_LO, PATROL_HI] so the world never freezes
/// (frozen_world must stay silent: these twins judge bounds only).
const CLIMB_FRAMES: u32 = 60;
const CLIMB_START: f32 = 600.0;
const PATROL_LO: f32 = 2030.0;

fn patrol_app(axis: Axis) -> App {
    patrol_app_signed(axis, 1.0)
}

/// Signed patrol: `sign = -1.0` mirrors the walker onto the NEGATIVE
/// half-axis (start -CLIMB_START, climbing outward to -CLIMB_FRAMES*30,
/// patrolling inside [-PATROL_LO-480, -PATROL_LO]) — the identical
/// shape walking the other direction, for min-bound probes.
fn patrol_app_signed(axis: Axis, sign: f32) -> App {
    let mut app = App::new();
    app.add_systems(
        bevy_app::Update,
        move |mut q: Query<&mut Transform>, mut step: Local<u32>| {
            *step += 1;
            for mut t in q.iter_mut() {
                if *step <= CLIMB_FRAMES {
                    axis.set(&mut t, sign * (CLIMB_START + 30.0 * *step as f32));
                } else {
                    // Triangle patrol: distance alternates, so the
                    // outward streak never reaches the 30-frame
                    // threshold again (12 < 30 at ±20/frame).
                    let phase = (*step - CLIMB_FRAMES) % 26;
                    let tri = phase.min(25 - phase);
                    axis.set(&mut t, sign * (PATROL_LO + 20.0 * tri as f32));
                }
            }
        },
    );
    // All walkers sit at the patrol axis' position with the other two
    // coordinates at 0, well inside every gate.
    let t = match axis {
        Axis::X => Transform::from_xyz(sign * CLIMB_START, 0.0, 0.0),
        Axis::Y => Transform::from_xyz(0.0, sign * CLIMB_START, 0.0),
        Axis::Z => Transform::from_xyz(0.0, 0.0, sign * CLIMB_START),
    };
    app.world_mut().spawn(t);
    app
}

#[test]
fn red_declared_box_traveler_never_fires() {
    // THE DEFECT WITNESS: a hero crossing a declared 4300-wide plane
    // (dogfood shape) travels beyond +1000 on x while INSIDE the
    // declared box, outward-moving for 60 frames straight — far past
    // RUNAWAY_SECONDS. Today the hardcoded default gate fires a
    // GATING false positive; the twin demands a clean Pass.
    let scenario: Scenario = serde_json::from_str(DECLARED_WIDE_SCENARIO).expect("scenario parses");
    let mut app = patrol_app(Axis::X);

    let report = run(&mut app, &scenario);
    crate::golden::check(
        "bounds_oracle_twins__red_declared_box_traveler_never_fires",
        &report,
    );
    let runaways = runaway_findings(&report);
    assert!(
        runaways.is_empty(),
        "walker inside the declared box (peaks x~2400 < 3800) must never be \
         a runaway finding; got {runaways:?} (full: {:?})",
        report.violations
    );
    // And the run as a whole passes: this is the strictly-loosening
    // contract — a previously-failing declared-world run now passes.
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "declared-box walker must produce a passing run; violations: {:?}",
        report.violations
    );
}

#[test]
fn byte_compat_undeclared_still_fires() {
    // SAME walker, NO declared bounds: the default ±1000 gate holds
    // byte-identically and the runaway still fires (the widening is
    // authoring-gated, never free).
    let scenario: Scenario = serde_json::from_str(
        r#"{
            "name": "no-bounds",
            "bot": { "type": "explorer", "seed": 42 },
            "duration_s": 3.0,
            "tps": 60,
            "invariants": []
        }"#,
    )
    .expect("scenario parses");
    let mut app = patrol_app(Axis::X);

    let report = run(&mut app, &scenario);
    let runaways = runaway_findings(&report);
    assert!(
        !runaways.is_empty(),
        "undeclared walker beyond x=+1000 must still report the runaway \
         diagnostic; got {:?}",
        report.diagnostics
    );
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "undeclared world-scale heuristics are advisory diagnostics"
    );
    // Fingerprint shape: the message must keep its exact wording —
    // "out of bounds and still moving away after N frames".
    assert!(
        runaways[0].starts_with("entity "),
        "finding text must keep the frozen shape: {}",
        runaways[0]
    );
}

#[test]
fn leak_beyond_declared_box_still_fires() {
    // A leak that blows past BOTH the default and the declared box
    // (crosses x=3800 around frame ~107, still accelerating outward):
    // the leak-projectile rationale must survive the widening.
    let scenario: Scenario = serde_json::from_str(DECLARED_WIDE_SCENARIO).expect("scenario parses");
    let mut app = App::new();
    app.add_systems(bevy_app::Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 60.0;
        }
    });
    app.world_mut().spawn(Transform::from_xyz(0.0, 0.0, 0.0));

    let report = run(&mut app, &scenario);
    assert!(
        !runaway_findings(&report).is_empty(),
        "walker escaping the declared box (x > 3800, still moving) must \
         still fire; got {:?}",
        report.violations
    );
}

#[test]
fn union_of_two_boxes_widens_per_axis() {
    // Two invariants with different boxes: box-a caps y at 1500,
    // box-b caps y at 2500 AND z at 3000. The effective extents are
    // the per-axis UNION: y = max(1000, 1500, 2500) = 2500,
    // z = max(1000, 3000) = 3000, x stays at the 1000 default.
    //
    // Probe: a y-walker patrolling up to ~2400 sits OUTSIDE box-a
    // (strict check fires for box-a — expected and allowed, the strict
    // oracle's own contract) but INSIDE the union gate, so the runaway
    // must stay silent. Without the union (first invariant only, or
    // no widening at all) the runaway WOULD fire: this is the probe
    // just outside one box but inside the other.
    let scenario: Scenario = serde_json::from_str(
        r#"{
            "name": "union-bounds",
            "bot": { "type": "explorer", "seed": 42 },
            "duration_s": 3.0,
            "tps": 60,
            "invariants": [
                { "name": "box-a", "rule": "nodes_in_bounds",
                  "min_y": -1500.0, "max_y": 1500.0 },
                { "name": "box-b", "rule": "nodes_in_bounds",
                  "min_y": -2500.0, "max_y": 2500.0,
                  "min_z": -3000.0, "max_z": 3000.0 }
            ]
        }"#,
    )
    .expect("scenario parses");

    // Probe 1: y-axis — outside box-a (strict fires), inside the
    // union's y gate (runaway must not fire).
    let mut app = patrol_app(Axis::Y);
    let report = run(&mut app, &scenario);
    let runaways = runaway_findings(&report);
    assert!(
        runaways.is_empty(),
        "y-walker inside the union-widened y gate must not be a runaway; \
         got {runaways:?} (full: {:?})",
        report.violations
    );
    // The probe really was outside box-a: the strict oracle said so
    // (pins that this twin exercises the union, not a lucky box).
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds" && v.target == "box-a"),
        "y-probe must sit outside box-a so the union is genuinely \
         load-bearing; got {:?}",
        report.violations
    );

    // Probe 2: z-axis — declared ONLY by box-b: the union must widen
    // z even though box-a never mentions z (outside box-a's default
    // z: strict fires for box-a; runaway must not fire).
    let mut app = patrol_app(Axis::Z);
    let report = run(&mut app, &scenario);
    assert!(
        runaway_findings(&report).is_empty(),
        "z-walker inside the union-widened z gate must not be a runaway; \
         got {:?} (full: {:?})",
        runaway_findings(&report),
        report.violations
    );

    // Probe 3: the undeclared axis (x) stays at the default — a walker
    // crossing x=+1000 must STILL fire despite the y/z declarations.
    let mut app = patrol_app(Axis::X);
    let report = run(&mut app, &scenario);
    assert!(
        !runaway_findings(&report).is_empty(),
        "x-walker on the UNDECLARED x axis must still fire at the \
         default ±1000 gate; got {:?}",
        report.violations
    );
}

#[test]
fn partial_declaration_keeps_undeclared_axes_default() {
    // Only min_x/max_x are declared (widened to 3800): y and z stay
    // at the default ±1000. Probe both directions: the x-widening
    // works AND y remains the default gate (walker on y fires).
    let scenario: Scenario = serde_json::from_str(
        r#"{
            "name": "partial-bounds",
            "bot": { "type": "explorer", "seed": 42 },
            "duration_s": 3.0,
            "tps": 60,
            "invariants": [
                { "name": "x-only", "rule": "nodes_in_bounds",
                  "min_x": -500.0, "max_x": 3800.0 }
            ]
        }"#,
    )
    .expect("scenario parses");

    // Declared axis honored: x walker inside the widened gate passes
    // the WHOLE run clean (strict box covers it: 2400 < 3800).
    let mut app = patrol_app(Axis::X);
    let report = run(&mut app, &scenario);
    assert!(
        runaway_findings(&report).is_empty(),
        "x-walker inside the partially-declared x gate must not be a \
         runaway; got {:?} (full: {:?})",
        runaway_findings(&report),
        report.violations
    );

    // Undeclared axis unchanged: the SAME declared invariant does not
    // widen y — a y-walker patrolling past +1000 still fires (and the
    // strict x-only box fires too: y defaults to ±1000 in it).
    let mut app = patrol_app(Axis::Y);
    let report = run(&mut app, &scenario);
    assert!(
        !runaway_findings(&report).is_empty(),
        "y-walker on the UNDECLARED y axis must still fire at the \
         default gate; got {:?}",
        report.violations
    );
}

#[test]
fn t_union_fold_is_not_last_wins_3_boxes() {
    // Mutant killer: last-wins-clone folding. Three invariants
    // declare x boxes in DESCENDING width, widest FIRST:
    //   box-wide: max_x = 3800 (covers the whole climb),
    //   box-mid:  max_x = 2600,
    //   box-last: max_x = 1200 (narrowest, LAST in the list).
    // A union fold yields x-extent 3800; a last-wins fold yields 1200.
    // The probe: an x-walker patrolling up to ~2400 sits INSIDE the
    // union gate (2400 < 3800) but OUTSIDE the last-declared box
    // (2400 > 1200), outward-moving well past RUNAWAY_SECONDS.
    // Union: no runaway. Last-wins: the runaway fires (the streak
    // tracker sees |2400| > 1200 for 30 straight frames). The
    // 2-box union twin cannot distinguish these (its widest box is
    // also its last); this one can.
    // Hand-derived: CLIMB_START 600 + 30*60 = 2400 at the climb crest;
    // patrol triangle spans [2030, 2250] on |x| — all > 1200, all
    // < 3800. Strict invariants box-mid/box-last fire (allowed),
    // box-wide stays silent (2400 < 3800).
    let scenario: Scenario = serde_json::from_str(
        r#"{
            "name": "union-3-boxes",
            "bot": { "type": "explorer", "seed": 42 },
            "duration_s": 3.0,
            "tps": 60,
            "invariants": [
                { "name": "box-wide", "rule": "nodes_in_bounds",
                  "min_x": -3800.0, "max_x": 3800.0 },
                { "name": "box-mid", "rule": "nodes_in_bounds",
                  "min_x": -2600.0, "max_x": 2600.0 },
                { "name": "box-last", "rule": "nodes_in_bounds",
                  "min_x": -1200.0, "max_x": 1200.0 }
            ]
        }"#,
    )
    .expect("scenario parses");

    let mut app = patrol_app(Axis::X);
    let report = run(&mut app, &scenario);
    let runaways = runaway_findings(&report);
    assert!(
        runaways.is_empty(),
        "union fold must take the WIDEST box per axis even when it is \
         declared FIRST and a narrower box is declared LAST; a last-wins \
         fold would fire here (probe |x| > 1200 = last box's edge). \
         Got {runaways:?} (full: {:?})",
        report.violations
    );
    // Pin that the probe genuinely escaped the LAST-declared box: the
    // strict oracle fired for box-last (loads the mutant scenario, no
    // lucky ordering).
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds" && v.target == "box-last"),
        "the probe must sit outside the last-declared (narrowest) box \
         so a last-wins mutant would fire; got {:?}",
        report.violations
    );
}

#[test]
fn t_negative_direction_walker_in_declared_bounds() {
    // Mutant killer: ignored-min-star. A one-sided fold that reads
    // only declared maxima (starred-out `min_i.abs()` lines) drops
    // min_x = -3800 and keeps the x extent at the 1000 default.
    // The probe: min_x = -3800 is the ONLY x declaration (max_x
    // unset — the partial-declaration shape on the NEGATIVE side);
    // a mirrored walker heads to -2400, inside the declared box but
    // far past the -1000 default edge, outward-moving (away from the
    // origin) for the full 60-frame climb. Correct fold (min
    // honored): no runaway. Ignored-min: the streak tracker sees
    // |-2400| > 1000 and fires.
    // Hand-derived: crest -2400 (|.|=2400 > 1000, inside -3800),
    // patrol triangle spans [-2250, -2030] — same distances as the
    // positive walker, mirrored.
    let scenario: Scenario = serde_json::from_str(
        r#"{
            "name": "negative-bounds",
            "bot": { "type": "explorer", "seed": 42 },
            "duration_s": 3.0,
            "tps": 60,
            "invariants": [
                { "name": "west-edge", "rule": "nodes_in_bounds",
                  "min_x": -3800.0 }
            ]
        }"#,
    )
    .expect("scenario parses");

    let mut app = patrol_app_signed(Axis::X, -1.0);
    let report = run(&mut app, &scenario);
    let runaways = runaway_findings(&report);
    assert!(
        runaways.is_empty(),
        "a walker inside a DECLARED min bound (min_x=-3800, heading to \
         -2400) must not be a runaway; an ignored-min fold would fire \
         here. Got {runaways:?} (full: {:?})",
        report.violations
    );
    // The whole run passes: the declared box covers the entire walk
    // (min only, max defaults to +1000, never approached).
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "negative-direction walker inside the declared min bound must \
         produce a passing run; violations: {:?}",
        report.violations
    );
}
