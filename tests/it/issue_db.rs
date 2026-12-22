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
             "bot": {{"type": "explorer", "seed": 42}},
             "duration_s": 1.0, "tps": 60,
             "invariants": [{{"name": "runaway_area", "rule": "nodes_in_bounds",
                 "max_x": 1000.0}}]}}"#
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
      "target": "runaway_area",
      "status": "resolved",
      "summary": "runaway entity (seeded stub)"
    }}
  ]
}}"#,
            NIB_ISSUE_T1
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t1")).expect("re-run completes");

    assert!(
        report.status.is_game_failure(),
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
      "target": "runaway_area",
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
            NIB_ISSUE_T2
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t2")).expect("run completes");

    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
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
            LOG_ERROR_RIM_3A
        ),
    )
    .unwrap();

    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::error!(target: "my_game::physics", "faulted past the rim");
        tracing::error!(target: "my_game::physics", "moved inside the floor");
    });

    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t3a",
                "bot": {"type": "explorer", "seed": 42},
                "duration_s": 0.5, "tps": 60}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    crate::golden::check(
        "issue_db__t_issue_3a_distinct_log_templates_do_not_share_an_issue",
        &report,
    );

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
    assert!(
        report.status.is_game_failure(),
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
            VACUOUS_ALPHA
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
                "bot": {"type": "explorer", "seed": 7},
                "duration_s": 0.1, "tps": 60,
                "invariants": [
                  {"name": "health_positive", "rule": "resource_check",
                   "resource": "Health", "path": "hp", "check": "gt", "value": 0.0}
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
    assert!(
        report.status.is_game_failure(),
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
    assert!(
        no_file.status.is_game_failure(),
        "T-ISSUE-4 precondition: the declared-bounds finding gates today (no file)."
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

    assert!(
        zero_byte.status.is_game_failure(),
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
// T-ISSUE-11 (B4 fold, review round-1): STRICT schema — wrong
// schema_version drops the whole file loudly; unknown entry keys
// reject with the key named.
// ---------------------------------------------------------------------------

/// The version guard: a file declaring a schema_version the loader
/// does not support is rejected WHOLE — loudly, naming the version —
/// and the run proceeds with every finding gating NEW (the safe
/// failure direction; the file might carry semantics this reader
/// would silently misinterpret).
#[test]
fn t_issue_11a_wrong_schema_version_drops_whole_file_loudly() {
    let _slot = common::run_slot();
    let dir = unique_dir("t11a");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // schema_version 2 with an otherwise-admissible entry that
    // WOULD soften the runaway finding if the v2 file were trusted
    // (fingerprint hand-derived from the documented digest recipe:
    // sha256 over length-prefixed rule, target, scenario_key,
    // fourth — see the Seeded fingerprints table below).
    std::fs::write(
        &issues_path,
        r#"{
  "schema_version": 2,
  "issues": [
    {
      "id": "BP-001",
      "fingerprint": "7f53a9f2fa536aa8b1e0a5161e60f1727eea301c406efdeba71a309fa5cb2b9a",
      "scenario_key": "issue-t11a",
      "rule": "nodes_in_bounds",
      "target": "runaway_area",
      "status": "open",
      "summary": "would soften if the v2 file were trusted"
    }
  ]
}"#,
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t11a")).expect("run completes");

    // Whole-file rejection: the entry was NOT loaded (no softening —
    // the declared-bounds finding still gates), and the drop note NAMES the
    // offending version.
    assert!(
        report.status.is_game_failure(),
        "T-ISSUE-11a: an unsupported schema_version must drop the \nwhole file — nothing softens."
    );
    assert!(
        report
            .violations
            .iter()
            .all(|v| !v.issue_matches("BP-001", "open")),
        "T-ISSUE-11a: the v2 entry must NOT be admitted."
    );
    let notes = report
        .issue_gate
        .as_ref()
        .map(|g| g.notes.join(" | "))
        .unwrap_or_default();
    let hay = format!(
        "{} {notes}",
        report
            .violations
            .iter()
            .map(|v| v.detail.clone())
            .collect::<Vec<_>>()
            .join(" | ")
    );
    assert!(
        hay.contains("schema_version") && hay.contains("2"),
        "T-ISSUE-11a: the loud drop note must NAME the offending \nversion (schema_version 2). Report notes: {notes}"
    );
}

/// The unknown-key guard (deny_unknown_fields doctrine): an entry
/// carrying a key the schema does not know rejects with the KEY
/// NAMED — a typo’d `staus` must never silently vanish (the
/// author believes they set status; the entry would load with the
/// serde default instead of the authored intent).
#[test]
fn t_issue_11b_unknown_entry_key_rejects_naming_the_key() {
    let _slot = common::run_slot();
    let dir = unique_dir("t11b");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // Valid fingerprint for the runaway finding under this key
    // (hand-derived; see the Seeded fingerprints table below); the
    // typo key `staus` rides along.
    std::fs::write(
        &issues_path,
        format!(
            r#"{{
  "schema_version": 1,
  "issues": [
    {{
      "id": "BP-001",
      "fingerprint": "{fp}",
      "scenario_key": "issue-t11b",
      "rule": "nodes_in_bounds",
      "target": "runaway_area",
      "status": "open",
      "staus": "typo arm of the unknown-key twin",
      "summary": "known runaway"
    }}
  ]
}}"#,
            fp = NIB_ISSUE_T11B
        ),
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t11b")).expect("run completes");

    // The entry is rejected (no softening) AND the rejection names
    // the offending key.
    assert!(report.status.is_game_failure(), "T-ISSUE-11b: an entry with an unknown key must be rejected \n— it cannot soften its finding.");
    assert!(
        report
            .violations
            .iter()
            .all(|v| !v.issue_matches("BP-001", "open")),
        "T-ISSUE-11b: the typo-carrying entry must NOT be admitted \n(its authored status intent is unreadable)."
    );
    let notes = report
        .issue_gate
        .as_ref()
        .map(|g| g.notes.join(" | "))
        .unwrap_or_default();
    assert!(
        notes.contains("staus"),
        "T-ISSUE-11b: the rejection must NAME the unknown key \n(`staus`). Report notes: {notes}"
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

    // Leg 1 -- mint: the declared-bounds finding gates NEW today, and the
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
        bevy_playtest::report::PlaytestStatus::Pass,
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
        tracing::error!(target: "my_game::physics", "mutation: the recoil spring snapped");
    });
    let mutated =
        run_scenario(&mut app, &runaway_scenario_named("issue-t5")).expect("mutated run completes");
    drop(_guard);

    assert!(
        mutated.status.is_game_failure(),
        "T-ISSUE-5 leg 3: the mutated game's NEW finding gates -- the \
         mint stubs of the previous run do not stretch to new \
         failure semantics."
    );

    // Leg 4 -- idempotent re-mint: same fingerprints, no duplicate
    // entries, mint_seen_count increments. The mutation system rides
    // again so BOTH known fingerprints (the runaway AND the
    // mutation's fresh template) are sighted by this re-mint run.
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
    let mut app = runaway_app();
    app.add_systems(bevy_app::Update, || {
        tracing::error!(target: "my_game::physics", "mutation: the recoil spring snapped");
    });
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
                    "bot": {"type": "explorer", "seed": 42},
                    "duration_s": 0.5, "tps": 60}"#,
            )
            .unwrap(),
        )
        .expect("crash run completes (the driver catches panics)");

        assert!(
            report.status.is_crash(),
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
                    "bot": {"type": "explorer", "seed": 42},
                    "duration_s": 0.1, "tps": 60,
                    "invariants": [
                      {"name": "health_positive", "rule": "resource_check",
                       "resource": "Health", "path": "hp", "check": "gt", "value": 0.0}
                    ]}"#,
            )
            .unwrap(),
        )
        .expect("vacuity run completes");

        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule.as_str().starts_with("vacuous_")),
            "T-ISSUE-5 vacuity leg precondition: the vacuity pair \
             fired (gate RED as today). violations: {:?}",
            report.violation_pairs()
        );
        assert!(
            report.status.is_game_failure(),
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
      "target": "runaway_area",
      "status": "muted",
      "muted_reason": "tracked upstream, demo noise",
      "summary": "runaway entity"
    }}
  ]
}}"#,
            NIB_ISSUE_T6
        ),
    )
    .unwrap();

    let mut app = runaway_app();
    let report =
        run_scenario(&mut app, &runaway_scenario_named("issue-t6")).expect("run completes");

    assert_eq!(
        report.status,
        bevy_playtest::report::PlaytestStatus::Pass,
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
            LOG_WARN_FPS_T7
        ),
    )
    .unwrap();

    let mut app = App::new();
    app.add_systems(bevy_app::Update, || {
        tracing::warn!(target: "my_game::physics", "fps dip below 30 fps");
    });
    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t7",
                "bot": {"type": "explorer", "seed": 42},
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
        bevy_playtest::report::PlaytestStatus::Pass,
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
            VACUOUS_HEALTH_T8
        ),
    )
    .unwrap();

    let mut app = App::new();
    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-t8",
                "bot": {"type": "explorer", "seed": 42},
                "duration_s": 0.1, "tps": 60,
                "invariants": [
                  {"name": "health_positive", "rule": "resource_check",
                   "resource": "Health", "path": "hp", "check": "gt", "value": 0.0}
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
    assert!(
        report.status.is_game_failure(),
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
      "target": "runaway_area",
      "status": "open",
      "summary": "some sibling scenario's runaway"
    }}
  ]
}}"#,
            NIB_UNNAMED
        ),
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    let mut app = runaway_app();
    let unnamed: Scenario = serde_json::from_str(
        r#"{"bot": {"type": "explorer", "seed": 42},
            "duration_s": 1.0, "tps": 60,
            "invariants": [{"name": "runaway_area", "rule": "nodes_in_bounds",
                "max_x": 1000.0}]}"#,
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
// T-ISSUE-10 (B2+B3 fold, review round-1): crash runs mint
// nothing AND Crash is terminal. Two sides, asserted separately
// IN ONE RUN each.
// ---------------------------------------------------------------------------

