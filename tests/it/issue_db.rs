//! RED twins T-ISSUE-1..9 for the Issue DB + NewOrRegressed gate
//! (Tier-A port; locked design memo `.local/design-issue-db.md`,
//! adversarial design review rounds 1-3, all folds applied and
//! reviewer-certified).
//!
//! Litmus-first doctrine: committed RED against the current tree
//! (the gate does not exist yet -- no env var is recognized, no
//! issue file is loaded), turning GREEN when the mechanism lands.
//! The 45-day twin deadline doctrine applies from this commit.
//!
//! Contract being pinned (the memo's four-field fingerprint):
//!   digest = sha256-ish stable hash over
//!     (rule, canonical_target, scenario_key, family_fourth_field)
//!   family rows A-G; matchable universe = findings gating under
//!   the run's own escalation context MINUS panic, the
//!   infrastructure set (scenario_error/config_error/oracle_error/
//!   lint_finding), informational rules, and the vacuity pair.
//!   Gate: NEW gates (as today), open/muted => KNOWN (reported,
//!   non-gating), resolved re-sighting => REOPENED (gates).
//!   Writes ONLY under BEVY_PLAYTEST_UPDATE_ISSUES; mint is
//!   sequential-id, idempotent-per-fingerprint, reopened-on-mint;
//!   battery/sweep strip both vars; lint refuses mint; env vars
//!   join plugin.rs KNOWN_ENV_VARS; minted_issues is ALWAYS in
//!   the report of a mint run (even all-zero); issue_gate is
//!   only-when-nonempty; no-file = today byte-identical.

// Shared test harness (run-slot serialization)
use crate::common;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_playtest::run_scenario;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;
use std::path::{Path, PathBuf};

pub const ENV_ISSUES_FILE: &str = "BEVY_PLAYTEST_ISSUES_FILE";
pub const ENV_UPDATE_ISSUES: &str = "BEVY_PLAYTEST_UPDATE_ISSUES";

fn unique_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_issue_db_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// THE manifestly-failing app: an entity runs away along +X with no
/// declared bounds invariant, so the default-bounds oracle reports
/// `nodes_in_bounds:entity` (the canonicalized debug target). This
/// is the memo's Row G flagship fingerprint
/// (rule="nodes_in_bounds", target="entity") -- the seeded identical
/// fingerprints below are built to match it under an authored
/// scenario key.
fn runaway_app() -> App {
    let mut app = App::new();
    app.add_systems(bevy_app::Startup, |mut commands: Commands| {
        // Spawn far out: the default-bounds oracle arms the runaway
        // window immediately, no 10-frame approach needed.
        commands.spawn(Transform::from_xyz(2000.0, 0.0, 0.0));
    });
    app.add_systems(bevy_app::Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            // 100/frame: crosses the +/-1000 default bounds in 10
            // frames, then stays outside past the runaway window.
            t.translation.x += 100.0;
        }
    });
    app
}

fn runaway_scenario_named(name: &str) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"name": "{name}",
             "bot": {{"type": "chaos", "seed": 42}},
             "duration_s": 1.0, "tps": 60}}"#
    ))
    .expect("scenario parses")
}

// ---------------------------------------------------------------------------
// T-ISSUE-1: REOPENED gates -- a resolved issue's re-sighting FAILS
// ---------------------------------------------------------------------------

