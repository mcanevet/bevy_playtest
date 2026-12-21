//! Scenario-authored captures: load-time validation twins (T1) and
//! the additive-honesty report contract (T6). Litmus battery for
//! the capture/walkthrough build — every grammar rejection here is a
//! RED twin written BEFORE the grammar type exists (the build's
//! litmus-first doctrine), then kept forever as the regression pin.
//!
//! Validation tests need no `common::run_slot()` — they never run
//! an App (pure `validate_scenario` calls, like component_check's
//! rejection battery).

use bevy_playtest::scenario::{validate_scenario, Scenario};

/// Minimal scenario JSON wrapper (component_check precedent, adapted
/// for a top-level `captures` list instead of `invariants`).
fn scenario_with_captures(caps: &str) -> Scenario {
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":3.0,"tps":60,
            "captures":[{caps}]}}"#
    );
    serde_json::from_str(&json).unwrap()
}

// ---------------------------------------------------------------------------
// T1: load-time rejections (every case rejects LOUDLY, naming the
// offense — the docs-claims-are-gating + load-time-honesty doctrine).
// ---------------------------------------------------------------------------

/// A capture entry with NO trigger form is an authoring mistake:
/// rejecting it at load beats a silent never-firing capture whose
/// absence would only surface as a missing PNG at run end.
#[test]
fn capture_without_trigger_rejects_at_load() {
    let scenario = scenario_with_captures(r#"{ "tag": "lonely" }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("trigger") && msg.contains("lonely"),
        "rejection must name the trigger offense and the tag, got: {msg}"
    );
}

/// Unknown trigger kinds must reject AT LOAD, not fall back to a
/// default trigger (a typo like "frames" would otherwise silently
/// never fire). The grammar is deny_unknown_fields-sealed, so a
/// typo'd trigger key can't even deserialize — and the parse error
/// must NAME the known trigger kinds so the author can fix it.
#[test]
fn capture_unknown_trigger_kind_rejects_naming_it() {
    let json = r#"{"bot":{"type":"explorer","seed":42},"duration_s":3.0,"tps":60,
        "captures":[{ "frames": 60, "tag": "typo-trigger" }]}"#;
    let err = serde_json::from_str::<Scenario>(json).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("frames") && msg.contains("frame"),
        "parse rejection must echo the typo and name the known kinds, got: {msg}"
    );
}

/// Tags must be globally unique within a scenario: PNGs are
/// tag-named, duplicates would clobber each other's files
/// (balloT-ordered ruling, 5/5 ratified).
#[test]
fn capture_duplicate_tags_reject_at_load() {
    let scenario = scenario_with_captures(
        r#"{ "frame": 10, "tag": "dupe" },
            { "frame": 20, "tag": "dupe" }"#,
    );
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("dupe"),
        "duplicate-tag rejection must name the duplicated tag, got: {msg}"
    );
}

/// Two captures on the SAME frame serialize awkwardly (one
/// dispatch per render frame is the upstream constraint) — reject
/// the collision at load, not as a mid-run warning (camelback's
/// memo flag, ratified).
#[test]
fn capture_same_frame_collision_rejects_at_load() {
    let scenario = scenario_with_captures(
        r#"{ "frame": 42, "tag": "left" },
            { "frame": 42, "tag": "right" }"#,
    );
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("42") && (msg.contains("left") || msg.contains("right")),
        "same-frame collision rejection must name the frame and a tag, got: {msg}"
    );
}