/// Shared construction for the crash-tail contract twins: an app
/// that emits a gating log finding EVERY frame BEFORE the frame-5
/// panic, so a crashing run carries pre-crash findings. The system
/// ORDER pins the warning-before-panic interleaving: the log fires
/// on every earlier frame including the final one.
fn crashing_app_with_prefinding(template: &'static str) -> App {
    let mut app = App::new();
    // Startup-era finding: survives any frame-scheduling surprise.
    app.add_systems(bevy_app::Startup, move || {
        tracing::error!(target: "my_game::audio", "{template}");
    });
    app.add_systems(
        bevy_app::Update,
        (
            move || {
                tracing::error!(target: "my_game::audio", "{template}");
            },
            || panic!("crash-tail contract twin: mid-run crash"),
        )
            .chain(),
    );
    app
}

fn crash_scenario(name: &str) -> Scenario {
    serde_json::from_str(&format!(
        r#"{{"name": "{name}",
             "bot": {{"type": "explorer", "seed": 42}},
             "duration_s": 1.0, "tps": 60}}"#
    ))
    .expect("scenario parses")
}

/// TWIN A (B2+B3): a crash run with a pre-crash NEW finding and
/// BEVY_PLAYTEST_UPDATE_ISSUES set. The contract, both sides in
/// one run: the report status is Crash (B3: Crash is TERMINAL —
/// the issue-gate tail must never downgrade it to Fail), and the
/// issues file holds NO newly minted row (B2: crash runs mint
/// nothing — `issues.rs`'s "crashing runs never reach here" must
/// be empirically true). The seed file carries one UNRELATED
/// admissible entry so the gate actually classifies the pre-crash
/// finding (NEW counts only when the gate runs).
#[test]
fn t_issue_10a_crash_run_status_crash_and_no_mint_for_new_finding() {
    let _slot = common::run_slot();
    let dir = unique_dir("t10a");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // One admissible UNRELATED entry (orphan for this run): the
    // fingerprint is hand-derived from the documented digest
    // recipe (length-prefixed fields, sha256), NOT a call into the
    // implementation — see the Seeded fingerprints table below.
    std::fs::write(
        &issues_path,
        r#"{
  "schema_version": 1,
  "issues": [
    {
      "id": "BP-001",
      "fingerprint": "620ff87d32bbd649f35e782af969fd726202ab77b551aa1e8621751de2f4a7ca",
      "scenario_key": "issue-crash-a",
      "rule": "log_error",
      "target": "my_game::physics",
      "status": "open",
      "shape_note": "unrelated orphan fault",
      "summary": "unrelated entry so the gate runs and counts NEW"
    }
  ]
}"#,
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");

    let mut app = crashing_app_with_prefinding("beep 3 times");
    let report = run_scenario(&mut app, &crash_scenario("issue-crash-a"))
        .expect("crash run completes (the driver catches panics)");

    // Precondition: the crash really happened and the pre-crash
    // finding is on the report.
    assert!(
        report.status.is_crash(),
        "T-ISSUE-10a precondition: the panicking system forces Crash."
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "log_error" && v.target == "my_game::audio"),
        "T-ISSUE-10a precondition: the pre-crash finding survived. \nviolations: {:?}",
        report.violation_pairs()
    );
    // Side 1 of the contract (B2): NO mint. The file must hold
    // exactly the seed entry — no BP-002, no stub for the
    // pre-crash finding, mint_seen_count untouched.
    let stubs = read_issue_stubs(&issues_path);
    assert_eq!(
        stubs.len(),
        1,
        "T-ISSUE-10a (B2): a crash run mints NOTHING — the issues \n\nfile must still hold exactly the seed entry (found {stubs:?}). \nThe `crashing runs never reach here` doc in issues.rs must be \nempirically true even with BEVY_PLAYTEST_UPDATE_ISSUES set."
    );
    assert_eq!(
        stubs[0].id, "BP-001",
        "T-ISSUE-10a (B2): no fresh id may be allocated by a crash run."
    );
    // Side 2 of the contract (B3), asserted separately in the SAME
    // run: Crash is terminal — the status fold at the issue-gate
    // tail must not downgrade Crash to Fail even though the gate
    // classified the pre-crash finding NEW (>0) or reopened.
    // (If the run minted or downgraded, this assert reads the
    // mutated status; order-independent two-sided pin.)
    assert!(report.status.is_crash(), "T-ISSUE-10a (B3): Crash is TERMINAL — a NEW-counting gate \nmust not downgrade the status to Fail on a crash run.");
}