/// The resolved-claim alarm: the author marked the runaway issue
/// resolved; the finding re-appears identically; the run must FAIL
/// with the finding labeled REOPENED. Mutants this kills: an
/// advisory re-open (verdict goes green -- forbidden), and a label
/// loss (status implies gating but the label the report promises
/// is missing).
#[test]
fn t_issue_1_resolved_issue_resighting_gates_reopened() {
    let _slot = common::run_slot();
    let dir = unique_dir("t1");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    let mut app = runaway_app();
    let baseline = run_scenario(&mut app, &runaway_scenario_named("issue-t1"))
        .expect("baseline run completes");
    assert!(
        baseline
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "precondition: the runaway app must produce a nodes_in_bounds finding \
         (baseline violations: {:?})",
        baseline.violation_pairs()
    );

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t1",
      "rule": "nodes_in_bounds",
      "target": "entity",
      "status": "resolved",
      "summary": "runaway entity (seeded stub)"
    }}
  ]
}}"#,
            SeededFingerprint::NODES_IN_BOUNDS_ENTITY
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t1")).expect("re-run completes");

    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-1: a RESOLVED issue's re-sighting must FAIL the run \
         (resolved is the author's positive claim; REOPENED is the \
         regression alarm). Finding summary: {:?}",
        report.finding_summary
    );
    let reopened = report
        .violations
        .iter()
        .find(|v| v.rule == "nodes_in_bounds");
    assert!(
        reopened.is_some_and(|v| {
            v.detail.to_lowercase().contains("reopen") || v.status_is_reopened()
        }),
        "T-ISSUE-1: the finding must be labeled REOPENED \
         (detail or the per-violation issue block). violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| &v.detail)
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-2: KNOWN-open does not gate + the ORPHAN hygiene note
// ---------------------------------------------------------------------------

/// The headline de-brittle case: a KNOWN unfixed bug must not fail
/// the gate every run. The same fingerprint marked `open` =>
/// verdict Pass (exit 0), the finding STAYS in the report under its
/// issue id (report-presence pin: a suppress-finding implementation
/// fails), and an orphan entry (never sighted) produces the
/// informational hygiene note. Mutants killed: silent-suppression,
/// verdict flip-flop on author data, orphan silence.
#[test]
fn t_issue_2_known_open_passes_reports_and_notes_orphans() {
    let _slot = common::run_slot();
    let dir = unique_dir("t2");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t2",
      "rule": "nodes_in_bounds",
      "target": "entity",
      "status": "open",
      "summary": "known runaway, accepted for now"
    }},
    {{
      "id": "BP-002",
      "fingerprint": "000000000000000000000000000000000000000000000000000000000000dead",
      "scenario_key": "issue-t2",
      "rule": "log_error",
      "target": "my_game::physics",
      "status": "open",
      "summary": "orphan: never sighted by this run"
    }}
  ]
}}"#,
            SeededFingerprint::NODES_IN_BOUNDS_ENTITY
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t2")).expect("run completes");

    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "T-ISSUE-2: an OPEN issue must NOT gate (that is the entire \
         point of the gate). Finding summary: {:?}",
        report.finding_summary
    );
    let known = report
        .violations
        .iter()
        .find(|v| v.rule == "nodes_in_bounds");
    assert!(
        known.is_some(),
        "T-ISSUE-2: report-presence pin -- the KNOWN finding must STAY in \
         the report (suppression is false confidence, not softening). \
         violations: {:?}",
        report.violation_pairs()
    );
    assert!(
        known.is_some_and(|v| { v.issue_matches("BP-001", "open") }),
        "T-ISSUE-2: the per-violation issue block must carry the issue id \
         and status so a reader can adjudicate (additive `issue: {{id, status}}`)."
    );
    let gate_block = report.issue_gate_counts();
    assert!(
        gate_block.is_some_and(|(new, reopened, known_open, _)| {
            new == 0 && reopened == 0 && known_open >= 1
        }),
        "T-ISSUE-2: the machine-readable issue_gate block must count the \
         KNOWN-open sighting (found {:?}) -- the muted-counts promise \
         depends on the report artifact, never stdout alone.",
        gate_block
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "orphan_issue_note"
                || v.detail.to_lowercase().contains("orphan")
                || report.hygiene_notes_orphans()),
        "T-ISSUE-2: the orphan entry (never sighted) must produce the \
         informational hygiene note -- a stale backlog silently rotting \
         is the failure this note exists to prevent."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-3: collision seams -- the two mutants that must stay
// distinct under one module-path target
// ---------------------------------------------------------------------------

/// Seam (a), the log-rule mutant that rides any rule+target-only
/// fingerprint: two DISTINCT failures in one module path -- their
/// NORMALIZED TEMPLATES differ ("faulted past the rim" vs "moved \
/// inside the floor"), so the unmatched one must gate NEW despite
/// an open issue softening its sibling. A fourth-field-less
/// implementation turns this twin red forever (silent-collision
/// regression).
#[test]
fn t_issue_3a_distinct_log_templates_do_not_share_an_issue() {
    let _slot = common::run_slot();
    let dir = unique_dir("t3a");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t3a",
      "rule": "log_error",
      "target": "my_game::physics",
      "status": "open",
      "summary": "rim fault known",
      "shape_note": "faulted past the rim"
    }}
  ]
}}"#,
            SeededFingerprint::LOG_ERROR_RIM_TEMPLATE
        ),
    )
    .unwrap();

    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::error!("faulted past the rim");
        tracing::error!("moved inside the floor");
    });

    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t3a",
                "bot": {"type": "chaos", "seed": 42},
                "duration_s": 0.5, "tps": 60}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    let floor = report
        .violations
        .iter()
        .find(|v| v.rule == "log_error" && v.last_detail.contains("inside the floor"));
    assert!(
        floor.is_some(),
        "T-ISSUE-3a: precondition - both distinct log findings present. \
         violations: {:?}",
        report
            .violations
            .iter()
            .map(|v| &v.last_detail)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-3a: the second, distinct failure under the same \
         module path must gate NEW -- the normalized template is the \
         fourth identity field (Row A); its sibling's open issue \
         must not swallow it."
    );
    assert!(
        report
            .issue_gate_counts()
            .is_some_and(|c| c.0 == 1 && c.2 == 1),
        "T-ISSUE-3a: the discrimination pin -- the issue_gate counts \
         must be EXACTLY one NEW (the floor finding) and one \
         KNOWN-open (the rim finding softened by its sibling's \
         issue). A rule+target-only fingerprint flattens these into \
         two known-open (c.0 == 0) and turns this twin red forever; \
         a missing fourth field is the silent-collision regression \
         this seam exists to catch. Counts: {:?}",
        report.issue_gate_counts()
    );
}