/// Blank tags are typos-in-intent (the progress-markers blank-entry
/// precedent): they would produce filename chaos and can never be
/// distinguished from a mistake.
#[test]
fn capture_blank_tag_rejects_at_load() {
    let scenario = scenario_with_captures(r#"{ "frame": 5, "tag": "   " }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    assert!(err.to_string().contains("tag"));
}

/// Tag charset discipline: tags become FILENAMES. A tag with path
/// separators or traversal (`../`) is either a typo or a hostile
/// scenario; both reject (filename-safety precedent).
#[test]
fn capture_tag_with_path_characters_rejects_at_load() {
    let scenario = scenario_with_captures(r#"{ "frame": 5, "tag": "../escape" }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("tag") && msg.contains("escape"),
        "path-character rejection must name the offending tag, got: {msg}"
    );
}

/// A frame trigger beyond the run's total tick budget can never
/// fire: reject at load naming the budget (the same frame is
/// knowable at validation time — duration_s * tps).
#[test]
fn capture_frame_past_run_end_rejects_at_load() {
    // duration_s 3.0 * tps 60 = 180 ticks total; frame 999 is dead.
    let scenario = scenario_with_captures(r#"{ "frame": 999, "tag": "never-lands" }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("never-lands"),
        "past-end frame rejection must name the tag, got: {msg}"
    );
}

/// settle_frames extends a capture past run end the same way a
/// base frame can: the SETTLED frame must be inside the budget.
#[test]
fn capture_settle_past_run_end_rejects_at_load() {
    // Base frame 170 + settle 50 = 220 > 180 ticks.
    let scenario =
        scenario_with_captures(r#"{ "frame": 170, "settle_frames": 50, "tag": "overrun" }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("overrun"),
        "settle-overrun rejection must name the tag, got: {msg}"
    );
}

/// on_event is IMPLEMENTED (the fast-follow landed): the former
/// reserved-form rejection is GONE. The acceptance shape this
/// twin now pins: an on_event capture passes SHAPE validation —
/// the short name's resolution (typo / masked / armed) is the
/// run-start resolver's business (see the T-EVENT-4/T-EVENT-6
/// twins), never a blanket grammar rejection.
#[test]
fn capture_on_event_loads_clean_at_shape_validation() {
    let scenario = scenario_with_captures(r#"{ "on_event": "ObjectiveWon", "tag": "premature" }"#);
    validate_scenario(&scenario)
        .expect("on_event passes shape validation (the form is implemented)");
}

// ---------------------------------------------------------------------------
// Acceptance side: valid grammars load clean (twin completeness —
// rejections must not over-fire).
// ---------------------------------------------------------------------------

/// The documented happy path from the design memo: frame trigger +
/// settle modifier + caption.
#[test]
fn capture_frame_with_settle_and_caption_loads_clean() {
    let scenario = scenario_with_captures(
        r#"{ "frame": 30, "settle_frames": 4, "tag": "arena-mood",
            "caption": "opening view" }"#,
    );
    validate_scenario(&scenario).expect("valid capture grammar must load");
}

/// Multiple distinct tags on distinct frames are fine (the walkthrough
/// storyboard shape every seat authored).
#[test]
fn capture_series_with_distinct_tags_loads_clean() {
    let scenario = scenario_with_captures(
        r#"{ "frame": 10, "tag": "alpha" },
            { "frame": 20, "tag": "beta" },
            { "frame": 30, "tag": "gamma" }"#,
    );
    validate_scenario(&scenario).expect("distinct-tag series must load");
}

// ---------------------------------------------------------------------------
// T6: report compatibility. A scenario WITHOUT captures produces a
// report whose serialized form is unchanged versus the pre-capture
// era: the `captures` field is skipped when empty. The legacy v1 pass
// report below still decodes because the Pass wire value is unchanged;
// v2 is the current schema_version.
// ---------------------------------------------------------------------------

/// Deserializing a PRE-capture report (no captures field) into the
/// current type must work — older artifacts parse with `captures`
/// as empty/absent, never as a breakage (the input_trace/default
/// precedent).
#[test]
fn report_without_captures_field_deserializes_clean() {
    let legacy = r#"{
        "schema_version": 1,
        "status": "pass",
        "violations": [],
        "metrics": {"input_count": 0, "frame_count": 10, "worst_frame_ms": 0.5, "crash_detected": false},
        "frame_count": 10,
        "tps": 60,
        "simulated_duration_s": 0.1,
        "wall_time_s": 0.2,
        "error": null,
        "action_log": [],
        "harness_mode": "in_process"
    }"#;
    let report: bevy_playtest::report::PlaytestReport =
        serde_json::from_str(legacy).expect("legacy report must parse");
    assert!(report.captures.is_empty());
}

