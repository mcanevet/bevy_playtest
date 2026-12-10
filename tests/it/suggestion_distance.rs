//! Pin the suggest_similar dual-distance cap (BN-m, from the
//! scenario-split review ledger).
//!
//! `suggest_similar` (src/scenario/validate.rs) advertises — in the
//! doc comment at its head — that did-you-mean suggestions are
//! "capped at 2" Levenshtein distance. That constant is LOAD-BEARING
//! PROSE: the pre-existing suggestion pins
//! (scenario_schema::synthetic_keyboard_requires_valid_keys' "spce",
//! ::mouse_clicks_require_valid_buttons' "lift",
//! ::chaos_surface_mouse_buttons_must_be_known' "midle") all probe
//! DISTANCE-1 typos only. A cap narrowed 2 -> 1 would sail through
//! the battery green (benign UX direction, nothing crashes) while
//! silently breaking the documented behavior — every distance-2
//! user typo would lose its "did you mean". These twins pin BOTH
//! distances through the public surfaces, so either direction of
//! drift (cap narrowed, or widened without updating the prose) is
//! caught at the typo-shape level.

use bevy_playtest::scenario::{
    suggest_similar, unknown_key_error, unknown_mouse_button_error, validate_scenario, Scenario,
};

fn minimal_scenario(bot_type: &str) -> serde_json::Value {
    serde_json::json!({
        "bot": { "type": bot_type },
        "duration_s": 1.0,
    })
}

fn parse(json: serde_json::Value) -> Scenario {
    serde_json::from_value(json).expect("parse scenario")
}

fn buttons() -> Vec<String> {
    ["left", "right", "middle", "back", "forward"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Distance-2 typo shapes (Levenshtein distance 2 against the
/// intended candidate — verified, not eyeballed):
/// - "spcae" vs "Space": adjacent transposition (a/c swapped)
/// - "middel" vs "middle": adjacent transposition at the tail
///
/// Both MUST still receive suggestions: the advertised cap of 2 is
/// inclusive. Transposition is the classic real-world keyboard-typo
/// shape a 2-cap exists to serve.
#[test]
fn distance_2_typos_still_receive_suggestions() {
    // Direct probes of the pinned function itself.
    let keys: Vec<String> = ["Space".to_string()].to_vec();
    assert_eq!(
        suggest_similar("spcae", &keys).as_deref(),
        Some("Space"),
        "distance-2 transposition 'spcae' -> 'Space' must still suggest \
         — the doc-comment cap of 2 is inclusive"
    );
    assert_eq!(
        suggest_similar("middel", &buttons()).as_deref(),
        Some("middle"),
        "distance-2 transposition 'middel' -> 'middle' must still suggest"
    );
    // And through the shipped error builders, where users actually
    // see it.
    let key_msg = unknown_key_error("spcae", Some(4));
    assert!(
        key_msg.contains("did you mean 'Space'"),
        "distance-2 key typo lost its suggestion: {key_msg}"
    );
    let button_msg = unknown_mouse_button_error("middel", None);
    assert!(
        button_msg.contains("did you mean 'middle'"),
        "distance-2 button typo lost its suggestion: {button_msg}"
    );
}

/// End-to-end: a distance-2 typo in an otherwise-valid scenario
/// still names the intended key in its rejection.
#[test]
fn distance_2_typo_scenario_error_names_intended_key() {
    let mut json = minimal_scenario("synthetic_keyboard");
    json["bot"]["key_presses"] =
        serde_json::json!([{ "frame": 0, "key": "spcae", "hold_frames": 1 }]);
    let s = parse(json);
    let err = validate_scenario(&s).unwrap_err().to_string();
    assert!(err.contains("did you mean 'Space'"), "{err}");
}

/// Beyond the cap: distance >= 3 must NOT suggest (the cap is 2,
/// not "anything similar") — pinning the OTHER side of the constant
/// so a widening (2 -> 3+) is caught too. "zzzce" vs "Space" is
/// distance 3 (three substitutions).
#[test]
fn distance_far_typos_do_not_receive_suggestions() {
    let keys: Vec<String> = ["Space".to_string()].to_vec();
    assert_eq!(
        suggest_similar("zzzce", &keys),
        None,
        "distance-3 typo must not suggest — the cap must stay AT 2, not widen"
    );
}

/// The distance-1 probe family, DIVERSIFIED (BN-m requirement 2):
/// not just the deletions the pre-existing pins happen to use, but
/// one probe per single-edit SHAPE — substitution, insertion,
/// deletion, and case-normalized mixed case — so a fix that only
/// repairs one edit class cannot pass the family by accident.
/// All four key probes are distance 1 from "Space" ("SpCaE" is
/// deliberately absent: lowercased it IS the distance-2 "spcae").
#[test]
fn distance_1_typo_family_covers_all_single_edit_shapes() {
    let keys: Vec<String> = ["Space".to_string()].to_vec();
    // Substitution: "kpace" (s -> k).
    assert_eq!(suggest_similar("kpace", &keys).as_deref(), Some("Space"));
    // Insertion: "spaace" (extra a).
    assert_eq!(suggest_similar("spaace", &keys).as_deref(), Some("Space"));
    // Deletion: "spce" (lost a) — the pre-existing pin's shape,
    // restated so the family is self-contained.
    assert_eq!(suggest_similar("spce", &keys).as_deref(), Some("Space"));
    // Case-normalized mixed case: "kPaCe" lowercases to "kpace",
    // still distance 1 — the suggestion must match regardless of
    // authored casing.
    assert_eq!(suggest_similar("kPaCe", &keys).as_deref(), Some("Space"));

    // Button side, same diversification:
    let buttons = buttons();
    // Substitution: "lift" (e -> i).
    assert_eq!(suggest_similar("lift", &buttons).as_deref(), Some("left"));
    // Insertion: "lleft" (leading l).
    assert_eq!(suggest_similar("lleft", &buttons).as_deref(), Some("left"));
    // Deletion: "lft".
    assert_eq!(suggest_similar("lft", &buttons).as_deref(), Some("left"));
}

/// The diversified distance-1 family through the shipped error
/// builders (user-visible surface, not just the internal function):
/// each shape must produce a "did you mean".
#[test]
fn distance_1_typo_family_visible_in_errors() {
    for typo in ["kpace", "spaace", "spce", "kPaCe"] {
        let msg = unknown_key_error(typo, Some(4));
        assert!(
            msg.contains("did you mean 'Space'"),
            "distance-1 typo {typo:?} lost its suggestion: {msg}"
        );
    }
    for typo in ["lift", "lleft", "lft"] {
        let msg = unknown_mouse_button_error(typo, None);
        assert!(
            msg.contains("did you mean 'left'"),
            "distance-1 button typo {typo:?} lost its suggestion: {msg}"
        );
    }
}