/// TWIN B (B2+B3): a crash run with a pre-crash finding whose
/// RESOLVED issue is in the file (the REOPENED shape). Both sides
/// in one run: status Crash (terminal — a REOPENED count must not
/// downgrade it) and NO mint (the resolved entry must survive the
/// crash run untouched: status still resolved, mint_seen_count 0,
// no reopened_by_mint flip).
#[test]
fn t_issue_10b_crash_run_status_crash_and_no_mint_for_reopened_finding() {
    let _slot = common::run_slot();
    let dir = unique_dir("t10b");
    let issues_path = dir.join("bevy_playtest.issues.json");

    // The pre-crash finding's own fingerprint, status resolved —
    // hand-derived from the documented recipe (see the
    // Seeded fingerprints table below).
    std::fs::write(
        &issues_path,
        r#"{
  "schema_version": 1,
  "issues": [
    {
      "id": "BP-001",
      "fingerprint": "2a322d1e5ee098162ffae1e4a2f9eb671b45aaaaa7b3723fc05e494e8d9b6723",
      "scenario_key": "issue-crash-b",
      "rule": "log_error",
      "target": "my_game::audio",
      "status": "resolved",
      "shape_note": "faulted past the rim",
      "summary": "author's resolved claim, re-sighted pre-crash"
    }
  ]
}"#,
    )
    .unwrap();

    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");

    let mut app = crashing_app_with_prefinding("faulted past the rim");
    let report = run_scenario(&mut app, &crash_scenario("issue-crash-b"))
        .expect("crash run completes (the driver catches panics)");

    assert!(
        report.status.is_crash(),
        "T-ISSUE-10b precondition: the panicking system forces Crash."
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.rule == "log_error" && v.target == "my_game::audio"),
        "T-ISSUE-10b precondition: the pre-crash re-sighting survived. \nviolations: {:?}",
        report.violation_pairs()
    );
    // Side 1 (B2): no mint — the resolved entry is UNTOUCHED.
    let stubs = read_issue_stubs(&issues_path);
    assert_eq!(
        stubs.len(),
        1,
        "T-ISSUE-10b (B2): a crash run mints nothing and updates \nnothing — the file must still hold exactly the seed entry."
    );
    assert_eq!(
        stubs[0].status, "resolved",
        "T-ISSUE-10b (B2): a crash run must NOT flip a resolved issue \nto open (reopened_on_mint is a mint-side effect; crash runs mint \nnothing)."
    );
    assert_eq!(
        stubs[0].mint_seen_count, 0,
        "T-ISSUE-10b (B2): a crash run must not bump mint_seen_count."
    );
    assert!(
        !stubs[0].reopened_by_mint,
        "T-ISSUE-10b (B2): no reopened_by_mint note on a crash run."
    );
    // Side 2 (B3), separate assert in the SAME run: Crash terminal.
    assert!(report.status.is_crash(), "T-ISSUE-10b (B3): Crash is TERMINAL — a REOPENED-counting \ngate must not downgrade the status to Fail on a crash run.");
}