/// A capture-less scenario serializes with NO captures key at all
/// (skip-serializing-if contract — byte compatibility with the
/// pre-capture era, the T6 pin).
#[test]
fn captureless_report_serializes_without_captures_key() {
    let mut report = bevy_playtest::report::PlaytestReport::crashed_empty();
    report.status = bevy_playtest::report::PlaytestStatus::Pass;
    report.captures = vec![];
    let ser = serde_json::to_string(&report).unwrap();
    assert!(
        !ser.contains("\"captures\""),
        "capture-less reports must not carry a captures key, got: {ser}"
    );
    // Round-trip: the serialized form parses back cleanly.
    let back: bevy_playtest::report::PlaytestReport = serde_json::from_str(&ser).unwrap();
    assert!(back.captures.is_empty());
}

// ---------------------------------------------------------------------------
// Grammar for the phase-1 engine surface (written RED before the
// fields exist): the outdir root (OQ5: scenario field, never an env
// var — the battery strips BEVY_PLAYTEST_*), the capture resolution
// (D3c: configurable per scenario, default 1280x720), and the
// run-indexed outdir grammar riding the report rows (D6/G3).
// ---------------------------------------------------------------------------

/// The outdir root travels as a top-level scenario field
/// `captures_root`: absolute or relative path, applied verbatim as
/// the parent of `<scenario>/<n>/` run directories.
#[test]
fn captures_root_parses_as_scenario_field() {
    let json = r#"{"bot":{"type":"explorer","seed":42},"duration_s":3.0,"tps":60,
        "captures":[{"frame":60,"tag":"rooted"}],
        "captures_root":"/tmp/bp-root-pin"}"#;
    let scenario: Scenario = serde_json::from_str(json).unwrap();
    assert_eq!(
        scenario.captures_root.as_deref(),
        Some("/tmp/bp-root-pin"),
        "captures_root must parse as a scenario field"
    );
}

/// `captures_resolution` parses with `[width, height]` semantics
/// (the default stays 1280x720 when absent — D3c).
#[test]
fn captures_resolution_parses_when_authored() {
    let json = r#"{"bot":{"type":"explorer","seed":42},"duration_s":3.0,"tps":60,
        "captures":[{"frame":60,"tag":"hi-res"}],
        "captures_resolution":[1920,1080]}"#;
    let scenario: Scenario = serde_json::from_str(json).unwrap();
    assert_eq!(scenario.captures_resolution, Some((1920, 1080)));
}

/// Report rows carry the run-indexed outdir string (D6: "the chosen
/// n rides report.captures.outdir"); absence (None) must not
/// serialize — pre-persistence-era reports stay byte-compatible.
#[test]
fn report_row_outdir_round_trips_and_hides_when_absent() {
    let row = bevy_playtest::report::ReportCapture {
        tag: "evidence".into(),
        requested_frame: 42,
        landed_frame: 44,
        digest: None,
        caption: None,
        outdir: Some("/root/my-scenario/3".into()),
        status: None,
        width: None,
        height: None,
        png_file_name: None,
        digest_absent_reason: None,
        state_digest_at_frame: None,
    };
    let ser = serde_json::to_string(&row).unwrap();
    assert!(
        ser.contains("\"outdir\""),
        "authored outdir serializes: {ser}"
    );
    let back: bevy_playtest::report::ReportCapture = serde_json::from_str(&ser).unwrap();
    assert_eq!(back.outdir.as_deref(), Some("/root/my-scenario/3"));
    // Absence hides: pre-persistence reports byte-compatible.
    let row = bevy_playtest::report::ReportCapture {
        outdir: None,
        tag: "evidence".into(),
        requested_frame: 42,
        landed_frame: 44,
        digest: None,
        caption: None,
        status: None,
        width: None,
        height: None,
        png_file_name: None,
        digest_absent_reason: None,
        state_digest_at_frame: None,
    };
    let ser = serde_json::to_string(&row).unwrap();
    assert!(!ser.contains("outdir"), "absent outdir hides: {ser}");
}