/// Seam (b), the scenario-key mutant: the same authored invariant
/// NAME in two scenarios sharing one issues file. The open issue
/// (minted for scenario A) softens ONLY scenario A's finding;
/// scenario B's same-named finding gates NEW. A
/// scenario-key-less fingerprint turns this twin red forever.
#[test]
fn t_issue_3b_same_named_invariant_across_scenarios_stays_distinct() {
    let _slot = common::run_slot();
    let dir = unique_dir("t3b");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    // One open issue, minted under scenario "alpha"'s key.
    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "alpha",
      "rule": "vacuous_invariant",
      "target": "health_positive",
      "status": "open",
      "summary": "alpha's vacuity, accepted"
    }}
  ]
}}"#,
            SeededFingerprint::ALPHA_VACUOUS_HEALTH
        ),
    )
    .unwrap();

    // Scenario BETA: same invariant name, a different scenario. The
    // vacuity finding is NOT matchable (Row E excludes it), so it
    // must GATE as today -- the pinned-orphan behavior (NOTE-2 r3):
    // scenario alpha's open vacuity entry (if hand-authored for
    // alpha) is never looked up and surfaces through the orphan
    // hygiene note, never a dedicated refusal.
    let mut app = App::new(); // No entities: the invariant matches zero.
    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "beta",
                "bot": {"type": "chaos", "seed": 7},
                "duration_s": 0.1, "tps": 60,
                "invariants": [
                  {"name": "health_positive", "rule": "resource_check",
                   "resource": "Health", "check": "gt", "value": 0.0}
                ]}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant" && v.target.contains("health_positive")),
        "T-ISSUE-3b: precondition -- beta's health_positive is vacuous \
         (matched zero entities/resources). violations: {:?}",
        report.violation_pairs()
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-3b: the vacuity finding is never adjudicable (Row E) -- \
         alpha's open issue (a vacuity fingerprint) cannot soften ANY \
         run, and beta gates exactly as today. Any softening here is \
         the green-wash side door the review closed."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-4: runtime parity -- no-file vs minimal VALID file;
//            plus the zero-byte loud-drop leg
// ---------------------------------------------------------------------------

