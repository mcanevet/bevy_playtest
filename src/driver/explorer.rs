#[cfg(feature = "input-readers")]
use super::mouse::BeiKeySurface;
use crate::discovery::source_scan;
use bevy_ecs::prelude::*;

/// The prior-likelihood keyboard candidates: WASD, arrows, digits,
/// the navigation cluster, modifiers and common action letters, as
/// canonical `KeyCode` spellings accepted by `normalize_key_name`.
/// (KeyQ is absent for historical reasons: it was the control key of
/// the removed subprocess probe flow, which owned this list.)
pub(crate) const PRIOR_CANDIDATE_KEYS: &[&str] = &[
    // Movement cluster.
    "KeyW",
    "KeyA",
    "KeyS",
    "KeyD",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    // Digits (menu slots, debug keys, weapon select).
    "Digit0",
    "Digit1",
    "Digit2",
    "Digit3",
    "Digit4",
    "Digit5",
    "Digit6",
    "Digit7",
    "Digit8",
    "Digit9",
    // Navigation cluster.
    "Space",
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    // Modifiers.
    "ShiftLeft",
    "ControlLeft",
    "AltLeft",
    // Common action letters.
    "KeyE",
    "KeyF",
    "KeyR",
];

/// Explorer v2: one observed frame. The surface is built fresh EVERY
/// frame and its screen key fed to the reaction detector: a surface
/// cached over idle frames (warm-up, the idle gap) showed a screen
/// change late, as a SCREEN flip on a later no-input frame, and three
/// such flips made SCREEN self-changing, masking every later screen
/// reaction. The screen key needs the spatial providers, which are
/// most of a build, so the whole surface is rebuilt (most explorer
/// frames are inside a reaction window, which rebuilt every frame
/// already).
pub(super) fn explorer_observe_frame(
    world: &mut World,
    detector: &mut crate::input::reaction::ReactionDetector,
    frame: u64,
    ran_states: &[String],
    build: impl FnOnce(&World) -> crate::input::surface::ActionSurface,
) -> crate::input::surface::ActionSurface {
    let surface = build(world);
    detector.observe(frame, ran_states, surface.screen, world);
    surface
}

/// Explorer v2 key tiers: with a declared raw_surface that lists its
/// keys, authored keys are normalized to canonical names and nothing
/// else is added (blind and code empty — the declared surface narrows
/// what the bot may try). A raw_surface that omits `keys` narrows the
/// mouse buttons only: its keys are tiered as if undeclared (an omitted
/// list leaves the key tiers undeclared, which must not silently
/// replace the code and bound tiers). Without keys,
/// the blind tier is the
/// prior candidates plus the WASD/arrows backbone, and the code tier is
/// the scanned source keys, POISON_KEYS filtered and capped at
/// MAX_SCAN_KEYS, MOST-REFERENCED FIRST (the scanner ranks by
/// reference count before the cap, so a heavily used late-alphabet key
/// like `Space` survives).
pub(super) struct ExplorerTiers {
    authored: Vec<String>,
    code: Vec<String>,
    blind: Vec<String>,
    mouse_buttons: Vec<String>,
    /// A raw_surface was declared: `mouse_buttons` are the whole
    /// pointer surface ([`restrict_to_declared`]).
    declared: bool,
    /// It listed its keys too: `authored` is the whole key surface.
    keys_declared: bool,
    /// It listed its pads too: `pads` is the whole pad surface
    /// (canonical button/axis names). `None` keeps scanned/bound pads.
    pads: Option<Vec<String>>,
}

/// Normalize a declared pad name (button or axis) to its canonical
/// spelling. Returns `None` for unknown names.
fn normalize_pad_name(name: &str) -> Option<String> {
    if let Some(button) = crate::scenario::normalize_gamepad_button_name(name) {
        return Some(button.to_string());
    }
    crate::scenario::normalize_gamepad_axis_name(name).map(str::to_string)
}