// ---------------------------------------------------------------------------
// on_event fast-follow twins (T-EVENT-4; T-EVENT-6 lives as a unit
// twin on the resolution/diagnostic seam — masked names cannot be
// exercised from this build, whose host graph carries bevy_ecs/debug
// via the bevy metacrate; the unit twin feeds masked ComponentInfo
// inputs directly).
// ---------------------------------------------------------------------------

/// T-EVENT-4: an unresolvable short name rejects at LOAD naming the
/// typo'd name — NEVER a runtime unfulfilled (a phantom trigger
/// accepted at load would die silently as a missing PNG).
///
/// AMENDMENT (disclosed in the review request): the committed-RED
/// form called `validate_scenario` (no World); the locked design
/// resolves short names against the WORLD's registered message
/// channels, which `validate_scenario` cannot see. "Load time" is
/// therefore RUN START — the driver resolves before the first
/// tick, so the author still gets the structured rejection with
/// zero ticks run. The twin exercises exactly that boundary.
#[test]
fn capture_on_event_unresolvable_short_name_rejects_at_run_start() {
    let scenario = scenario_with_captures(r#"{ "on_event": "ObjectiveWhon", "tag": "typo" }"#);
    // Sanity: the SHAPE validates clean (the fast-follow rejection
    // is gone; the trigger grammar accepts on_event).
    validate_scenario(&scenario).expect("grammar-level validation passes");

    // Run-start resolution: an App with a REAL registered channel
    // (TEvent4Channel) — the authored name resembles nothing.
    let mut app = bevy::app::App::new();
    app.add_plugins(bevy::MinimalPlugins);
    app.add_message::<TEvent4Channel>();
    let err = bevy_playtest::run_scenario(&mut app, &scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("typo"),
        "the run-start rejection must name the tag, got: {msg}"
    );
    assert!(
        msg.contains("ObjectiveWhon"),
        "the run-start rejection must name the typo'd short name, got: {msg}"
    );
    assert!(
        !msg.contains("names masked"),
        "a typo'd name is the TYPO class — the masked-names          count-diagnostic belongs to T-EVENT-6's class, got: {msg}"
    );
    assert!(
        matches!(err, bevy_playtest::scenario::ScenarioError::Rejected(_)),
        "the rejection is a structured Rejected, got: {msg}"
    );
}

/// The registered channel for the typo twin above (final segment
/// `TEvent4Channel` — deliberately unlike the authored
/// `ObjectiveWhon`, so the resolution outcome is unambiguous).
#[derive(bevy_ecs::prelude::Message)]
struct TEvent4Channel;

// ---------------------------------------------------------------------------
// Explorer auto-captures (`explore_captures`): validation twins
// (free-walkthrough build). Same litmus discipline as T1 above.
// ---------------------------------------------------------------------------

/// Minimal explorer scenario with the explore_captures knob.
fn explorer_with_knob(knob: &str) -> Scenario {
    let comma = if knob.is_empty() { "" } else { "," };
    let json = format!(
        r#"{{"bot":{{"type":"explorer","seed":42}},"duration_s":3.0,"tps":60{comma}{knob}}}"#
    );
    serde_json::from_str(&json).unwrap()
}

/// `explore_captures: 0` is a no-op masquerading as configuration.
/// Off is ABSENT (additive-field doctrine); 0 is a typo-shaped
/// mistake and must reject, never silently behave like absent.
#[test]
fn explore_captures_zero_rejects_at_load() {
    let scenario = explorer_with_knob(r#""explore_captures": 0"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("explore_captures") && msg.contains("no-op"),
        "rejection must name the field and the no-op offense, got: {msg}"
    );
}

/// Above the sanity cap (512): each capture is a real render; a
/// runaway cap would turn a walkthrough into a render farm.
#[test]
fn explore_captures_above_cap_rejects_at_load() {
    let scenario = explorer_with_knob(r#""explore_captures": 513"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("explore_captures") && msg.contains("512"),
        "rejection must name the field and the cap, got: {msg}"
    );
}

/// The field promises NEW-PLACE moments; only the explorer
/// first-reaches places. Any other bot set makes the promise
/// vacuous — reject loudly, never parse into a silent no-op.
#[test]
fn explore_captures_without_explorer_rejects_at_load() {
    let json = r#"{"bot":{"type":"scripted","seed":42,"passive":true},"duration_s":3.0,"tps":60,
        "explore_captures": 4}"#;
    let scenario: Scenario = serde_json::from_str(json).unwrap();
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("explorer"),
        "rejection must say the explorer is required, got: {msg}"
    );
}