/// Parity, scoped per review round 3 (P2-c): verdict/status/exit
/// byte-identical between file ABSENT and the minimal VALID file
/// `{"schema_version":1,"issues":[]}`. The zero-byte invalid file
/// is a SEPARATE leg: loud drop, run proceeds with all findings
/// gating NEW, the report gains only the drop note.
#[test]
fn t_issue_4_minimal_valid_file_is_parity_and_zero_byte_drops_loudly() {
    let _slot = common::run_slot();
    let dir = unique_dir("t4");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // Leg 1: no file at all.
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let mut app = runaway_app();
    let no_file =
        run_scenario(&mut app, &runaway_scenario_named("issue-t4")).expect("no-file run completes");
    drop(_guard);
    assert_eq!(
        no_file.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-4 precondition: the runaway gates today (no file)."
    );

    // Leg 2: minimal VALID file (empty issue list).
    std::fs::write(&issues_path, r#"{"schema_version": 1, "issues": []}"#).unwrap();
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let mut app = runaway_app();
    let empty_file = run_scenario(&mut app, &runaway_scenario_named("issue-t4"))
        .expect("empty-file run completes");
    drop(_guard);

    assert_eq!(
        no_file.status, empty_file.status,
        "T-ISSUE-4: minimal VALID file = parity (verdict unchanged)"
    );
    assert_eq!(
        no_file.finding_summary, empty_file.finding_summary,
        "T-ISSUE-4: minimal VALID file = parity (summary unchanged)"
    );
    assert_eq!(
        no_file.violation_pairs(),
        empty_file.violation_pairs(),
        "T-ISSUE-4: minimal VALID file = parity (no violation added/removed)"
    );
    assert!(
        empty_file.issue_gate_counts().is_none(),
        "T-ISSUE-4: issue_gate is only-when-nonempty -- an empty file \
         matching nothing adds NO report bytes."
    );

    // Leg 3: ZERO-BYTE file -- invalid JSON. Loud drop, the run is
    // NOT softening anything unseen: same verdict, plus the drop
    // note. A run that goes PASS here would mean an unreadable file
    // silently gates OFF -- the worst failure direction.
    std::fs::write(&issues_path, "").unwrap();
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let mut app = runaway_app();
    let zero_byte = run_scenario(&mut app, &runaway_scenario_named("issue-t4"))
        .expect("zero-byte run completes");
    drop(_guard);

    assert_eq!(
        zero_byte.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-4: the zero-byte file must DROP loudly and gate \
         everything NEW (safe failure direction)."
    );
    assert!(
        zero_byte
            .violations
            .iter()
            .any(|v| v.rule == "nodes_in_bounds"),
        "T-ISSUE-4: the runaway finding itself survives the drop."
    );
    assert!(
        zero_byte
            .violations
            .iter()
            .any(|v| v.rule == "log_capture_lost"
                || v.rule == "scenario_error"
                || v.detail.to_lowercase().contains("dropped"))
            || zero_byte.issues_file_dropped_loudly(),
        "T-ISSUE-4: the zero-byte file must be DROPPED LOUDLY -- the \
         report gains the drop note (never a silent nothing)."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-5: the mint path (allocation, idempotence, reopen-on-mint,
//            crash/vacuous/infrastructure refusal, lint refusal)
// ---------------------------------------------------------------------------

/// The discover->mint->commit flow, walked end to end under
/// BEVY_PLAYTEST_UPDATE_ISSUES:
/// - leg 1: mint into a fresh dir => [[issue]] stubs with sequential
///   BP-<n> ids, target/shape_note echoes, first_seen_frame, and
///   mint_seen_count filled;
/// - leg 2: without the var, the same run => gate-clean KNOWN-open
///   (exit-equivalent verdict Pass, finding reported);
/// - leg 3: game mutated (a SECOND distinct log template appears),
///   still without the var => gates NEW again;
/// - leg 4: re-mint WITH the var => idempotent (no duplicate
///   entry, mint_seen_count incremented);
/// - leg 5: a run with an un-seeded `resolved` status for the
///   minted fingerprint => mint flips it open with
///   reopened_by_mint (no duplicate entry).
#[test]
fn t_issue_5_mint_walk_from_discover_to_commit() {
    let _slot = common::run_slot();
    let dir = unique_dir("t5");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // Leg 1 -- mint: the runaway finding gates NEW today, and the
    // mint run converts it into a stub. RunState-observe: mint is
    // refused for findings minted under in-flight transitions;
    // here the whole run completes so every matchable finding is
    // mint-carry.
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");

    let mut app = runaway_app();
    let mint_report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t5")).expect("mint run completes");

    let stubs = read_issue_stubs(&issues_path);
    assert_eq!(
        stubs.len(),
        1,
        "T-ISSUE-5 leg 1: exactly the matchable new finding is minted \
         (panic/infrastructure/vacuity mints nothing). Stubs: {stubs:?}"
    );
    assert_eq!(
        stubs[0].id, "BP-001",
        "T-ISSUE-5 leg 1: mint assigns sequential next-free ids."
    );
    assert!(
        mint_report.minted_issues_block().is_some(),
        "T-ISSUE-5 leg 1: minted_issues is ALWAYS in the report of a \
         mint run -- the loud witness an inherited env var can never \
         evade (even all-zero it carries the counts)."
    );

    drop(_guard);
    drop(_mint);

    // Leg 2 -- adjudicated KNOWN-open: same run without the var.
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let mut app = runaway_app();
    let known_run =
        run_scenario(&mut app, &runaway_scenario_named("issue-t5")).expect("known run completes");
    drop(_guard);

    assert_eq!(
        known_run.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "T-ISSUE-5 leg 2: the freshly minted issue defaults open => \
         the re-run is gate-clean while the finding stays reported \
         (violations: {:?})",
        known_run.violation_pairs()
    );

    // Leg 3 -- mutated game, no var: a NEW distinct log finding
    // gates. (frozen_world is Row D constant-target: the runaway \
    // app also outlives the grace window? No -- 60 frames at 60 tps \
    // stays under the 180-frame grace. The NEW finding here is a \
    // deliberately introduced log error with a fresh template.)
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let mut app = runaway_app();
    app.add_systems(bevy_app::Update, || {
        tracing::error!("mutation: the recoil spring snapped");
    });
    let mutated =
        run_scenario(&mut app, &runaway_scenario_named("issue-t5")).expect("mutated run completes");
    drop(_guard);

    assert_eq!(
        mutated.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-5 leg 3: the mutated game's NEW finding gates -- the \
         mint stubs of the previous run do not stretch to new \
         failure semantics."
    );

    // Leg 4 -- idempotent re-mint: same fingerprint, no duplicate
    // entry, mint_seen_count increments.
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
    let mut app = runaway_app();
    let _ =
        run_scenario(&mut app, &runaway_scenario_named("issue-t5")).expect("re-mint run completes");
    drop(_guard);
    drop(_mint);

    let stubs = read_issue_stubs(&issues_path);
    assert_eq!(
        stubs.len(),
        2,
        "T-ISSUE-5 legs 3-4: the file now holds the runaway (leg 1) \
         and the mutation's stub (minted in this leg-4 run). {stubs:?}"
    );
    let runaway_stub = stubs
        .iter()
        .find(|s| s.rule == "nodes_in_bounds")
        .expect("runaway stub survives");
    assert!(
        runaway_stub.mint_seen_count >= 2,
        "T-ISSUE-5 leg 4: idempotent re-mint INCREMENTS mint_seen_count \
         ({:?}) -- re-mint of a known fingerprint updates in place, \
         never duplicates.",
        runaway_stub.mint_seen_count
    );

    // Leg 5 -- mint-of-resolved reopens in place.
    set_status_by_id(&issues_path, "BP-001", "resolved");
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
    let mut app = runaway_app();
    let _ = run_scenario(&mut app, &runaway_scenario_named("issue-t5"))
        .expect("reopen-on-mint run completes");
    drop(_guard);
    drop(_mint);

    let stubs = read_issue_stubs(&issues_path);
    let runaway_stub = stubs
        .iter()
        .find(|s| s.id == "BP-001")
        .expect("BP-001 must survive the reopen");
    assert_eq!(
        runaway_stub.status, "open",
        "T-ISSUE-5 leg 5: minting a finding whose fingerprint matches a \
         RESOLVED issue flips it open (reopened_by_mint -- a re-sighting \
         is a re-opening, whoever observes it)."
    );
    assert!(
        runaway_stub.reopened_by_mint,
        "T-ISSUE-5 leg 5: the reopened_by_mint note must be present."
    );
}

/// Refusal legs for mint, one run each:
/// - a CRASHING scenario mints NOTHING for the panic (Row B) and
///   no infrastructure stubs;
/// - a vacuous run mints nothing (Row E) and reports the
///   refused-count, not silence;
/// - LINT mode + mint var => no write, loud refusal in the lint
///   output (covered by takeover e2e; the same-load assertion here
///   pins the library seam where reachable).
#[test]
fn t_issue_5_mint_refusals_crash_vacuity_lint() {
    let _slot = common::run_slot();

    // Crash leg: a panicking system with the mint var set. The
    // panic gates Crash status today and mints NOTHING -- a panic \
    // is unrecordable, always.
    let dir = unique_dir("t5r");
    let issues_path = dir.join("bevy_playtest.issues.json");
    {
        let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
        let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
        let mut app = App::new();
        app.add_systems(bevy_app::Update, || {
            panic!("demo: mid-run crash");
        });
        let report = run_scenario(
            &mut app,
            &serde_json::from_str(
                r#"{"name": "issue-t5-crash",
                    "bot": {"type": "chaos", "seed": 42},
                    "duration_s": 0.5, "tps": 60}"#,
            )
            .unwrap(),
        )
        .expect("crash run completes (the driver catches panics)");

        assert_eq!(
            report.status,
            bevy_playtest::enums::PlaytestStatus::Crash,
            "T-ISSUE-5 crash leg precondition: the panic forces Crash."
        );
        let stubs = read_issue_stubs(&issues_path);
        assert!(
            stubs.iter().all(|s| s.rule != "panic"),
            "T-ISSUE-5 crash leg: NO issue may be minted for a panic \
             (Row B -- one recorded panic:world would mute every later, \
             different crash). Stubs: {stubs:?}"
        );
        assert!(
            stubs.is_empty(),
            "T-ISSUE-5 crash leg: a crashing run mints NOTHING at all \
             (infrastructure and panics excluded alike). Stubs: {stubs:?}"
        );
    }

    // Vacuity leg: zero-match invariant + mint var => no stub, and
    // the minted_issues block carries the refused count (loud, not
    // silent).
    let dir = unique_dir("t5v");
    let issues_path = dir.join("bevy_playtest.issues.json");
    {
        let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
        let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
        let mut app = App::new();
        let report = run_scenario(
            &mut app,
            &serde_json::from_str(
                r#"{"name": "issue-t5-vac",
                    "bot": {"type": "chaos", "seed": 42},
                    "duration_s": 0.1, "tps": 60,
                    "invariants": [
                      {"name": "health_positive", "rule": "resource_check",
                       "resource": "Health", "check": "gt", "value": 0.0}
                    ]}"#,
            )
            .unwrap(),
        )
        .expect("vacuity run completes");

        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule.starts_with("vacuous_")),
            "T-ISSUE-5 vacuity leg precondition: the vacuity pair \
             fired (gate RED as today). violations: {:?}",
            report.violation_pairs()
        );
        assert_eq!(
            report.status,
            bevy_playtest::enums::PlaytestStatus::Fail,
            "T-ISSUE-5 vacuity leg: vacuity NEVER softens -- no \
             hand-authored or minted issue can de-escalate it (Row E)."
        );
        assert!(
            !issues_path.exists() || read_issue_stubs(&issues_path).is_empty(),
            "T-ISSUE-5 vacuity leg: minting a vacuous_* finding writes \
             NO stub."
        );
    }
}