pub(super) fn explorer_tiers(
    declared: Option<&crate::scenario::RawSurface>,
    want_code: bool,
    raw_scan: impl FnOnce() -> Vec<String>,
) -> ExplorerTiers {
    if let Some(surface) = declared.filter(|s| s.keys.is_none()) {
        let pads = surface
            .pads
            .as_ref()
            .map(|pads| pads.iter().filter_map(|p| normalize_pad_name(p)).collect());
        return ExplorerTiers {
            mouse_buttons: surface.mouse_buttons.clone(),
            declared: true,
            pads,
            ..explorer_tiers(None, want_code, raw_scan)
        };
    }
    if let Some(surface) = declared {
        let authored = surface
            .keys
            .as_ref()
            .into_iter()
            .flatten()
            .filter_map(|k| crate::scenario::normalize_key_name(k).map(str::to_string))
            .collect();
        let mouse_buttons = surface.mouse_buttons.clone();
        let pads = surface
            .pads
            .as_ref()
            .map(|pads| pads.iter().filter_map(|p| normalize_pad_name(p)).collect());
        return ExplorerTiers {
            authored,
            code: Vec::new(),
            blind: Vec::new(),
            mouse_buttons,
            declared: true,
            keys_declared: true,
            pads,
        };
    }
    let mut blind: Vec<String> = PRIOR_CANDIDATE_KEYS
        .iter()
        .filter(|k| !matches!(**k, "Escape" | "Tab"))
        .map(|k| k.to_string())
        .collect();
    for k in crate::scenario::BACKBONE_KEYS {
        if !blind.iter().any(|b| b == k) {
            blind.push(k.to_string());
        }
    }
    // The scan callback returns keys ALREADY ranked (most-referenced
    // first) by `source_scan::ranked_scan_keys`; the poison filter and
    // cap below stay as a belt-and-braces guard for other callers.
    let mut code: Vec<String> = if want_code { raw_scan() } else { Vec::new() };
    code.retain(|k| !source_scan::POISON_KEYS.contains(&k.as_str()));
    code.truncate(source_scan::MAX_SCAN_KEYS);
    blind.retain(|k| !code.contains(k));
    ExplorerTiers {
        authored: Vec::new(),
        code,
        blind,
        mouse_buttons: vec![
            "Left".to_string(),
            "Right".to_string(),
            "Middle".to_string(),
        ],
        declared: false,
        keys_declared: false,
        pads: None,
    }
}

/// Bound (enhanced input / Leafwing) keys the explorer may press,
/// POISON_KEYS filtered exactly like the code tier: a game binding
/// Escape or Tab usually binds it to quitting or leaving the screen,
/// which ends exploration instead of exploring.
fn explorer_bound_keys(mut bound: Vec<String>) -> Vec<String> {
    bound.retain(|k| !source_scan::POISON_KEYS.contains(&k.as_str()));
    bound
}

/// Chords whose members include no POISON_KEYS member, the filter
/// single keys get in the code and bound tiers: a chord holding Escape
/// or Tab leaves the screen as surely as the bare key.
fn explorer_poison_free_chords(mut chords: Vec<Vec<String>>) -> Vec<Vec<String>> {
    chords.retain(|c| {
        !c.iter()
            .any(|k| source_scan::POISON_KEYS.contains(&k.as_str()))
    });
    chords
}

/// The code-tier gamepad evidence of a source scan: its gamepad
/// buttons and axes. (The scan no longer detects chords — the
/// retired byte-level chord detector produced guesses with no
/// recorded catch; the declared binding readers still supply bound
/// chords on their own.) The surface builder normalizes, validates
/// and dedupes the pads.
pub(super) fn explorer_code_chords_pads(
    scan: &source_scan::SourceScanResult,
) -> ExplorerChordsPads {
    use crate::input::surface::PadInput;
    ExplorerChordsPads {
        chords: Vec::new(),
        pads: scan
            .gamepad_buttons
            .iter()
            .map(|b| (b.clone(), PadInput::Button))
            .chain(
                scan.gamepad_axes
                    .iter()
                    .map(|a| (a.clone(), PadInput::Axis)),
            )
            .collect(),
    }
}