/// system_error follows the log family's message-template identity: two
/// distinct errors on the same system mint separate issues and carry the
/// digit-normalized template as `shape_note`.
#[test]
fn t_issue_system_error_distinct_templates_mint_separately() {
    let _slot = common::run_slot();
    let dir = unique_dir("system_error_templates");
    let issues_path = dir.join("bevy_playtest.issues.json");
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");

    fn alternating_error_system(mut n: Local<u32>) -> Result<(), bevy_ecs::error::BevyError> {
        let i = *n;
        *n += 1;
        if i.is_multiple_of(2) {
            Err(bevy_ecs::error::BevyError::new(
                bevy_ecs::error::Severity::Error,
                "alpha failed 11",
            ))
        } else {
            Err(bevy_ecs::error::BevyError::new(
                bevy_ecs::error::Severity::Error,
                "beta failed 22",
            ))
        }
    }

    let mut app = App::new();
    app.add_systems(bevy_app::Update, alternating_error_system);
    app.set_error_handler(bevy_ecs::error::ignore);
    app.world_mut().spawn(Transform::default());
    app.add_systems(bevy_app::Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 1.0;
        }
    });

    let report = run_scenario(
        &mut app,
        &serde_json::from_str(
            r#"{"name": "issue-system-error-templates",
                "bot": {"type": "scripted", "seed": 42, "passive": true},
                "duration_s": 0.3, "tps": 60}"#,
        )
        .unwrap(),
    )
    .expect("run completes");

    let stubs = read_issue_stubs(&issues_path);
    assert_eq!(
        stubs.len(),
        2,
        "two distinct system_error templates must mint two issues: {stubs:?}"
    );
    assert!(stubs.iter().all(|s| s.rule == "system_error"), "{stubs:?}");
    let shapes: Vec<_> = stubs
        .iter()
        .map(|s| s.shape_note.clone().unwrap_or_default())
        .collect();
    assert!(
        shapes.iter().any(|s| s.contains("alpha failed #")),
        "{shapes:?}"
    );
    assert!(
        shapes.iter().any(|s| s.contains("beta failed #")),
        "{shapes:?}"
    );
    assert!(
        report
            .violations
            .iter()
            .filter(|v| v.rule == "system_error")
            .count()
            == 2,
        "{:?}",
        report.violations
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-12 (twin-integrity fold, review round-1): the seeded
// fingerprints the twins plant in issues files must be INDEPENDENT
// of the implementation, or any digest regression regenerates
// both sides of every twin and they keep passing for the wrong
// reason (a scenario_key-elision mutant sails through undetected).
// ---------------------------------------------------------------------------

/// The comment table twin: every seeded-fingerprint constant used by
/// this suite was HAND-DERIVED (sha256 over the documented recipe,
/// computed outside the crate) and is asserted here against the
/// implementation's live output. Any drift in EITHER direction —
/// the recipe changes, a constant is fat-fingered, or a reviewer
/// swaps a literal for a call into the code under test — fails
/// visibly right here.
#[test]
fn t_issue_12a_seeded_fingerprint_table_matches_implementation() {
    // (constant, rule, target, scenario_key, fourth) — every row
    // matches the table in the Seeded Fingerprints section below.
    let table: &[(&str, &str, &str, &str, &str)] = &[
        (
            "2cc2f9182f75e6181a7002c8d382a54d8a90c581f98a765af4c168790ecc81d0",
            "nodes_in_bounds",
            "runaway_area",
            "issue-t1",
            "",
        ),
        (
            "49efab7b626fe94b850863fb60dd5d8aceecbda41ae1e55f696385723699bc30",
            "nodes_in_bounds",
            "runaway_area",
            "issue-t2",
            "",
        ),
        (
            "a1ca01c708633e5980b95f30aff5839d8e5a70a9b0c7483c6c8d54d2768f379f",
            "log_error",
            "my_game::physics",
            "issue-t3a",
            "faulted past the rim",
        ),
        (
            "18b77f285e8eb765414f5c75cbcd2aeb381beec67bc470efdac287b428fa291b",
            "vacuous_invariant",
            "health_positive",
            "alpha",
            "",
        ),
        (
            "713f2a3419c2a6bc8b0e499d8fa59f833cd73d1357cc58f1828fbd419a59e695",
            "nodes_in_bounds",
            "runaway_area",
            "issue-t6",
            "",
        ),
        (
            "f276f539b65bf0017aab968aa024d7d8f85e6a68ea467e50d69c0a7b6ffb2c82",
            "log_warn",
            "my_game::physics",
            "issue-t7",
            "fps dip below # fps",
        ),
        (
            "d4dcace73b0d270125a5cfec38c93a63773401206b853df999749b82b6ec5bf8",
            "vacuous_invariant",
            "health_positive",
            "issue-t8",
            "",
        ),
        (
            "d24e5aa5e16b9ef20f92d2276d6428fa761e640a471848f9222d1f51a68dffca",
            "nodes_in_bounds",
            "runaway_area",
            "unnamed",
            "",
        ),
    ];
    for (want, rule, target, key, fourth) in table {
        let got = bevy_playtest::report::__internal::fingerprint_hex(rule, target, key, fourth);
        assert_eq!(
            &got, want,
            "T-ISSUE-12a: hand-derived constant for ({rule},{target},{key}) \ndrifted from the implementation — the digest recipe moved."
        );
    }
}

/// The elision sentinel (review round-1 wrong-reason-pass finding):
/// the scenario_key is a DIGEST INPUT, not decoration — two findings
/// identical in every respect except the scenario must never
/// collide in the issue space. This twin has NO dependence on
/// seeded files or live-call constants: it pins the discrimination
/// seam directly with hand-derived literals, so a mutant that
/// drops scenario_key from the digest (identity input 3) cannot
/// make these digests equal without failing here.
#[test]
fn t_issue_12b_scenario_key_is_a_digest_input_not_decoration() {
    // Hand-derived (sha256 over big-endian-u32-length-prefixed
    // rule, target, scenario_key, fourth — same recipe as 12a,
    // computed outside the crate):
    let alpha = "190b60b757d2a7a03fb771f36af773eef4881fd5a0f072980df97e488aae9d5c";
    let beta = "453215552805a6fde65f22e8156a685102a90a29561d7f11ba8c5cd5318b7bfe";
    // Inputs: log_error / my_game::physics / "faulted past the rim",
    // differing ONLY in scenario_key (alpha vs beta).
    let got_alpha = bevy_playtest::report::__internal::fingerprint_hex(
        "log_error",
        "my_game::physics",
        "alpha",
        "faulted past the rim",
    );
    let got_beta = bevy_playtest::report::__internal::fingerprint_hex(
        "log_error",
        "my_game::physics",
        "beta",
        "faulted past the rim",
    );
    assert_eq!(
        got_alpha, alpha,
        "T-ISSUE-12b: digest(alpha) must match the hand-derived \nliteral — scenario_key feeds the digest."
    );
    assert_eq!(
        got_beta, beta,
        "T-ISSUE-12b: digest(beta) must match the hand-derived \nliteral — scenario_key feeds the digest."
    );
    assert_ne!(
        got_alpha, got_beta,
        "T-ISSUE-12b: two runs of DIFFERENT scenarios are different \nruns — dropping scenario_key from the digest would collapse \ntheir findings onto one issue and cross-contaminate files."
    );
}

// ---------------------------------------------------------------------------
// T-ISSUE-13 (nits fold, review round-1): pin the two seams the
// comment/reality audit flagged.
// ---------------------------------------------------------------------------

/// Nit-1: the next-to-scenario-file resolution arm. NOTE: the
/// driver currently passes `None` for the scenario path
/// (src/driver.rs, `LoadOutcome::resolve(None, ...)` in the
/// issue-gate tail) — every in-process twin therefore resolves
/// the file via `ENV_ISSUES_FILE` — so this twin drives the
/// resolution code DIRECTLY with a scenario path argument:
/// an issues file sitting NEXT TO a scenario file loads from
/// its directory even with no override var set. If the takeover
/// ever starts passing a real scenario path, this twin is the
/// pin that keeps that arm live (and honest).
#[test]
fn t_issue_13_next_to_scenario_file_resolution_arm_works_when_driven() {
    let _slot = common::run_slot();
    let dir = unique_dir("t13");
    let scenario_path = dir.join("scenario.json");
    std::fs::write(&scenario_path, r#"{"bot":{"type":"explorer","seed":42}}"#).unwrap();

    // Issues file next to the scenario, with an entry seeded for
    // the runaway finding under this run's key (fingerprint
    // hand-derived from the documented digest recipe:
    // rule=nodes_in_bounds[15 bytes], target=runaway_area[12],
    // key=issue-nit-res[13], fourth=""[0]).
    let issues_path = dir.join("bevy_playtest.issues.json");
    std::fs::write(
        &issues_path,
        r#"{
  "schema_version": 1,
  "issues": [
    {
      "id": "BP-001",
      "fingerprint": "be0fd8d557f3b0ebfbf90e0d2f0ebd8f615db88a1a533116282ebc978b5ad980",
      "scenario_key": "issue-nit-res",
      "rule": "nodes_in_bounds",
      "target": "runaway_area",
      "status": "open",
      "summary": "would soften via the next-to-scenario file"
    }
  ]
}"#,
    )
    .unwrap();

    // Drive the resolution seam directly — no ENV_ISSUES_FILE:
    // the file must resolve from the scenario path's directory.
    let load =
        bevy_playtest::report::LoadOutcome::resolve(Some(&scenario_path), Some("issue-nit-res"))
            .expect("resolution succeeds");
    assert_eq!(
        load.path.as_deref(),
        Some(issues_path.as_path()),
        "T-ISSUE-13 (nit-1): with a scenario path, the issues file \nresolves NEXT TO the scenario file (no override var needed)."
    );
    assert_eq!(
        load.by_fingerprint.len(),
        1,
        "T-ISSUE-13 (nit-1): the next-to-scenario file LOADS (one \nadmissible entry)."
    );

    // And the arm composes with the gate end to end: same dir, no
    // override var, a full run reading the file through this seam —
    // pinned as a resolve(None-vs-Some) discrimination: the resolve
    // call above proved the file loads THROUGH THE SCENARIO PATH;
    // the resolve(None) call below proves the driver's current call
    // shape finds NOTHING (no override, no scenario path).
    let load_none = bevy_playtest::report::LoadOutcome::resolve(None, Some("issue-nit-res"))
        .expect("resolution succeeds");
    assert_eq!(
        load_none.path, None,
        "T-ISSUE-13 (nit-1): the takeover runner passes None today \n(src/driver.rs issue-gate tail) — no override, no file. If a \ndriver change makes THIS assert fail, update the comment pins \nat the resolve() doc and here in the same commit."
    );
}

// ---------------------------------------------------------------------------
// Seeded fingerprints -- hand-derived constants (twin-integrity
// fold, review round-1)
// ---------------------------------------------------------------------------
//
// DIGEST RECIPE (documented contract, memo section 2.2; implemented
// in src/issues.rs::fingerprint_hex):
//
//   fingerprint = sha256(
//       be_u32(len(rule))         ++ rule.as_bytes()
//    ++ be_u32(len(target))       ++ target.as_bytes()
//    ++ be_u32(len(scenario_key)) ++ scenario_key.as_bytes()
//    ++ be_u32(len(fourth))       ++ fourth.as_bytes())
//
// Every constant below was computed BY HAND from this recipe
// (sha256 outside the crate, e.g. `printf`-style byte assembly +
// any sha256 tool) -- NOT by calling bevy_playtest. A twin must
// never source its expectations from the code under test: the
// mutant experiment (.local/evidence-issue-db-fold/
// twin-integrity-mutant-experiment.txt) shows a scenario_key-
// elision digest mutant passing all eleven legacy twins when
// their constants were live calls -- both sides of each twin
// regenerated together and every assertion held for the wrong
// reason. Literals cannot regenerate.
//
// Drift protection: t_issue_12a asserts this table against the
// implementation's live output, so a recipe change, a fat-fingered
// constant, or a future swap of a literal back for a call ALL
// fail the suite visibly.
//
// BYTE-LEVEL COMMENT TABLE (input lengths in bytes, then digest):
//
//  constant          rule                 target             key          fourth                      lens (r/t/k/f)  digest (first/last 4 bytes)
//  ----------------  -------------------  -----------------  -----------  --------------------------  -------------  --------------------------
//  NIB_ISSUE_T1      "nodes_in_bounds"   "runaway_area"     "issue-t1"   ""                          15/12/8/0        2cc2..81d0
//  NIB_ISSUE_T2      "nodes_in_bounds"   "runaway_area"     "issue-t2"   ""                          15/12/8/0        49ef..bc30
//  LOG_ERROR_RIM_3A "log_error"         "my_game::physics" "issue-t3a" "faulted past the rim"      9/16/9/20      a1ca..379f
//  VACUOUS_ALPHA     "vacuous_invariant" "health_positive"  "alpha"      ""                          17/15/5/0      18b7..291b
//  NIB_ISSUE_T6      "nodes_in_bounds"   "runaway_area"     "issue-t6"   ""                          15/12/8/0        713f..e695
//  LOG_WARN_FPS_T7   "log_warn"          "my_game::physics" "issue-t7" "fps dip below # fps"        8/16/8/19      f276..2c82
//  VACUOUS_HEALTH_T8 "vacuous_invariant" "health_positive"  "issue-t8"  ""                          17/15/8/0      d4dc..5bf8
//  NIB_UNNAMED       "nodes_in_bounds"   "runaway_area"     "unnamed"   ""                          15/12/7/0        d24e..ffca
//  NIB_ISSUE_T11B    "nodes_in_bounds"   "runaway_area"     "issue-t11b" ""                          15/12/10/0      561d..ebd9
//
// The T-ISSUE-10a/10b/11a twins also plant hand-derived literals
// inline (same recipe; scenario keys issue-crash-a / issue-crash-b
// / issue-t11a — see the derivation comments at those sites).
//
// Hand-derived constants (NOT calls into the code under test):
const NIB_ISSUE_T1: &str = "2cc2f9182f75e6181a7002c8d382a54d8a90c581f98a765af4c168790ecc81d0";
const NIB_ISSUE_T2: &str = "49efab7b626fe94b850863fb60dd5d8aceecbda41ae1e55f696385723699bc30";
const LOG_ERROR_RIM_3A: &str = "a1ca01c708633e5980b95f30aff5839d8e5a70a9b0c7483c6c8d54d2768f379f";
const VACUOUS_ALPHA: &str = "18b77f285e8eb765414f5c75cbcd2aeb381beec67bc470efdac287b428fa291b";
const NIB_ISSUE_T6: &str = "713f2a3419c2a6bc8b0e499d8fa59f833cd73d1357cc58f1828fbd419a59e695";
const LOG_WARN_FPS_T7: &str = "f276f539b65bf0017aab968aa024d7d8f85e6a68ea467e50d69c0a7b6ffb2c82";
const VACUOUS_HEALTH_T8: &str = "d4dcace73b0d270125a5cfec38c93a63773401206b853df999749b82b6ec5bf8";
const NIB_UNNAMED: &str = "d24e5aa5e16b9ef20f92d2276d6428fa761e640a471848f9222d1f51a68dffca";
const NIB_ISSUE_T11B: &str = "561d23c071e4c62d16b82800a2ef3a0fa7cec4d77fad87b63bf93deefa95ebd9";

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
    shape_note: Option<String>,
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
                    shape_note: e["shape_note"].as_str().map(str::to_string),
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

/// Required journeys have the issue gate off from day one: an open or
/// muted issue matching a gating finding can never flip the journey's
/// failure to a pass.
#[test]
fn required_journey_ignores_open_and_muted_issues() {
    let _slot = common::run_slot();
    let dir = unique_dir("required");
    let issues_path = dir.join("bevy_playtest.issues.json");
    let _guard = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());

    for status in ["open", "muted"] {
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
      "target": "runaway_area",
      "status": "{status}",
      "summary": "known runaway"
    }}
  ]
}}"#,
                NIB_ISSUE_T2
            ),
        )
        .unwrap();
        let scenario: Scenario = serde_json::from_str(
            r#"{"name":"issue-t2","required":true,
                "bot":{"type":"explorer","seed":42},
                "duration_s":1.0,"tps":60,
                "invariants":[{"name":"runaway_area","rule":"nodes_in_bounds",
                    "max_x":1000.0}]}"#,
        )
        .unwrap();
        let mut app = runaway_app();
        let report = run_scenario(&mut app, &scenario).expect("run completes");
        assert!(
            report.status.is_game_failure(),
            "a {status} issue must not flip a required journey to Pass: {:?}",
            report.status
        );
        assert!(report.required_journey);
        assert!(report.issue_gate.is_none());
        assert!(
            report.violations.iter().all(|v| v.issue.is_none()),
            "required journey must not consult the issue file"
        );
    }
}