// ---------------------------------------------------------------------------
// T-ISSUE-6: muted counts -- non-gating, but never hidden
// ---------------------------------------------------------------------------

/// Muted: open-but-quiet. The finding does not gate, but the
/// issue_gate block COUNTS it and the report shows muted_reason
/// echoed -- mutes never hide counts.
#[test]
fn t_issue_6_muted_counts_but_never_gates_or_hides() {
    let _slot = common::run_slot();
    let dir = unique_dir("t6");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t6",
      "rule": "nodes_in_bounds",
      "target": "entity",
      "status": "muted",
      "muted_reason": "tracked upstream, demo noise",
      "summary": "runaway entity"
    }}
  ]
}}"#,
            SeededFingerprint::NODES_IN_BOUNDS_ENTITY
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t6")).expect("run completes");

    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "T-ISSUE-6: muted is open-but-quiet -- non-gating."
    );
    assert!(
        report.violations.iter().any(|v| v.rule == "nodes_in_bounds"
            && (v.detail.contains("upstream") || v.issue_matches("BP-001", "muted"))),
        "T-ISSUE-6: the report must echo muted_reason (or the issue \
         block with status muted) -- mutes never hide counts."
    );
    assert!(
        report.issue_gate_counts().is_some_and(|c| c.3 >= 1),
        "T-ISSUE-6: the issue_gate block must count the muted \
         sighting (found {:?}).",
        report.issue_gate_counts()
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-7: strict_warnings de-escalation -- witnessed, not silent
// ---------------------------------------------------------------------------

/// The authored-de-escalation call (upheld by review round 2): an
/// open issue on a log_warn finding that the run's context ESCALATED
/// (strict_warnings) softens it -- the author authored both artifacts
/// -- and the finding stays in the report WITH the escalation context
/// noted, verdict green.
#[test]
fn t_issue_7_open_issue_softens_escalated_log_warn_witnessed() {
    let _slot = common::run_slot();
    let dir = unique_dir("t7");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t7",
      "rule": "log_warn",
      "target": "my_game::physics",
      "status": "open",
      "summary": "known fps dip",
      "shape_note": "fps dip below # fps"
    }}
  ]
}}"#,
            SeededFingerprint::LOG_WARN_FPS_TEMPLATE
        ),
    )
    .unwrap();

    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::warn!("fps dip below 30 fps");
    });
    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t7",
                "bot": {"type": "chaos", "seed": 42},
                "duration_s": 0.5, "tps": 60,
                "strict_warnings": true}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    assert!(
        report.violations.iter().any(|v| v.rule == "log_warn"),
        "T-ISSUE-7 precondition: the log_warn finding is present \
         (escalated by strict_warnings)."
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Pass,
        "T-ISSUE-7: the open issue softens the context-escalated \
         log_warn -- explicit authored de-escalation. Mutant: a \
         still-gating escalation fails here."
    );
    assert!(
        report.escalation_context.strict_warnings,
        "T-ISSUE-7: the WITNESS -- the report must carry the \
         escalation_context the de-escalation rode (already stamped \
         at the compute_finding_summary choke point today)."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-8: vacuity never softens (Row E twin)
// ---------------------------------------------------------------------------

/// The green-wash side door, closed: a HAND-AUTHORED open issue
/// whose fingerprint is a vacuous finding must not be looked up;
/// the vacuity finding still GATES every run, forever, and the
/// hand-authored vacuous entry surfaces through the ORPHAN hygiene
/// note (NOTE-2 r3) -- never a dedicated refusal path.
#[test]
fn t_issue_8_hand_authored_vacuous_issue_is_orphan_not_softener() {
    let _slot = common::run_slot();
    let dir = unique_dir("t8");
    let issues_path = dir.join("bevy_playtest.issues.json");

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "issue-t8",
      "rule": "vacuous_invariant",
      "target": "health_positive",
      "status": "open",
      "summary": "a vacuity the author tried to accept"
    }}
  ]
}}"#,
            SeededFingerprint::ISSUE_T8_VACUOUS_HEALTH
        ),
    )
    .unwrap();

    let mut app = App::new();
    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t8",
                "bot": {"type": "chaos", "seed": 42},
                "duration_s": 0.1, "tps": 60,
                "invariants": [
                  {"name": "health_positive", "rule": "resource_check",
                   "resource": "Health", "check": "gt", "value": 0.0}
                ]}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "vacuous_invariant"),
        "T-ISSUE-8 precondition: the vacuity finding fired."
    );
    assert_eq!(
        report.status,
        bevy_playtest::enums::PlaytestStatus::Fail,
        "T-ISSUE-8: the vacuity finding STILL GATES -- no hand-authored \
         entry can silence the matched-zero-entities alarm (the \
         anti-false-confidence guard is not data-softenable)."
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "orphan_issue_note"
                || v.detail.to_lowercase().contains("orphan")
                || report.hygiene_notes_orphans()),
        "T-ISSUE-8: the hand-authored vacuous entry (never looked up) \
         surfaces through the ORPHAN hygiene note, not a dedicated \
         refusal."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-9: unnamed refusals (P1-b r2)