/// The declared-tier chord and gamepad evidence of the input-manager
/// readers: Leafwing's complete chord groups and BEI's modded
/// keyboard bindings (modifiers plus the key) as chords, POISON_KEYS
/// filtered like bound keys; solo gamepad bindings of either as pads
/// (a pad button inside a chord does nothing pressed alone).
#[cfg(feature = "input-readers")]
pub(super) fn explorer_bound_chords_pads(
    lw: &[crate::discovery::lw::LwDeclaration],
    bei: &[crate::discovery::bei::BeiDeclaration],
) -> ExplorerChordsPads {
    use crate::input::surface::PadInput;
    let mut chords: Vec<Vec<String>> = lw.iter().filter_map(|r| r.chord_group.clone()).collect();
    let mut pads: Vec<(String, PadInput)> = lw
        .iter()
        .filter(|r| !r.chord && crate::discovery::lw::is_pad_row(r))
        .map(|r| (r.input.clone(), PadInput::Button))
        .collect();
    for b in bei.iter().flat_map(|row| row.bindings.iter()) {
        match (b.kind.as_str(), &b.canonical_key_name, &b.pad_name) {
            ("Keyboard", Some(key), _) if !b.mods.is_empty() => {
                let mut chord = b.mods.clone();
                chord.push(key.clone());
                chords.push(chord);
            }
            ("GamepadButton", _, Some(pad)) if b.mods.is_empty() => {
                pads.push((pad.clone(), PadInput::Button));
            }
            ("GamepadAxis", _, Some(pad)) if b.mods.is_empty() => {
                pads.push((pad.clone(), PadInput::Axis));
            }
            _ => {}
        }
    }
    ExplorerChordsPads {
        chords: explorer_poison_free_chords(chords),
        pads,
    }
}

/// Chord and gamepad evidence for one tier of the explorer surface.
#[derive(Default)]
pub(super) struct ExplorerChordsPads {
    chords: Vec<Vec<String>>,
    pads: Vec<(String, crate::input::surface::PadInput)>,
}

/// Build the explorer v2 action surface from the run-fixed key tiers
/// and the world's live bindings and learned archetypes, narrowed
/// to a declared raw_surface.
///
/// `code` is the run-fixed scan evidence for chords and pads,
/// `bound_extra` the input-manager readers' (declared tier).
pub(super) fn explorer_build_surface(
    world: &World,
    tiers: &ExplorerTiers,
    code: &ExplorerChordsPads,
    bound_extra: &ExplorerChordsPads,
    learned: &std::collections::BTreeSet<Vec<usize>>,
) -> crate::input::surface::ActionSurface {
    #[cfg(feature = "input-readers")]
    let bound: Vec<String> = explorer_bound_keys(
        world
            .get_resource::<BeiKeySurface>()
            .map(|b| b.keys.clone())
            .unwrap_or_default(),
    );
    #[cfg(not(feature = "input-readers"))]
    let bound: Vec<String> = explorer_bound_keys(Vec::new());
    let authored_pads: Vec<(String, crate::input::surface::PadInput)> = tiers
        .pads
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|name| {
            if let Some(b) = crate::scenario::normalize_gamepad_button_name(name) {
                Some((b.to_string(), crate::input::surface::PadInput::Button))
            } else {
                crate::scenario::normalize_gamepad_axis_name(name)
                    .map(|a| (a.to_string(), crate::input::surface::PadInput::Axis))
            }
        })
        .collect();
    let mut bound_pads = authored_pads;
    bound_pads.extend(bound_extra.pads.iter().cloned());
    let mut surface = crate::input::surface::build(
        world,
        &crate::input::surface::SurfaceInputs {
            keys: crate::input::surface::KeyEvidence {
                authored: &tiers.authored,
                bound: &bound,
                code: &tiers.code,
                blind: &tiers.blind,
                chords_bound: &bound_extra.chords,
                chords_code: &code.chords,
            },
            mouse_buttons: &tiers.mouse_buttons,
            learned,
            pads: crate::input::surface::PadEvidence {
                bound: &bound_pads,
                code: &code.pads,
            },
        },
    );
    if tiers.declared {
        restrict_to_declared(
            &mut surface,
            tiers.keys_declared.then_some(tiers.authored.as_slice()),
            &tiers.mouse_buttons,
            tiers.pads.as_deref(),
        );
    }
    surface
}