/// Boundary: the cap itself (512) is legal; a scenario author who
/// really wants 512 shots may have them.
#[test]
fn explore_captures_at_cap_loads_clean() {
    let scenario = explorer_with_knob(r#""explore_captures": 512"#);
    validate_scenario(&scenario).expect("512 is the cap, not over it");
}

/// Sanity: absent stays off and clean — the additive-field doctrine
/// pins that every pre-existing scenario keeps validating.
#[test]
fn explore_captures_absent_stays_clean() {
    let scenario = explorer_with_knob("");
    validate_scenario(&scenario).expect("absent = off, byte-identical");
}

/// A typo'd key must reject at PARSE (deny_unknown_fields seals
/// the scenario root): "explore_capture" must never load as
/// silently-absent explore_captures.
#[test]
fn explore_captures_typo_key_rejects_at_parse() {
    let json = r#"{"bot":{"type":"explorer","seed":42},"duration_s":3.0,"tps":60,
        "explore_capture": 4}"#;
    let err = serde_json::from_str::<Scenario>(json).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("explore_capture"),
        "parse rejection must echo the typo'd key, got: {msg}"
    );
}

/// r1 BLOCKER 1 fold: a PASSIVE explorer is as vacuous as no
/// explorer — passive bots archive nothing, so the knob would
/// configure itself on and produce zero evidence, zero findings,
/// zero summary lines: the believed-it-ran failure mode at its
/// purest. Must reject at lint naming the passivity.
#[test]
fn explore_captures_with_passive_explorer_rejects_at_load() {
    let json = r#"{"bot":{"type":"explorer","seed":42,"passive":true},
        "duration_s":3.0,"tps":60,"explore_captures": 4}"#;
    let scenario: Scenario = serde_json::from_str(json).unwrap();
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("ACTIVE"),
        "rejection must name the active-explorer requirement, got: {msg}"
    );
}

/// Control for the passive fold: the same explorer WITHOUT the
/// passive modifier still validates clean with the knob on.
#[test]
fn explore_captures_with_active_explorer_still_loads_clean() {
    let scenario = explorer_with_knob(r#""explore_captures": 4"#);
    validate_scenario(&scenario).expect("non-passive explorer keeps the knob valid");
}

/// r1 NIT 1 fold: authored tags matching the auto-tag grammar
/// (explore_ followed by digits) would be misattributed to the
/// auto ledger in every downstream count. Lint reserves the
/// pattern; `explore_cave`-shaped authored tags stay lawful.
#[test]
fn authored_capture_tag_in_auto_pattern_rejects_at_load() {
    let scenario = scenario_with_captures(r#"{ "frame": 10, "tag": "explore_001" }"#);
    let err = validate_scenario(&scenario).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("reserved"),
        "rejection must name the reservation, got: {msg}"
    );
}

#[test]
fn authored_capture_tag_explore_wordish_stays_lawful() {
    let scenario = scenario_with_captures(r#"{ "frame": 10, "tag": "explore_cave" }"#);
    validate_scenario(&scenario).expect("wordish explore_ tags belong to authors");
}