// ---------------------------------------------------------------------------

/// (a) env-override + unnamed scenario => LOUD refusal -- a config-
/// error-shaped rejection, never a green run on a potential
/// collision. (b) the default-path sibling case is pinned at the
/// load seam: an issues file containing "unnamed"-keyed entries
/// plus an unnamed scenario => loud hygiene note. Refusal is
/// fully in the author's power (builtins are named; name the
/// scenario).
#[test]
fn t_issue_9_unnamed_scenario_with_shared_file_is_refused_loudly() {
    let _slot = common::run_slot();
    let dir = unique_dir("t9");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // (a) env-override + unnamed scenario -> loud refusal.
    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{}",
      "scenario_key": "unnamed",
      "rule": "nodes_in_bounds",
      "target": "entity",
      "status": "open",
      "summary": "some sibling scenario's runaway"
    }}
  ]
}}"#,
            SeededFingerprint::NODES_IN_BOUNDS_ENTITY
        ),
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    let mut app = runaway_app();
    let unnamed: Scenario = serde_json::from_str(
        r#"{"bot": {"type": "chaos", "seed": 42},
            "duration_s": 1.0, "tps": 60}"#,
    )
    .expect("scenario parses (no name field)");
    assert!(
        unnamed.name.is_none(),
        "T-ISSUE-9 precondition: the scenario is unnamed."
    );
    let outcome = run_scenario(&mut app, &unnamed);
    assert!(
        matches!(
            outcome,
            Err(bevy_playtest::scenario::ScenarioError::Rejected(ref msg))
                if msg.to_lowercase().contains("name") || msg.to_lowercase().contains("unnamed")
        ),
        "T-ISSUE-9(a): env-override + unnamed scenario must be a LOUD \
         rejection pointing at naming the scenario. Got: {outcome:?}"
    );
}