/// Under a declared raw_surface the scenario names everything the bot
/// may press: key candidates (bound ones included) survive only when
/// their key is declared, chords only when every member is (`keys` is
/// `None` when the surface omitted its keys: no key or chord is
/// dropped), pointer candidates (UI and on-screen
/// targets, blind clicks) only when their button is declared, and pad
/// candidates only when their button/axis name is declared (`pads` is
/// `None` when the surface omitted its pads: scanned/bound pads stay).
/// The screen key is left as built: it identifies the screen, not what
/// the bot may do on it.
fn restrict_to_declared(
    surface: &mut crate::input::surface::ActionSurface,
    keys: Option<&[String]>,
    mouse_buttons: &[String],
    pads: Option<&[String]>,
) {
    use crate::input::adapter::mouse_button_from_canonical;
    use crate::input::surface::Gesture;
    let buttons: Vec<_> = mouse_buttons
        .iter()
        .filter_map(|b| mouse_button_from_canonical(b))
        .collect();
    surface.candidates.retain(|c| match &c.gesture {
        Gesture::Key(key) => keys.is_none_or(|keys| keys.contains(key)),
        // A chord is declared only when every member is.
        Gesture::Keys(members) => keys.is_none_or(|keys| members.iter().all(|m| keys.contains(m))),
        Gesture::Click { button }
        | Gesture::Drag { button, .. }
        | Gesture::ShiftClick { button }
        | Gesture::CtrlDrag { button, .. } => {
            mouse_button_from_canonical(button).is_some_and(|b| buttons.contains(&b))
        }
        // Typing is declared by a text-input widget, not a raw key
        // allowlist entry.
        Gesture::Text(_) => true,
        Gesture::PadButton(button) => pads.is_none_or(|pads| pads.iter().any(|p| p == button)),
        Gesture::PadAxis { axis, .. } => pads.is_none_or(|pads| pads.iter().any(|p| p == axis)),
    });
}

/// Build the explorer v2 coverage summary from the run's bookkeeping:
/// `seen` maps candidate keys to their strongest evidence tier seen,
/// `tried`/`reacted` are the scheduler's key sets.
pub(super) fn explorer_coverage(
    places: usize,
    seen: &std::collections::BTreeMap<String, crate::input::surface::Evidence>,
    tried: &std::collections::BTreeSet<String>,
    reacted: &std::collections::BTreeSet<String>,
    tried_kinds: &std::collections::BTreeSet<&'static str>,
    confirmations: (usize, usize, usize),
) -> crate::state::CoverageSummary {
    use crate::input::surface::Evidence;
    use crate::state::{CoverageSummary, EvidenceCoverage, COVERAGE_NEVER_TRIED_CAP};

    let tiers = [
        Evidence::Declared,
        Evidence::Code,
        Evidence::Learned,
        Evidence::Hittable,
        Evidence::Blind,
    ];
    let mut by_evidence: Vec<EvidenceCoverage> = tiers
        .iter()
        .map(|tier| EvidenceCoverage {
            evidence: tier.name().to_string(),
            ..Default::default()
        })
        .collect();
    let mut never_tried_all: Vec<String> = Vec::new();
    let (mut seen_n, mut tried_n, mut reacted_n) = (0usize, 0usize, 0usize);
    for (key, evidence) in seen {
        seen_n += 1;
        let is_tried = tried.contains(key);
        let is_reacted = reacted.contains(key);
        if is_tried {
            tried_n += 1;
        }
        if is_reacted {
            reacted_n += 1;
        }
        if !is_tried {
            never_tried_all.push(key.clone());
        }
        let idx = tiers
            .iter()
            .position(|t| t == evidence)
            .unwrap_or(tiers.len() - 1);
        let row = &mut by_evidence[idx];
        row.seen += 1;
        if is_tried {
            row.tried += 1;
        }
        if is_reacted {
            row.reacted += 1;
        }
        if !is_tried {
            row.never_tried += 1;
        }
    }
    never_tried_all.sort();
    let never_tried: Vec<String> = never_tried_all
        .into_iter()
        .take(COVERAGE_NEVER_TRIED_CAP)
        .collect();
    let input_kinds_exercised: Vec<String> = crate::input::action::INPUT_KIND_NAMES
        .iter()
        .filter(|kind| tried_kinds.contains(**kind))
        .map(|kind| kind.to_string())
        .collect();
    let input_kinds_never_exercised: Vec<String> = crate::input::action::INPUT_KIND_NAMES
        .iter()
        .filter(|kind| !tried_kinds.contains(**kind))
        .map(|kind| kind.to_string())
        .collect();
    CoverageSummary {
        places_reached: places,
        candidates_seen: seen_n,
        candidates_tried: tried_n,
        candidates_reacted: reacted_n,
        candidates_never_tried: seen_n.saturating_sub(tried_n),
        by_evidence,
        never_tried,
        input_kinds_exercised,
        input_kinds_never_exercised,
        key_reactions_confirmed: confirmations.0,
        key_reactions_rejected: confirmations.1,
        key_reactions_unconfirmed: confirmations.2,
    }
}