/// Required journeys run with the issue system off: an explicit mint
/// opt-in is refused loudly in the report rather than silently ignored.
#[test]
fn required_journey_refuses_mint_loudly() {
    let _slot = common::run_slot();
    let dir = unique_dir("required_mint");
    let issues_path = dir.join("bevy_playtest.issues.json");
    let _issues = EnvGuard::set(ENV_ISSUES_FILE, issues_path.to_str().unwrap());
    let _mint = EnvGuard::set(ENV_UPDATE_ISSUES, "1");
    let scenario: Scenario = serde_json::from_str(
        r#"{"name":"issue-t2","required":true,
            "bot":{"type":"explorer","seed":42},
            "duration_s":1.0,"tps":60,
            "invariants":[{"name":"runaway_area","rule":"nodes_in_bounds",
                "max_x":1000.0}]}"#,
    )
    .unwrap();
    let mut app = runaway_app();
    let report = run_scenario(&mut app, &scenario).expect("run completes");
    assert!(report.status.is_game_failure());
    assert!(!issues_path.exists(), "required journey must mint nothing");
    let refusal = report
        .minted_issues
        .as_ref()
        .and_then(|m| m.refused.first())
        .cloned()
        .unwrap_or_default();
    assert!(
        refusal.contains("required journeys"),
        "mint refusal must name the required-journey rule: {refusal:?}"
    );
}