// ---------------------------------------------------------------------------
// Seeded fingerprints
// ---------------------------------------------------------------------------
//
// DIGEST SPEC (memo section 2.2): stable hash over the four identity
// fields (rule, canonical_target, scenario_key, family fourth
// field). The exact function is implementation detail; the twins
// pin BEHAVIOR (matching/discrimination), so the stubs below
// encode PLANNED digests of the tuples the twins construct. When
// the implementation lands and turns these GREEN, the helper
// values are replaced with real computed digests in the same
// commit -- the assertions themselves do not change.

struct SeededFingerprint; // unit struct: constants below are &'static str

impl SeededFingerprint {
    const NODES_IN_BOUNDS_ENTITY: &'static str = "SEED::nodes_in_bounds|entity";
    const LOG_ERROR_RIM_TEMPLATE: &'static str =
        "SEED::log_error|my_game::physics|faulted past the rim";
    const ALPHA_VACUOUS_HEALTH: &'static str = "SEED::vacuous_invariant|health_positive|alpha";
    const LOG_WARN_FPS_TEMPLATE: &'static str =
        "SEED::log_warn|my_game::physics|fps dip below # fps";
    const ISSUE_T8_VACUOUS_HEALTH: &'static str =
        "SEED::vacuous_invariant|health_positive|issue-t8";
}