/// One report `ActionEntry` per queue-delivered explorer action: the
/// ActionQueue log rendered in the same entry shape the
/// explorer action log uses (frame, source, action, details).
pub(super) fn explorer_action_entries(
    log: &[crate::input::deliver::ActionRecord],
) -> Vec<crate::state::ActionEntry> {
    log.iter()
        .map(|rec| {
            let (kind, detail): (&str, String) = match &rec.action {
                crate::input::action::Action::Keys { keys, hold } => {
                    ("key_press", format!("{} hold={hold}", keys.join("+")))
                }
                crate::input::action::Action::Click {
                    button,
                    at,
                    count,
                    hold,
                } => (
                    if *count > 1 { "double_click" } else { "click" },
                    format!(
                        "{button} at ({:.0},{:.0}) count={count} hold={hold}",
                        at[0], at[1]
                    ),
                ),
                crate::input::action::Action::Drag { button, .. } => ("drag", button.to_string()),
                crate::input::action::Action::ShiftClick {
                    button,
                    at,
                    count,
                    hold,
                } => (
                    "shift_click",
                    format!(
                        "{button} at ({:.0},{:.0}) count={count} hold={hold}",
                        at[0], at[1]
                    ),
                ),
                crate::input::action::Action::CtrlDrag { button, .. } => {
                    ("ctrl_drag", button.to_string())
                }
                crate::input::action::Action::Hover { .. } => ("hover", String::new()),
                crate::input::action::Action::Scroll { at, dx, dy } => (
                    "scroll",
                    format!("at ({:.0},{:.0}) dx={dx} dy={dy}", at[0], at[1]),
                ),
                crate::input::action::Action::PadConnect => ("pad_connect", String::new()),
                crate::input::action::Action::PadButton { button, hold } => {
                    ("pad_button", format!("{button} hold={hold}"))
                }
                crate::input::action::Action::PadAxis { axis, value, hold } => {
                    ("pad_axis", format!("{axis}={value} hold={hold}"))
                }
                crate::input::action::Action::Text { text } => ("text", text.clone()),
                crate::input::action::Action::Wait { frames } => {
                    ("wait", format!("{frames} frames"))
                }
            };
            let details = match &rec.error {
                Some(err) => format!("{detail} (rejected: {err})"),
                None => detail,
            };
            crate::state::ActionEntry {
                frame: rec.frame,
                source: "bot".to_string(),
                action: kind.to_string(),
                details: Some(details),
            }
        })
        .collect()
}
#[cfg(test)]
mod explorer_tiers_tests {
    use super::*;

    /// Every prior key is a canonical spelling and appears once.
    #[test]
    fn prior_candidate_keys_are_canonical_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for key in PRIOR_CANDIDATE_KEYS {
            assert_eq!(
                crate::scenario::normalize_key_name(key),
                Some(*key),
                "prior key '{key}' is not a canonical key name"
            );
            assert!(seen.insert(*key), "duplicate prior key {key}");
        }
        assert!(PRIOR_CANDIDATE_KEYS.len() >= 26);
    }
    use crate::driver::run::EMIT_WARMUP_FRAMES;
    use crate::scenario::{normalize_key_name, RawSurface};

    fn surface(keys: &[&str], buttons: &[&str]) -> RawSurface {
        RawSurface {
            keys: Some(keys.iter().map(|s| s.to_string()).collect()),
            mouse_buttons: buttons.iter().map(|s| s.to_string()).collect(),
            pads: None,
        }
    }

    #[test]
    fn an_explorer_surface_without_keys_keeps_its_code_tier() {
        let decl: RawSurface =
            serde_json::from_str(r#"{"mouse_buttons": ["Left"]}"#).expect("parses");
        assert!(decl.keys.is_none());
        let tiers = explorer_tiers(Some(&decl), true, || vec!["Space".to_string()]);
        assert_eq!(tiers.code, vec!["Space".to_string()], "code tier kept");
        assert!(
            tiers.authored.is_empty(),
            "the WASD default is not declared"
        );
        assert!(!tiers.blind.is_empty());
        assert_eq!(tiers.mouse_buttons, vec!["Left".to_string()]);
        assert!(tiers.declared && !tiers.keys_declared);
        // Bound keys survive: only the buttons are narrowed.
        use crate::input::surface::{ActionSurface, Candidate, Evidence, Gesture};
        let mut built = ActionSurface {
            candidates: vec![Candidate {
                gesture: Gesture::Key("KeyE".to_string()),
                evidence: Evidence::Declared,
                label: "key:KeyE".to_string(),
                archetype: None,
                entity: None,
                regions: Vec::new(),
            }],
            ..Default::default()
        };
        restrict_to_declared(&mut built, None, &tiers.mouse_buttons, None);
        assert_eq!(built.candidates.len(), 1);
        // Written back out, the keys stay omitted.
        let json = serde_json::to_string(&decl).expect("serializes");
        assert!(!json.contains("keys"), "{json}");
        // An explicit list is still the whole key surface.
        let listed: RawSurface =
            serde_json::from_str(r#"{"keys": ["KeyN"], "mouse_buttons": ["Left"]}"#)
                .expect("parses");
        assert!(listed.keys.is_some());
        let tiers = explorer_tiers(Some(&listed), true, || vec!["Space".to_string()]);
        assert!(tiers.code.is_empty() && tiers.keys_declared);
    }

    #[test]
    fn declared_surface_narrows_and_normalizes() {
        let decl = surface(&["w", "space", "KeyQ"], &["left"]);
        let tiers = explorer_tiers(Some(&decl), true, || vec!["KeyZ".to_string()]);
        assert_eq!(
            tiers.authored,
            vec![
                normalize_key_name("w").unwrap().to_string(),
                normalize_key_name("space").unwrap().to_string(),
                "KeyQ".to_string(),
            ],
            "short spellings normalize to canonical names"
        );
        assert!(
            tiers.blind.is_empty(),
            "a declared surface adds no blind keys"
        );
        assert!(tiers.code.is_empty(), "nor code-tier keys");
    }

    #[test]
    fn undeclared_surface_hides_poison_keys_and_caps_code_keys() {
        let scan_keys: Vec<String> = (0..40)
            .map(|i| format!("Key{}", (b'A' + (i % 26) as u8) as char))
            .collect();
        let mut raw = vec!["Escape".to_string(), "Tab".to_string()];
        raw.extend(scan_keys);
        let tiers = explorer_tiers(None, true, || raw);
        assert!(
            !tiers.code.iter().any(|k| k == "Escape" || k == "Tab"),
            "POISON_KEYS never enter the code tier: {:?}",
            tiers.code
        );
        assert!(tiers.code.len() <= source_scan::MAX_SCAN_KEYS);
        assert!(tiers.authored.is_empty());
        assert!(!tiers.blind.is_empty(), "blind stays for a bare surface");
        assert!(!tiers.blind.iter().any(|k| tiers.code.contains(k)));
    }

    #[test]
    fn code_tier_keeps_most_referenced_keys_before_the_cap() {
        // 30 distinct keys, Space most referenced — the alphabetical
        // unique_keys() cap dropped Space; the ranked tier keeps it.
        let mut hits = Vec::new();
        let mut add = |key: &str, n: usize| {
            for i in 0..n {
                hits.push(source_scan::SourceScanHit {
                    key: key.to_string(),
                    file: "t.rs".to_string(),
                    line: i as u32 + 1,
                    enclosing: None,
                });
            }
        };
        add("Space", 10);
        for c in 'A'..='Z' {
            add(&format!("Key{c}"), 1);
        }
        for c in ['A', 'B', 'C'] {
            add(&format!("Key{c}"), 1);
        }
        let result = source_scan::SourceScanResult {
            hits,
            ..Default::default()
        };
        assert!(
            result.unique_keys().len() > source_scan::MAX_SCAN_KEYS,
            "fixture exceeds the cap"
        );
        let tiers = explorer_tiers(None, true, || source_scan::ranked_scan_keys(&result));
        assert!(
            tiers.code.iter().any(|k| k == "Space"),
            "Space (most referenced) is kept: {:?}",
            tiers.code
        );
        assert_eq!(tiers.code.len(), source_scan::MAX_SCAN_KEYS);
    }

    #[test]
    fn a_declared_surface_keeps_only_its_keys_and_buttons() {
        use crate::input::surface::{ActionSurface, Candidate, Evidence, Gesture};
        let decl = surface(&["KeyN"], &[]);
        let tiers = explorer_tiers(Some(&decl), true, Vec::new);
        assert!(tiers.declared);
        // The game binds Escape (enhanced input): a poison key.
        let bound = explorer_bound_keys(vec!["Escape".to_string(), "KeyN".to_string()]);
        assert_eq!(bound, vec!["KeyN".to_string()], "POISON_KEYS never bind");
        let key = |name: &str| Candidate {
            gesture: Gesture::Key(name.to_string()),
            evidence: Evidence::Declared,
            label: format!("key:{name}"),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        let mut built = ActionSurface {
            candidates: vec![
                key("KeyN"),
                // Bound in the game, but not declared by the scenario.
                key("Escape"),
                key("KeyB"),
                // A declared UI button: no mouse button is declared.
                Candidate {
                    gesture: Gesture::Click {
                        button: "left".to_string(),
                    },
                    evidence: Evidence::Declared,
                    label: "Play".to_string(),
                    archetype: None,
                    entity: None,
                    regions: vec![bevy_math::Rect::new(0.0, 0.0, 10.0, 10.0)],
                },
            ],
            screen: 7,
            window: bevy_math::Vec2::new(1280.0, 720.0),
            pads: Default::default(),
        };
        restrict_to_declared(
            &mut built,
            Some(&tiers.authored),
            &tiers.mouse_buttons,
            None,
        );
        let labels: Vec<&str> = built.candidates.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["key:KeyN"]);
        assert_eq!(built.screen, 7, "the screen identity is untouched");
        // A declared button keeps its clicks, whatever its spelling.
        built.candidates.push(Candidate {
            gesture: Gesture::Click {
                button: "left".to_string(),
            },
            evidence: Evidence::Declared,
            label: "Play".to_string(),
            archetype: None,
            entity: None,
            regions: vec![bevy_math::Rect::new(0.0, 0.0, 10.0, 10.0)],
        });
        restrict_to_declared(
            &mut built,
            Some(&tiers.authored),
            &["Left".to_string()],
            None,
        );
        assert_eq!(built.candidates.len(), 2);
    }

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn an_explorer_surface_keeps_bound_chords_and_pads() {
        use crate::input::surface::{Evidence, PadInput};
        let tiers = explorer_tiers(None, true, Vec::new);
        let bound = ExplorerChordsPads {
            chords: vec![members(&["ControlLeft", "KeyS"])],
            pads: vec![("south".to_string(), PadInput::Button)],
        };
        let scan = source_scan::SourceScanResult {
            gamepad_axes: vec!["left_stick_x".to_string()],
            ..Default::default()
        };
        let code = explorer_code_chords_pads(&scan);
        let surface =
            explorer_build_surface(&World::new(), &tiers, &code, &bound, &Default::default());
        let chords: Vec<(String, Evidence)> = surface
            .keyed()
            .filter(|(key, _)| key.starts_with("keys:"))
            .map(|(key, c)| (key, c.evidence))
            .collect();
        assert_eq!(
            chords,
            vec![(
                "keys:ControlLeft+KeyS|keys:ControlLeft+KeyS|".to_string(),
                Evidence::Declared
            )],
            "only the bound chord survives; the code tier no longer guesses chords"
        );
        assert_eq!(
            surface.pads.declared,
            vec![("south".to_string(), PadInput::Button)]
        );
        assert_eq!(
            surface.pads.code,
            vec![("left_stick_x".to_string(), PadInput::Axis)]
        );
    }

    #[cfg(feature = "input-readers")]
    #[test]
    fn leafwing_chord_groups_and_solo_pads_are_bound_evidence() {
        use crate::discovery::lw::LwDeclaration;
        use crate::input::surface::PadInput;
        let row = |input: &str, kind: &str, group: Option<&[&str]>| LwDeclaration {
            action: "A".to_string(),
            input: input.to_string(),
            input_kind: kind.to_string(),
            chord: group.is_some(),
            chord_group: group.map(members),
            chord_raw_len: group.map_or(0, <[&str]>::len),
            action_map: "m::A".to_string(),
        };
        let lw = vec![
            row("ControlLeft", "KeyCode", Some(&["ControlLeft", "KeyS"])),
            row("KeyS", "KeyCode", Some(&["ControlLeft", "KeyS"])),
            row("ControlLeft", "KeyCode", Some(&["ControlLeft", "Tab"])),
            row("south", "GamepadButton", None),
            row("KeyW", "KeyCode", None),
        ];
        let got = explorer_bound_chords_pads(&lw, &[]);
        // One entry per member row: the surface builder dedupes them.
        assert_eq!(
            got.chords,
            vec![
                members(&["ControlLeft", "KeyS"]),
                members(&["ControlLeft", "KeyS"])
            ],
            "the Tab chord is poisoned"
        );
        assert_eq!(got.pads, vec![("south".to_string(), PadInput::Button)]);
    }

    #[test]
    fn a_declared_surface_narrows_pads_only_when_listed() {
        use crate::input::surface::{ActionSurface, Candidate, Evidence, Gesture};
        let pad = |gesture: Gesture, label: &str| Candidate {
            gesture,
            evidence: Evidence::Code,
            label: label.to_string(),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        let candidates = vec![
            pad(Gesture::PadButton("south".into()), "pad_button:south"),
            pad(Gesture::PadButton("start".into()), "pad_button:start"),
            pad(
                Gesture::PadAxis {
                    axis: "left_stick_x".into(),
                    value: 1.0,
                },
                "pad_axis:left_stick_x+",
            ),
        ];
        // An explicit pad list narrows pads to it.
        let mut built = ActionSurface {
            candidates: candidates.clone(),
            ..Default::default()
        };
        restrict_to_declared(&mut built, Some(&[]), &[], Some(&["south".to_string()]));
        let labels: Vec<&str> = built.candidates.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["pad_button:south"]);
        // Explicit empty pad list excludes all pads.
        let mut built = ActionSurface {
            candidates: candidates.clone(),
            ..Default::default()
        };
        restrict_to_declared(&mut built, Some(&[]), &[], Some(&[]));
        assert!(built.candidates.is_empty());
        // Omitted pad list keeps scanned/bound pads.
        let mut built = ActionSurface {
            candidates,
            ..Default::default()
        };
        restrict_to_declared(&mut built, Some(&[]), &[], None);
        assert_eq!(built.candidates.len(), 3);
    }

    #[test]
    fn a_declared_surface_drops_a_chord_with_an_undeclared_member() {
        use crate::input::surface::{ActionSurface, Candidate, Evidence, Gesture};
        let chord = |keys: &[&str]| Candidate {
            gesture: Gesture::Keys(members(keys)),
            evidence: Evidence::Declared,
            label: format!("keys:{}", keys.join("+")),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        let candidates = vec![
            chord(&["ControlLeft", "KeyS"]),
            chord(&["ControlLeft", "KeyZ"]),
        ];
        let mut built = ActionSurface {
            candidates: candidates.clone(),
            ..Default::default()
        };
        let declared = members(&["ControlLeft", "KeyS"]);
        restrict_to_declared(&mut built, Some(&declared), &[], None);
        let labels: Vec<&str> = built.candidates.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["keys:ControlLeft+KeyS"]);
        // Keys not declared: every chord stays.
        let mut built = ActionSurface {
            candidates,
            ..Default::default()
        };
        restrict_to_declared(&mut built, None, &[], None);
        assert_eq!(built.candidates.len(), 2);
    }

    #[test]
    fn a_screen_change_on_an_idle_frame_is_attributed_on_that_frame() {
        use crate::input::reaction::{ReactionBits, ReactionDetector};
        use crate::input::surface::ActionSurface;
        let mut world = World::new();
        let mut detector = ReactionDetector::default();
        // The screen changes at frame 100, an idle frame (no action in
        // flight); an action starts at frame 200 on the new screen.
        let screen_at = |frame: u64| if frame < 100 { 1 } else { 2 };
        let action_frame = 200;
        for frame in 0..260 {
            if frame == action_frame {
                detector.begin_action(
                    frame,
                    crate::input::action::Action::Keys {
                        keys: vec!["KeyA".to_string()],
                        hold: 1,
                    },
                    None,
                );
            }
            let surface =
                explorer_observe_frame(&mut world, &mut detector, frame, &[], |_| ActionSurface {
                    screen: screen_at(frame),
                    ..Default::default()
                });
            assert_eq!(surface.screen, screen_at(frame), "fresh every frame");
        }
        let record = detector
            .record_for(action_frame)
            .expect("the action's window closed");
        assert!(
            !record.changed.contains(ReactionBits::SCREEN),
            "the idle-frame screen change is not charged to the action: {record:?}"
        );
    }

    #[test]
    fn warmup_is_several_baseline_runs_long() {
        assert!(
            EMIT_WARMUP_FRAMES >= 3 * crate::input::reaction::BASELINE_LONG_RUN as u64,
            "warm-up {EMIT_WARMUP_FRAMES} must dwarf the {}-frame baseline run",
            crate::input::reaction::BASELINE_LONG_RUN
        );
    }
}