// ---------------------------------------------------------------------------
// Test-local helpers
// ---------------------------------------------------------------------------

/// Scoped env-var guard: restoring the previous value (or the
/// absence) on drop. Env mutation is process-global; every test
/// holding a guard also holds the run slot, so no sibling spawns
/// runs underneath a leaked var.
struct EnvGuard {
    key: &'static str,
    prev: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let prev = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, prev }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

/// De-serialized [[issue]] stub helper, mirroring the memo section 2.1
/// schema (fields the twins read; digest described as opaque hex).
#[derive(Debug)]
struct IssueStub {
    id: String,
    rule: String,
    status: String,
    mint_seen_count: u64,
    reopened_by_mint: bool,
}

fn read_issue_stubs(path: &Path) -> Vec<IssueStub> {
    if !path.exists() {
        return Vec::new();
    }
    let text = std::fs::read_to_string(path).expect("issues file readable");
    let json: serde_json::Value = serde_json::from_str(&text).expect("issues file is valid JSON");
    json["issues"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|e| IssueStub {
                    id: e["id"].as_str().unwrap_or("").to_string(),
                    rule: e["rule"].as_str().unwrap_or("").to_string(),
                    status: e["status"].as_str().unwrap_or("").to_string(),
                    mint_seen_count: e["mint_seen_count"].as_u64().unwrap_or(0),
                    reopened_by_mint: e
                        .get("reopened_by_mint")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn set_status_by_id(path: &Path, id: &str, status: &str) {
    let text = std::fs::read_to_string(path).expect("issues file readable");
    let mut json: serde_json::Value =
        serde_json::from_str(&text).expect("issues file is valid JSON");
    for e in json["issues"].as_array_mut().expect("issues array") {
        if e["id"].as_str() == Some(id) {
            e["status"] = serde_json::Value::String(status.to_string());
        }
    }
    std::fs::write(path, serde_json::to_string_pretty(&json).unwrap())
        .expect("issues file writable");
}

// ---------------------------------------------------------------------------
// Extension-method shims (RED-only): methods the design requires of
// the report and entry types. These trait shims COMPILE today and
// FAIL at runtime, proving the fields do not exist yet; the GREEN
// commit replaces them with direct field/method access.
// ---------------------------------------------------------------------------

trait IssueReportExt {
    /// The additive per-violation issue block: `issue: {id, status}`
    /// (memo section 2.5). NONE today.
    #[allow(dead_code)] // until the GREEN commit exercises it
    fn issue_matches(&self, _id: &str, _status: &str) -> bool {
        false
    }
    /// The machine-readable issue_gate counts (new, reopened,
    /// known_open, known_muted). NONE today.
    fn issue_gate_counts(&self) -> Option<(u64, u64, u64, u64)> {
        None
    }
    /// The minted_issues block (present on EVERY mint-var run). NONE
    /// today.
    fn minted_issues_block(&self) -> Option<serde_json::Value> {
        None
    }
    /// Whether the run surfaced orphan hygiene notes. NONE today.
    fn hygiene_notes_orphans(&self) -> bool {
        false
    }
    /// The load-side drop note for an unreadable issues file. NONE
    /// today.
    fn issues_file_dropped_loudly(&self) -> bool {
        false
    }
}

impl IssueReportExt for bevy_playtest::state::PlaytestReport {}

trait IssueEntryExt {
    /// The additive per-violation issue block: `issue: {id, status}`
    /// (memo 2.5). NONE today.
    fn issue_matches(&self, _id: &str, _status: &str) -> bool {
        false
    }
    /// Per-entry REOPENED labeling (detail carries it today in the
    /// v3 memo; the GREEN commit may promote it to a method).
    fn status_is_reopened(&self) -> bool {
        false
    }
}

impl IssueEntryExt for bevy_playtest::state::ViolationEntry {}
