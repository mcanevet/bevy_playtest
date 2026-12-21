//! The action surface: everything a player could do on the current
//! screen, with how strongly the game says it does something.
//!
//! [`build`] asks every evidence provider and merges what they find
//! into one list of [`Candidate`]s. Evidence strength, strongest first
//! ([`Evidence`]):
//!
//! - **declared**: the game says so: a widget, a hoverable `Pickable`,
//!   a pointer observer on the entity, an accessibility node, a
//!   binding in an input manager, or a key the scenario authored;
//! - **code**: a key named in the game's source;
//! - **learned**: an archetype seen reacting to clicks earlier in the
//!   run (proof of a reaction, so it outranks a mere hit);
//! - **hittable**: reachable without any declaration: visible laid-out
//!   UI nodes `ui_picking` hits (a global observer may react), and
//!   on-screen sprites and meshes, for games that hit-test the raw
//!   cursor (sprite picking itself needs `Pickable`). One candidate
//!   per archetype; each instance is a region;
//! - **blind**: keys tried on no evidence, clicks anywhere in the
//!   window.
//!
//! Spatial candidates carry their regions in logical window px (the
//! cursor's unit); [`Candidate::action`] aims the concrete [`Action`]
//! at a point inside one of them. A scheduler decides which candidate
//! to try, where, and how often.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use bevy_ecs::prelude::*;
use bevy_math::{Rect, Vec2};

use super::action::Action;
use super::adapter::{
    gamepad_axis_from_canonical, gamepad_button_from_canonical, keycode_from_canonical,
    mouse_button_from_canonical,
};

/// How strongly the game says a candidate does something. Ordered
/// strongest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Evidence {
    Declared,
    Code,
    Learned,
    Hittable,
    Blind,
}

impl Evidence {
    /// Report spelling of the evidence tier.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Code => "code",
            Self::Learned => "learned",
            Self::Hittable => "hittable",
            Self::Blind => "blind",
        }
    }
}

/// The kind of input a candidate stands for.
#[cfg_attr(
    not(feature = "takeover"),
    expect(
        dead_code,
        reason = "only the takeover UI provider constructs drags today"
    )
)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Press one key.
    Key(String),
    /// Press a chord: `keys` in order, modifiers first, held one
    /// frame and released in reverse order (the order
    /// [`Action::Keys`] compiles to). Members are canonical key
    /// names.
    Keys(Vec<String>),
    /// Click with `button` inside a region.
    Click { button: String },
    /// Drag with `button` from inside a region to `to` (logical px),
    /// or, with no destination, a quarter of the window toward its
    /// center.
    Drag { button: String, to: Option<Vec2> },
    /// Shift-click with `button` inside a region.
    ShiftClick { button: String },
    /// Ctrl-drag with `button` from inside a region to `to` (logical
    /// px), or toward the window center like [`Gesture::Drag`].
    CtrlDrag { button: String, to: Option<Vec2> },
    /// Type a short text probe into the focused text input.
    Text(String),
    /// Press one gamepad button (canonical name, e.g. `south`).
    PadButton(String),
    /// Deflect one gamepad axis to full positive (`+1.0`) or negative
    /// (`-1.0`; canonical axis name, e.g. `left_stick_x`, plus the
    /// signed value). Both directions are separate candidates so a game
    /// reacting only to one side is explored.
    PadAxis { axis: String, value: f32 },
}

/// One thing a player could do on this screen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) gesture: Gesture,
    pub(crate) evidence: Evidence,
    /// Human-readable name: the widget's label, its role, or what the
    /// provider saw (`node`, `sprite`, `key:KeyA`).
    pub(crate) label: String,
    /// The entities' archetype (run-stable component ids), for
    /// grouped spatial candidates.
    pub(crate) archetype: Option<Vec<usize>>,
    /// The one entity it stands for (a declared widget, UI node,
    /// sprite or mesh), its copy identity: `None` for keys, blind
    /// clicks and archetype groups.
    pub(crate) entity: Option<Entity>,
    /// Where it can be aimed, in logical window px: one rect per
    /// instance. Empty for keys.
    pub(crate) regions: Vec<Rect>,
}

/// Points along a drag path, start and end included.
const DRAG_POINTS: usize = 8;

/// Short text probe offered by a declared text-input widget. Letters
/// only so it compiles through the US-layout action writer, and short
/// so the probe costs a handful of frames.
pub(crate) const TEXT_PROBE: &str = "test";

impl Candidate {
    /// The archetype a reaction to this candidate teaches: a click's
    /// grouped archetype (keys and drags teach none — the learned
    /// tier ranks click targets).
    pub(crate) fn learnable_archetype(&self) -> Option<&Vec<usize>> {
        match self.gesture {
            Gesture::Click { .. } => self.archetype.as_ref(),
            _ => None,
        }
    }

    /// The concrete action aimed at `frac` (0..=1 on each axis) inside
    /// region `region` (clamped to the last region). `window` is the
    /// logical window size, for destination-less drags.
    pub(crate) fn action(&self, region: usize, frac: Vec2, window: Vec2) -> Action {
        let at = self
            .regions
            .get(region.min(self.regions.len().saturating_sub(1)))
            // Strictly inside: picking excludes a node's edges, and
            // touching tiles share theirs.
            .map(|r| r.min + r.size() * (0.01 + 0.98 * frac.clamp(Vec2::ZERO, Vec2::ONE)))
            .unwrap_or(window * 0.5);
        match &self.gesture {
            Gesture::Key(key) => Action::Keys {
                keys: vec![key.clone()],
                hold: 1,
            },
            Gesture::Keys(keys) => Action::Keys {
                keys: keys.clone(),
                hold: 1,
            },
            Gesture::Click { button } => Action::Click {
                button: button.clone(),
                at: at.into(),
                count: 1,
                hold: 1,
            },
            Gesture::Drag { button, to } => {
                let to = drag_destination(*to, at, window);
                Action::Drag {
                    button: button.clone(),
                    path: drag_path(at, to),
                }
            }
            Gesture::ShiftClick { button } => Action::ShiftClick {
                button: button.clone(),
                at: at.into(),
                count: 1,
                hold: 1,
            },
            Gesture::CtrlDrag { button, to } => {
                let to = drag_destination(*to, at, window);
                let path = drag_path(at, to);
                Action::CtrlDrag {
                    button: button.clone(),
                    path,
                }
            }
            Gesture::Text(text) => Action::Text { text: text.clone() },
            Gesture::PadButton(button) => Action::PadButton {
                button: button.clone(),
                hold: 1,
            },
            Gesture::PadAxis { axis, value } => Action::PadAxis {
                axis: axis.clone(),
                value: *value,
                hold: 1,
            },
        }
    }
}

/// The endpoint of a drag from `at`: its explicit destination or a
/// quarter of the window toward the center.
fn drag_destination(to: Option<Vec2>, at: Vec2, window: Vec2) -> Vec2 {
    to.unwrap_or_else(|| {
        let toward = window * 0.5 - at;
        if toward.length() < 1.0 {
            at + Vec2::new(window.x * 0.25, 0.0)
        } else {
            at + toward.normalize() * window.min_element() * 0.25
        }
    })
}

/// Points along a drag from `at` to `to`, endpoints included.
fn drag_path(at: Vec2, to: Vec2) -> Vec<[f32; 2]> {
    (0..DRAG_POINTS)
        .map(|i| at.lerp(to, i as f32 / (DRAG_POINTS - 1) as f32).into())
        .collect()
}

impl ActionSurface {
    /// Stable identity of a candidate without an entity across
    /// rebuilds: gesture, digit-free label, archetype; copies sharing
    /// that base are told apart by their entity or where they are
    /// ([`ActionSurface::unique_keys`]: three unlabeled widgets all
    /// labeled "button" would otherwise share one key and only the
    /// first would ever be tried). Digits are stripped like
    /// `screen_key` does (a "Buy (12 gold)" label must not become a new
    /// key at 11 gold), and drag destinations are rounded to whole
    /// pixels rather than Debug-printed as floats. An archetype group
    /// leaves its label out: the archetype is its identity, and the
    /// providers relabel a group when it is learned ("node" becomes
    /// "learned" right after its first reaction).
    fn base_key(candidate: &Candidate) -> String {
        let gesture = match &candidate.gesture {
            Gesture::Key(k) => format!("key:{k}"),
            // Members are normalized at construction (modifiers
            // first, stable order), so one chord has one key.
            Gesture::Keys(keys) => format!("keys:{}", keys.join("+")),
            Gesture::Click { button } => format!("click:{button}"),
            Gesture::Drag { button, to } => match to {
                Some(to) => format!(
                    "drag:{button}:{}:{}",
                    to[0].round() as i32,
                    to[1].round() as i32
                ),
                None => format!("drag:{button}:all"),
            },
            Gesture::ShiftClick { button } => format!("shift_click:{button}"),
            Gesture::CtrlDrag { button, to } => match to {
                Some(to) => format!(
                    "ctrl_drag:{button}:{}:{}",
                    to[0].round() as i32,
                    to[1].round() as i32
                ),
                None => format!("ctrl_drag:{button}:all"),
            },
            Gesture::Text(text) => format!("text:{text}"),
            Gesture::PadButton(button) => format!("pad_button:{button}"),
            Gesture::PadAxis { axis, value } => format!("pad_axis:{axis}{}", axis_suffix(*value)),
        };
        let label: String = if candidate.archetype.is_some() {
            String::new()
        } else {
            candidate
                .label
                .chars()
                .filter(|ch| !ch.is_ascii_digit())
                .collect()
        };
        let archetype = match &candidate.archetype {
            Some(key) => format!("{key:?}"),
            None => String::new(),
        };
        format!("{gesture}|{label}|{archetype}")
    }

    /// The key of a candidate standing for one entity: its gesture
    /// kind and button plus the entity (`click:left#e12v1`), nothing
    /// else. A widget's label, components and drag destination change
    /// exactly when it reacts (Selected, "Play" to "Pause", a moved
    /// card); keying on them would forget the reaction and drop its
    /// revisit. The entity alone names it: a lone widget keeps its key
    /// when a twin spawns, and a moving one keeps it wherever it goes.
    fn entity_key(candidate: &Candidate, entity: Entity) -> String {
        match &candidate.gesture {
            Gesture::Key(k) => format!("key:{k}#e{entity}"),
            Gesture::Keys(keys) => format!("keys:{}#e{entity}", keys.join("+")),
            Gesture::Click { button } => format!("click:{button}#e{entity}"),
            Gesture::Drag { button, .. } => format!("drag:{button}#e{entity}"),
            Gesture::ShiftClick { button } => format!("shift_click:{button}#e{entity}"),
            Gesture::CtrlDrag { button, .. } => format!("ctrl_drag:{button}#e{entity}"),
            Gesture::Text(text) => format!("text:{text}#e{entity}"),
            Gesture::PadButton(button) => format!("pad_button:{button}#e{entity}"),
            Gesture::PadAxis { axis, value } => {
                format!("pad_axis:{axis}{}#e{entity}", axis_suffix(*value))
            }
        }
    }

    /// Unique keys for every candidate, in surface order.
    ///
    /// Entity-backed candidates are keyed by [`Self::entity_key`].
    /// Numbering copies by surface position, or naming them by where
    /// they are, handed state and queued work to another widget (or
    /// lost it) whenever copies despawned, reordered or moved.
    ///
    /// Without an entity, a lone base is its own key and copies sharing
    /// it fall back to their coarse position ([`copy_suffix`]); copies
    /// in one grid cell get a counter within it.
    fn unique_keys(candidates: &[Candidate]) -> Vec<String> {
        let bases: Vec<String> = candidates.iter().map(Self::base_key).collect();
        let mut copies: BTreeMap<&str, u32> = BTreeMap::new();
        for base in &bases {
            *copies.entry(base.as_str()).or_insert(0) += 1;
        }
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        candidates
            .iter()
            .zip(&bases)
            .map(|(c, base)| {
                let key = match c.entity {
                    Some(entity) => Self::entity_key(c, entity),
                    None if copies[base.as_str()] == 1 => return base.clone(),
                    None => format!("{base}#{}", copy_suffix(c)),
                };
                let n = seen.entry(key.clone()).or_insert(0);
                *n += 1;
                if *n == 1 {
                    key
                } else {
                    format!("{key}#{}", *n - 1)
                }
            })
            .collect()
    }

    /// Every candidate with its unique stable key, in surface order.
    pub(crate) fn keyed(&self) -> impl Iterator<Item = (String, &Candidate)> + '_ {
        let keys = Self::unique_keys(&self.candidates);
        keys.into_iter().zip(self.candidates.iter())
    }

    /// The candidate with this key, if it is on the surface.
    pub(crate) fn by_key(&self, key: &str) -> Option<&Candidate> {
        Self::unique_keys(&self.candidates)
            .into_iter()
            .position(|k| k == key)
            .map(|i| &self.candidates[i])
    }
}

/// Grid of the coarse position naming a candidate's copies, in
/// logical px: layout jitter below it does not rename a copy.
const COPY_GRID: f32 = 16.0;

/// Where a copy without an entity is: its first region's centre snapped to the
/// [`COPY_GRID`] (`x,y` in px), or `-` for a copy with no region.
fn copy_suffix(candidate: &Candidate) -> String {
    match candidate.regions.first() {
        Some(r) => {
            let c = (r.center() / COPY_GRID).round() * COPY_GRID;
            format!("{},{}", c.x as i32, c.y as i32)
        }
        None => "-".to_string(),
    }
}

/// Keys from every source, by evidence.
#[derive(Default)]
pub(crate) struct KeyEvidence<'a> {
    /// Authored by the scenario (`raw_surface.keys`): declared.
    pub(crate) authored: &'a [String],
    /// Bound in an input manager (Leafwing, enhanced input): declared.
    pub(crate) bound: &'a [String],
    /// Named in the game's source: code.
    pub(crate) code: &'a [String],
    /// Tried on no evidence: blind.
    pub(crate) blind: &'a [String],
    /// Chords bound in an input manager: declared. Each chord is
    /// canonical key names, modifiers first.
    pub(crate) chords_bound: &'a [Vec<String>],
    /// Chords the source scan found (a modifier pressed together
    /// with another key): code.
    pub(crate) chords_code: &'a [Vec<String>],
}

/// Gamepad evidence, by source: declared (bound in an input manager)
/// and code (named in the game's source) tiers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PadEvidence<'a> {
    /// Buttons and axes bound in an input manager (Leafwing,
    /// enhanced input): declared. Canonical names (`south`,
    /// `left_stick_x`).
    pub(crate) bound: &'a [(String, PadInput)],
    /// Buttons and axes named in the game's source: code.
    pub(crate) code: &'a [(String, PadInput)],
}

/// Which pad input a name stands for; the name itself carries the
/// identity (a button and an axis never share a name).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PadInput {
    Button,
    Axis,
}

/// Gamepad evidence collected from every provider, by tier: the
/// same rules single keys follow (strongest evidence wins, one row
/// per (name, kind)).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PadNames {
    /// Buttons and axes bound in an input manager: declared tier.
    pub(crate) declared: Vec<(String, PadInput)>,
    /// Buttons and axes named in the game's source: code tier.
    pub(crate) code: Vec<(String, PadInput)>,
}

/// Merge pad evidence into [`PadNames`]: one row per (name, kind)
/// at the strongest tier that mentions it.
fn pad_candidates(evidence: &PadEvidence) -> PadNames {
    let mut seen = BTreeSet::new();
    let mut out = PadNames::default();
    for (names, tier) in [
        (&evidence.bound, &mut out.declared),
        (&evidence.code, &mut out.code),
    ] {
        for (name, kind) in names.iter() {
            if seen.insert((name.as_str(), *kind)) {
                tier.push((name.clone(), *kind));
            }
        }
    }
    out
}

/// What the providers need besides the world.
pub(crate) struct SurfaceInputs<'a> {
    pub(crate) keys: KeyEvidence<'a>,
    /// Mouse buttons blind clicks may use (`raw_surface.mouse_buttons`).
    pub(crate) mouse_buttons: &'a [String],
    /// Archetypes that reacted to clicks earlier in the run.
    #[cfg_attr(
        not(feature = "takeover"),
        expect(
            dead_code,
            reason = "only the takeover providers read the learned archetypes"
        )
    )]
    pub(crate) learned: &'a BTreeSet<Vec<usize>>,
    /// Gamepad evidence by tier.
    pub(crate) pads: PadEvidence<'a>,
}

/// Everything a player could do on the current screen.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ActionSurface {
    /// Strongest evidence first; within a tier, in provider order.
    pub(crate) candidates: Vec<Candidate>,
    /// Identifies the screen: a hash of its spatial candidates
    /// (labels of declared ones, archetypes of the rest). Equal on
    /// screens offering the same targets; stable within a run.
    pub(crate) screen: u64,
    /// Logical window size the regions live in.
    pub(crate) window: Vec2,
    /// Gamepad evidence by tier, strongest first.
    pub(crate) pads: PadNames,
}

/// The primary window's logical size and scale factor, or the default
/// window's when there is none.
fn window_metrics(world: &World) -> (Vec2, f32) {
    let window =
        QueryState::<&bevy_window::Window, With<bevy_window::PrimaryWindow>>::try_new(world)
            .and_then(|mut q| q.single(world).ok().cloned())
            .unwrap_or_default();
    (
        Vec2::new(window.width(), window.height()),
        window.scale_factor(),
    )
}

/// Build the action surface of the current screen.
pub(crate) fn build(world: &World, inputs: &SurfaceInputs) -> ActionSurface {
    let (window, scale) = window_metrics(world);
    let mut candidates = Vec::new();
    #[cfg(feature = "takeover")]
    {
        let declared = |name: &str| {
            inputs.keys.authored.iter().any(|k| k == name)
                || inputs.keys.bound.iter().any(|k| k == name)
        };
        let modifiers = ModifierGestures {
            shift_click: declared("ShiftLeft"),
            ctrl_drag: declared("ControlLeft"),
        };
        let off_ui = ui_candidates(
            world,
            inputs.learned,
            window,
            scale,
            modifiers,
            &mut candidates,
        );
        on_screen_candidates(
            world,
            &off_ui,
            inputs.learned,
            window,
            scale,
            modifiers,
            &mut candidates,
        );
    }
    #[cfg(not(feature = "takeover"))]
    let _ = scale;
    key_candidates(&inputs.keys, &mut candidates);
    chord_candidates(&inputs.keys, &mut candidates);
    let pads = pad_candidates(&inputs.pads);
    pad_candidates_from_names(&pads, &mut candidates);
    blind_clicks(inputs.mouse_buttons, window, &mut candidates);
    // Stable: provider order is kept within a tier.
    candidates.sort_by_key(|c| c.evidence);
    let screen = screen_key(&candidates);
    ActionSurface {
        candidates,
        screen,
        window,
        pads,
    }
}

/// One blind click per mouse button, anywhere in the window. Unknown
/// names are dropped; names of one button (`left`, `Left`) count once.
fn blind_clicks(buttons: &[String], window: Vec2, out: &mut Vec<Candidate>) {
    let mut seen = Vec::new();
    for name in buttons {
        let Some(button) = mouse_button_from_canonical(name) else {
            continue;
        };
        if seen.contains(&button) {
            continue;
        }
        seen.push(button);
        out.push(Candidate {
            gesture: Gesture::Click {
                button: name.clone(),
            },
            evidence: Evidence::Blind,
            label: format!("anywhere:{name}"),
            archetype: None,
            entity: None,
            regions: vec![Rect::from_corners(Vec2::ZERO, window)],
        });
    }
}

/// One key candidate per key, at the strongest evidence any source
/// gives it. Unknown key names are dropped (they could not compile).
fn key_candidates(keys: &KeyEvidence, out: &mut Vec<Candidate>) {
    let mut seen = BTreeSet::new();
    let tiers = [
        (keys.authored, Evidence::Declared),
        (keys.bound, Evidence::Declared),
        (keys.code, Evidence::Code),
        (keys.blind, Evidence::Blind),
    ];
    for (names, evidence) in tiers {
        for name in names {
            if keycode_from_canonical(name).is_none() || !seen.insert(name.as_str()) {
                continue;
            }
            out.push(Candidate {
                gesture: Gesture::Key(name.clone()),
                evidence,
                label: format!("key:{name}"),
                archetype: None,
                entity: None,
                regions: Vec::new(),
            });
        }
    }
}

/// One gamepad button candidate per name, and TWO axis candidates per
/// axis (`+1.0` and `-1.0`), in [`PadNames`], at its tier: declared
/// first, then code. Unknown names are dropped (they could not
/// compile). Pad candidates are non-spatial like keys: no regions, not
/// filtered by the screen, progress kept across screen changes.
fn axis_suffix(value: f32) -> &'static str {
    if value < 0.0 {
        "-"
    } else {
        "+"
    }
}
fn pad_candidates_from_names(pads: &PadNames, out: &mut Vec<Candidate>) {
    let mut seen = BTreeSet::new();
    let tiers = [
        (&pads.declared, Evidence::Declared),
        (&pads.code, Evidence::Code),
    ];
    for (names, evidence) in tiers {
        for (name, kind) in names {
            if !seen.insert((name.as_str(), *kind)) {
                continue;
            }
            let (gesture, label) = match kind {
                PadInput::Button => {
                    if gamepad_button_from_canonical(name).is_none() {
                        continue;
                    }
                    (
                        Gesture::PadButton(name.clone()),
                        format!("pad_button:{name}"),
                    )
                }
                PadInput::Axis => {
                    if gamepad_axis_from_canonical(name).is_none() {
                        continue;
                    }
                    // Both directions are candidates: a game may react
                    // only to the negative deflection.
                    for (value, suffix) in [(1.0, "+"), (-1.0, "-")] {
                        out.push(Candidate {
                            gesture: Gesture::PadAxis {
                                axis: name.clone(),
                                value,
                            },
                            evidence,
                            label: format!("pad_axis:{name}{suffix}"),
                            archetype: None,
                            entity: None,
                            regions: Vec::new(),
                        });
                    }
                    continue;
                }
            };
            out.push(Candidate {
                gesture,
                evidence,
                label,
                archetype: None,
                entity: None,
                regions: Vec::new(),
            });
        }
    }
}

/// One chord candidate per chord, at the strongest evidence any
/// source gives it. Unknown member names drop the whole chord (it
/// could not compile), and so does a chord with fewer than two
/// DISTINCT members. A DECLARED all-modifier chord (BEI `ShiftLeft +
/// CONTROL`, LW `modified(Control, Shift)`) is tried — it compiles to
/// `Action::Keys` fine — while the same shape from the CODE tier
/// (a text-scan guess) is dropped: a bare modifier pile with nothing
/// to pair it with is not evidence enough to guess. A chord competes
/// with the single keys on its own identity only: pressing `KeyS`
/// alone is a different action from `ControlLeft`+`KeyS`. Member
/// lists are normalized first (modifiers, stable order, then the
/// keys), so the same chord arriving in different orders from
/// different producers — a binding reader keeps binding order, the
/// scan keeps source order — dedupes to ONE candidate.
fn chord_candidates(keys: &KeyEvidence, out: &mut Vec<Candidate>) {
    let mut seen = BTreeSet::new();
    let tiers = [
        (keys.chords_bound, Evidence::Declared, false),
        (keys.chords_code, Evidence::Code, true),
    ];
    for (chords, evidence, is_code_guess) in tiers {
        for keys in chords {
            let keys = crate::scenario::normalize_chord_members(keys);
            if keys.len() < 2
                || keys.iter().any(|k| keycode_from_canonical(k).is_none())
                || (is_code_guess && keys.iter().all(|k| is_modifier(k)))
                || !seen.insert(keys.clone())
            {
                continue;
            }
            out.push(Candidate {
                gesture: Gesture::Keys(keys.clone()),
                evidence,
                label: format!("keys:{}", keys.join("+")),
                archetype: None,
                entity: None,
                regions: Vec::new(),
            });
        }
    }
}

/// Whether `name` is a modifier key ([`compile`]'s chord convention:
/// modifiers first). Unknown names are not modifiers — a chord's
/// members decide their own order.
fn is_modifier(name: &str) -> bool {
    crate::scenario::is_chord_modifier(name)
}

/// The screen's identity: spatial candidates only (the key pool does
/// not change with the screen). Grouped candidates count by archetype
/// alone, so learning one does not change the screen; digits are
/// stripped from labels so a counter or score in a label does not make
/// every frame a new screen. Parts form a set, not a count: a list
/// growing a row or a card spawning is the same screen (each flip
/// restarts every click's first pass). Copies coming and going are
/// handled by their own keys instead: entity-backed identity, and
/// work for a vanished candidate is dropped at emission.
fn screen_key(candidates: &[Candidate]) -> u64 {
    let parts: BTreeSet<String> = candidates
        .iter()
        .filter(|c| !c.regions.is_empty() && c.evidence != Evidence::Blind)
        .map(|c| match (&c.archetype, c.evidence) {
            (Some(key), Evidence::Hittable | Evidence::Learned) => format!("archetype:{key:?}"),
            _ => c.label.chars().filter(|ch| !ch.is_ascii_digit()).collect(),
        })
        .collect();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// Spatial candidates grouped by archetype, in first-seen order.
#[cfg_attr(
    not(feature = "takeover"),
    expect(
        dead_code,
        reason = "only the on-screen provider groups spatial candidates"
    )
)]
#[derive(Default)]
struct Groups {
    order: Vec<Candidate>,
    index: BTreeMap<(String, Vec<usize>), usize>,
}

impl Groups {
    #[cfg_attr(
        not(feature = "takeover"),
        expect(
            dead_code,
            reason = "only the on-screen provider groups spatial candidates"
        )
    )]
    fn add(&mut self, label: &str, key: Vec<usize>, region: Rect, make: impl Fn() -> Gesture) {
        let slot = (label.to_string(), key.clone());
        if let Some(&i) = self.index.get(&slot) {
            self.order[i].regions.push(region);
            return;
        }
        self.index.insert(slot, self.order.len());
        self.order.push(Candidate {
            gesture: make(),
            evidence: Evidence::Hittable,
            label: label.to_string(),
            archetype: Some(key),
            entity: None,
            regions: vec![region],
        });
    }
}

#[cfg_attr(
    not(feature = "takeover"),
    expect(
        dead_code,
        reason = "only the takeover providers make click candidates"
    )
)]
fn left_click() -> Gesture {
    Gesture::Click {
        button: "left".into(),
    }
}

/// A physical-px rect in logical px, clipped to the window; `None`
/// when nothing of it is inside.
#[cfg(feature = "takeover")]
fn on_window(rect: crate::discovery::ui_surface::Rect, scale: f32, window: Vec2) -> Option<Rect> {
    let r = Rect::from_corners(rect.min / scale, rect.max / scale)
        .intersect(Rect::from_corners(Vec2::ZERO, window));
    (!r.is_empty()).then_some(r)
}

/// Background-sized: covers more than half the window. A full-screen
/// panel is hit by every click anyway, and aiming at it wastes tries.
#[cfg(feature = "takeover")]
fn is_backdrop(rect: Rect, window: Vec2) -> bool {
    rect.size().x * rect.size().y > 0.5 * window.x * window.y
}

/// Clipped out by an ancestor (a scrolled-away list item): the test
/// `ui_picking` applies, at the node's center.
#[cfg(feature = "takeover")]
fn clipped_out(world: &World, entity: Entity) -> bool {
    match (
        world.get::<bevy_ui::CalculatedClip>(entity),
        world.get::<bevy_ui::UiGlobalTransform>(entity),
    ) {
        (Some(clip), Some(transform)) => !clip.contains_point(transform.affine().translation),
        _ => false,
    }
}

/// Declared targets that are not laid-out UI nodes (a pointer observer
/// on a sprite): the on-screen provider gives them geometry.
#[cfg(feature = "takeover")]
#[derive(Default)]
struct OffUi {
    /// Label, whether a click does something, whether it drags.
    targets: std::collections::HashMap<Entity, (String, bool, bool)>,
    /// Declared but disabled: not a target, not even a hittable one.
    disabled: std::collections::HashSet<Entity>,
    /// Drop targets (drag destinations for world-space drags).
    drops: std::collections::HashSet<Entity>,
}

/// Whether a UI node's target camera draws to the primary window
/// (UI rendered to a texture or another window is not under the
/// cursor). Unknown when the node has no target camera: kept.
#[cfg(feature = "takeover")]
fn ui_on_primary(world: &World, entity: Entity) -> bool {
    world
        .get::<bevy_ui::ComputedUiTargetCamera>(entity)
        .and_then(bevy_ui::ComputedUiTargetCamera::get)
        .is_none_or(|camera| renders_to_primary_window(world, camera))
}

/// Modifier gestures the declared inputs unlock: generated only for
/// discovered declared targets, never sprayed across blind or hittable
/// candidates.
#[cfg(feature = "takeover")]
#[derive(Clone, Copy, Default)]
struct ModifierGestures {
    shift_click: bool,
    ctrl_drag: bool,
}

/// Declared and learned UI targets (from the UI surface), then the
/// hittable nodes nothing declared. Returns the declared targets that
/// have no UI geometry.
#[cfg(feature = "takeover")]
fn ui_candidates(
    world: &World,
    learned: &BTreeSet<Vec<usize>>,
    window: Vec2,
    scale: f32,
    modifiers: ModifierGestures,
    out: &mut Vec<Candidate>,
) -> OffUi {
    use crate::discovery::ui_surface::{
        archetype_key, click_observers, enumerate_ui_with, is_visible_sized_node,
        node_window_geometry, InteractableKind, WidgetRole,
    };
    use std::collections::HashSet;

    let ui = enumerate_ui_with(world, learned);
    let clickers = click_observers(world);
    // A click does something: a widget, pickable, focusable or
    // accessible node, or a click observer (a drop-only observer
    // waits for a drag, not a click).
    let clickable = |t: &crate::discovery::ui_surface::Interactable| {
        clickers.contains(&t.entity)
            || t.kinds.iter().any(|k| {
                matches!(
                    k,
                    InteractableKind::Widget
                        | InteractableKind::Pickable
                        | InteractableKind::Focusable
                        | InteractableKind::Accessible
                )
            })
    };
    let click_through = |e: Entity| {
        world
            .get::<bevy_picking::Pickable>(e)
            .is_some_and(|p| !p.is_hoverable)
    };
    let mut off_ui = OffUi::default();
    let mut learned_groups = Groups::default();
    let mut learned_nodes: Vec<(Entity, Rect)> = Vec::new();
    // Declared click candidates whose descendants' clicks bubble to
    // them (not containers): those descendants are no extra targets.
    let mut hiding: HashSet<Entity> = HashSet::new();
    // Interactables already accounted for (a Declared click, a learned
    // node, disabled or click-through): the hittable pass skips them;
    // the rest (drop-only nodes) stay hittable.
    let mut accounted: HashSet<Entity> = HashSet::new();
    for target in &ui.interactables {
        let has_node = world.get::<bevy_ui::ComputedNode>(target.entity).is_some();
        if target.disabled || click_through(target.entity) {
            accounted.insert(target.entity);
            if !has_node {
                off_ui.disabled.insert(target.entity);
            } else if target.disabled {
                // A disabled target's label or icon is no way around it.
                hiding.insert(target.entity);
            }
            continue;
        }
        let draggable = target.kinds.contains(&InteractableKind::Draggable);
        let label = target
            .label
            .clone()
            .unwrap_or_else(|| target.role.as_str().to_string());
        let Some(rect) = target.rect else {
            if !has_node {
                // On a world entity `Pickable` only enables picking: a
                // click needs a click observer (or a widget, focus or
                // accessibility declaration).
                let world_clickable = clickers.contains(&target.entity)
                    || target.kinds.iter().any(|k| {
                        matches!(
                            k,
                            InteractableKind::Widget
                                | InteractableKind::Focusable
                                | InteractableKind::Accessible
                        )
                    });
                // Declared for neither clicks nor drags (drop-only):
                // its parts stay hittable, and it is a destination.
                if world_clickable || draggable {
                    off_ui
                        .targets
                        .insert(target.entity, (label, world_clickable, draggable));
                }
                if target.kinds.contains(&InteractableKind::DropTarget) {
                    off_ui.drops.insert(target.entity);
                }
            }
            continue;
        };
        if clickable(target) {
            // Children's clicks bubble here, so they are no extra
            // targets, even when this target is itself out of reach
            // (off the window, clipped out). A container keeps its
            // children hittable: a scroll area or list, a root panel, a
            // backdrop, or a passive panel (declared only to block
            // clicks, be focusable or be accessible).
            // Passive: no widget and no click observer (being learned,
            // or a drag or drop observer, takes no click either).
            let passive_only = !clickers.contains(&target.entity)
                && !target.kinds.contains(&InteractableKind::Widget);
            let container = passive_only
                || matches!(target.role, WidgetRole::ScrollArea | WidgetRole::ListBox)
                || world.get::<ChildOf>(target.entity).is_none()
                || on_window(rect, scale, window).is_some_and(|r| is_backdrop(r, window));
            if !container {
                hiding.insert(target.entity);
            }
        }
        let Some(region) = on_window(rect, scale, window) else {
            continue;
        };
        if clipped_out(world, target.entity) || !ui_on_primary(world, target.entity) {
            continue;
        }
        if !clickable(target) && target.kinds.contains(&InteractableKind::Learned) {
            // Grouped after the loop, once `hiding` is complete.
            learned_nodes.push((target.entity, region));
            accounted.insert(target.entity);
        }
        if clickable(target) {
            accounted.insert(target.entity);
            out.push(Candidate {
                gesture: left_click(),
                evidence: Evidence::Declared,
                label: label.clone(),
                archetype: archetype_key(world, target.entity),
                entity: Some(target.entity),
                regions: vec![region],
            });
            if modifiers.shift_click {
                out.push(Candidate {
                    gesture: Gesture::ShiftClick {
                        button: "left".into(),
                    },
                    evidence: Evidence::Declared,
                    label: format!("shift_click:{label}"),
                    archetype: archetype_key(world, target.entity),
                    entity: Some(target.entity),
                    regions: vec![region],
                });
            }
        }
        if draggable {
            // The first enabled drop target the cursor can reach (on
            // the window, not clipped out), other than the dragged
            // node itself: the center of its visible part.
            let to = ui
                .interactables
                .iter()
                .filter(|d| {
                    d.entity != target.entity
                        // Its own slot (or a child) is no destination.
                        && nearest_ancestor(world, target.entity, |a| a == d.entity).is_none()
                        && nearest_ancestor(world, d.entity, |a| a == target.entity).is_none()
                        && !d.disabled
                        && !click_through(d.entity)
                        && d.kinds.contains(&InteractableKind::DropTarget)
                        && !clipped_out(world, d.entity)
                        && ui_on_primary(world, d.entity)
                })
                .filter_map(|d| d.rect.and_then(|r| on_window(r, scale, window)))
                // Already under the dragged node: no movement, no drag.
                .find(|r| !r.contains(region.center()))
                .map(|r| r.center());
            out.push(Candidate {
                gesture: Gesture::Drag {
                    button: "left".into(),
                    to,
                },
                evidence: Evidence::Declared,
                label: label.clone(),
                archetype: archetype_key(world, target.entity),
                entity: Some(target.entity),
                regions: vec![region],
            });
            if modifiers.ctrl_drag {
                out.push(Candidate {
                    gesture: Gesture::CtrlDrag {
                        button: "left".into(),
                        to,
                    },
                    evidence: Evidence::Declared,
                    label: format!("ctrl_drag:{label}"),
                    archetype: archetype_key(world, target.entity),
                    entity: Some(target.entity),
                    regions: vec![region],
                });
            }
        }
        if target.role == WidgetRole::TextInput {
            // Typing is declared by the widget itself; the click
            // candidate just above runs first so the field is focused
            // before the text probe lands. Text is entity-backed and
            // non-spatial so its progress survives screen changes.
            out.push(Candidate {
                gesture: Gesture::Text(TEXT_PROBE.to_string()),
                evidence: Evidence::Declared,
                label: format!("text_input:{label}"),
                archetype: archetype_key(world, target.entity),
                entity: Some(target.entity),
                regions: vec![region],
            });
        }
    }
    // Learned nodes get the hittable pass's filters: no backdrops, no
    // children whose clicks bubble to a declared target.
    // With markers required, picking hits only `Pickable` nodes, all
    // declared: undeclared nodes, learned or not, are no targets.
    let markers = world
        .get_resource::<bevy_ui::picking_backend::UiPickingSettings>()
        .is_some_and(|s| s.require_markers);
    for (entity, region) in learned_nodes {
        if markers
            || is_backdrop(region, window)
            || nearest_ancestor(world, entity, |a| hiding.contains(&a)).is_some()
        {
            continue;
        }
        if let Some(key) = archetype_key(world, entity) {
            learned_groups.add("learned", key, region, left_click);
        }
    }
    out.extend(learned_groups.order.into_iter().map(|mut c| {
        c.evidence = Evidence::Learned;
        c
    }));

    // Hittable: what `ui_picking` would hit that nothing declared.
    // A node is skipped when an ancestor is a declared click target
    // its clicks bubble to (`hiding`). With markers required, picking
    // hits only `Pickable` nodes, which are declared: nothing to add.
    if markers {
        return off_ui;
    }
    let mut cache = Default::default();
    let mut nodes: Vec<Entity> = QueryState::<Entity, With<bevy_ui::ComputedNode>>::try_new(world)
        .map(|mut q| q.iter(world).collect())
        .unwrap_or_default();
    nodes.sort_unstable_by_key(|e| e.index());
    let mut groups = Groups::default();
    for entity in nodes {
        if accounted.contains(&entity)
            || nearest_ancestor(world, entity, |a| hiding.contains(&a)).is_some()
            || !is_visible_sized_node(world, entity)
            || world
                .get::<bevy_picking::Pickable>(entity)
                .is_some_and(|p| !p.is_hoverable)
            || clipped_out(world, entity)
            || !ui_on_primary(world, entity)
        {
            continue;
        }
        let Some((_, rect)) = node_window_geometry(world, entity, &mut cache) else {
            continue;
        };
        let Some(region) = on_window(rect, scale, window) else {
            continue;
        };
        if is_backdrop(region, window) {
            continue;
        }
        let Some(key) = archetype_key(world, entity) else {
            continue;
        };
        groups.add("node", key, region, left_click);
    }
    out.extend(groups.order);
    off_ui
}

/// The closest ancestor of `entity` matching `pred`.
#[cfg(feature = "takeover")]
fn nearest_ancestor(
    world: &World,
    entity: Entity,
    pred: impl Fn(Entity) -> bool,
) -> Option<Entity> {
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current).map(ChildOf::parent) {
        if pred(parent) {
            return Some(parent);
        }
        current = parent;
    }
    None
}

/// Whether `camera` draws to the primary window (the space the cursor
/// lives in); a camera rendering to an image does not.
#[cfg(feature = "takeover")]
fn renders_to_primary_window(world: &World, camera: Entity) -> bool {
    use bevy_camera::RenderTarget;
    use bevy_window::WindowRef;
    match world.get::<RenderTarget>(camera) {
        None | Some(RenderTarget::Window(WindowRef::Primary)) => true,
        Some(RenderTarget::Window(WindowRef::Entity(window))) => {
            world.get::<bevy_window::PrimaryWindow>(*window).is_some()
        }
        Some(_) => false,
    }
}

/// Visible sprites and meshes on screen. Declared ones (a pointer
/// observer on the entity or on an ancestor, such as a scene root)
/// are declared candidates of their own, covering all their rendered
/// parts; the rest are hittable for clicks and drags, grouped by
/// archetype (raw-cursor games hit-test them without any
/// declaration), or learned once their archetype reacted.
#[cfg(feature = "takeover")]
fn on_screen_candidates(
    world: &World,
    off_ui: &OffUi,
    learned: &BTreeSet<Vec<usize>>,
    window: Vec2,
    scale: f32,
    modifiers: ModifierGestures,
    out: &mut Vec<Candidate>,
) {
    use crate::discovery::entities_on_screen::project_entities_on_screen;
    use crate::discovery::ui_surface::archetype_key;
    use bevy_camera::visibility::RenderLayers;

    // Through the camera drawing to the primary window (the cursor's
    // space), not a minimap or portrait camera rendering to an image.
    let projected = project_entities_on_screen(world, |c| renders_to_primary_window(world, c));
    let Some(camera) = projected.camera else {
        return;
    };
    // Picking ignores pointers outside the camera's viewport.
    let viewport = world
        .get::<bevy_camera::Camera>(camera)
        .and_then(bevy_camera::Camera::logical_viewport_rect)
        .unwrap_or(Rect::from_corners(Vec2::ZERO, window));
    let layers = |e: Entity| world.get::<RenderLayers>(e).cloned().unwrap_or_default();
    let camera_layers = layers(camera);
    let in_off_ui = |e: Entity| off_ui.targets.contains_key(&e) || off_ui.disabled.contains(&e);
    // Declared owners in entity order, with the union of their parts.
    let mut declared: BTreeMap<u32, (Entity, Vec<Rect>)> = BTreeMap::new();
    // Drop targets in entity order, with the union of their parts.
    let mut drops: BTreeMap<u32, (Entity, Vec<Rect>)> = BTreeMap::new();
    let mut clicks = Groups::default();
    let mut drags = Groups::default();
    for e in projected.entities {
        if world
            .get::<bevy_camera::visibility::InheritedVisibility>(e.entity)
            .is_some_and(|v| !v.get())
            || world
                .get::<bevy_picking::Pickable>(e.entity)
                .is_some_and(|p| !p.is_hoverable)
            // Drawn by another camera: the projection would be made up.
            || !layers(e.entity).intersects(&camera_layers)
        {
            continue;
        }
        let Some(region) = e
            .rect
            .and_then(|r| on_window(r, scale, window))
            .map(|r| r.intersect(viewport))
            .filter(|r| !r.is_empty())
        else {
            continue;
        };
        // Sprite picking hits only `Pickable` sprites: an unmarked
        // sprite never delivers a pointer event to an observer (it may
        // still be a raw-cursor target, below).
        // No backend picks `Text2d` at all.
        let pickable = match e.class.as_str() {
            "text2d" => false,
            "sprite" => world.get::<bevy_picking::Pickable>(e.entity).is_some(),
            _ => true,
        };
        let drop_owner = if !pickable {
            None
        } else if off_ui.drops.contains(&e.entity) {
            Some(e.entity)
        } else {
            nearest_ancestor(world, e.entity, |a| off_ui.drops.contains(&a))
        };
        if let Some(d) = drop_owner {
            drops
                .entry(d.index().index())
                .or_insert((d, Vec::new()))
                .1
                .push(region);
        }
        let owner = if in_off_ui(e.entity) {
            Some(e.entity)
        } else {
            nearest_ancestor(world, e.entity, in_off_ui)
        };
        if let Some(owner) = owner {
            // A disabled owner is no target at all.
            if !off_ui.targets.contains_key(&owner) {
                continue;
            }
            if pickable {
                // One region per rendered part: the gaps between parts
                // are not the target.
                declared
                    .entry(owner.index().index())
                    .or_insert((owner, Vec::new()))
                    .1
                    .push(region);
                continue;
            }
        }
        // Text is a label, not a target, unless declared (above).
        if e.class == "text2d" || is_backdrop(region, window) {
            continue;
        }
        let Some(key) = archetype_key(world, e.entity) else {
            continue;
        };
        clicks.add(&e.class, key.clone(), region, left_click);
        drags.add(&e.class, key, region, || Gesture::Drag {
            button: "left".into(),
            to: None,
        });
    }
    for (owner, regions) in declared.into_values() {
        let (label, clickable, draggable) = &off_ui.targets[&owner];
        let archetype = archetype_key(world, owner);
        if *clickable {
            out.push(Candidate {
                gesture: left_click(),
                evidence: Evidence::Declared,
                label: label.clone(),
                archetype: archetype.clone(),
                entity: Some(owner),
                regions: regions.clone(),
            });
            if modifiers.shift_click {
                out.push(Candidate {
                    gesture: Gesture::ShiftClick {
                        button: "left".into(),
                    },
                    evidence: Evidence::Declared,
                    label: format!("shift_click:{label}"),
                    archetype: archetype.clone(),
                    entity: Some(owner),
                    regions: regions.clone(),
                });
            }
        }
        if *draggable {
            // A part of the first drop target that is not the dragged
            // entity or related to it, and not already under one of its
            // parts (no movement, no drag).
            let to = drops
                .values()
                .filter(|(d, _)| {
                    *d != owner
                        && nearest_ancestor(world, owner, |a| a == *d).is_none()
                        && nearest_ancestor(world, *d, |a| a == owner).is_none()
                })
                .find_map(|(_, parts)| {
                    parts
                        .iter()
                        .find(|p| !regions.iter().any(|r| p.contains(r.center())))
                })
                .map(|p| p.center());
            out.push(Candidate {
                gesture: Gesture::Drag {
                    button: "left".into(),
                    to,
                },
                evidence: Evidence::Declared,
                label: label.clone(),
                archetype: archetype.clone(),
                entity: Some(owner),
                regions: regions.clone(),
            });
            if modifiers.ctrl_drag {
                out.push(Candidate {
                    gesture: Gesture::CtrlDrag {
                        button: "left".into(),
                        to,
                    },
                    evidence: Evidence::Declared,
                    label: format!("ctrl_drag:{label}"),
                    archetype,
                    entity: Some(owner),
                    regions,
                });
            }
        }
    }
    // Learned means seen reacting to clicks: it promotes the clicks,
    // not the drags.
    for mut c in clicks.order {
        if c.archetype.as_ref().is_some_and(|k| learned.contains(k)) {
            c.evidence = Evidence::Learned;
        }
        out.push(c);
    }
    out.extend(drags.order);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_key_keeps_its_strongest_evidence_and_unknown_keys_drop() {
        let authored = names(&["KeyA"]);
        let code = names(&["KeyA", "KeyB", "NoSuchKey"]);
        let blind = names(&["KeyB", "Space"]);
        let mut out = Vec::new();
        key_candidates(
            &KeyEvidence {
                authored: &authored,
                code: &code,
                blind: &blind,
                ..Default::default()
            },
            &mut out,
        );
        let got: Vec<(&str, Evidence)> =
            out.iter().map(|c| (c.label.as_str(), c.evidence)).collect();
        assert_eq!(
            got,
            vec![
                ("key:KeyA", Evidence::Declared),
                ("key:KeyB", Evidence::Code),
                ("key:Space", Evidence::Blind),
            ]
        );
    }

    fn chords(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter()
            .map(|c| c.iter().map(|s| s.to_string()).collect())
            .collect()
    }

    #[test]
    fn a_chord_keeps_its_strongest_evidence_dedupes_and_drops_junk() {
        let bound = chords(&[&["ControlLeft", "KeyS"]]);
        let code = chords(&[
            // Stronger bound evidence wins for the same chord.
            &["ControlLeft", "KeyS"],
            &["ShiftLeft", "KeyC"],
            // Unknown member: the whole chord drops.
            &["AltLeft", "NoSuchKey"],
            // Modifiers only: nothing to press.
            &["ControlLeft", "ShiftLeft"],
            // A lone member is a single key, not a chord.
            &["KeyQ"],
        ]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &bound,
                chords_code: &code,
                ..Default::default()
            },
            &mut out,
        );
        let got: Vec<(&str, Evidence)> =
            out.iter().map(|c| (c.label.as_str(), c.evidence)).collect();
        assert_eq!(
            got,
            vec![
                ("keys:ControlLeft+KeyS", Evidence::Declared),
                ("keys:ShiftLeft+KeyC", Evidence::Code),
            ]
        );
    }

    #[test]
    fn a_chord_candidate_compiles_to_modifier_first_key_order() {
        let c = Candidate {
            gesture: Gesture::Keys(vec!["ControlLeft".into(), "KeyS".into()]),
            evidence: Evidence::Declared,
            label: "keys:ControlLeft+KeyS".into(),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        assert_eq!(
            c.action(0, Vec2::ZERO, Vec2::new(10.0, 10.0)),
            Action::Keys {
                keys: vec!["ControlLeft".into(), "KeyS".into()],
                hold: 1,
            }
        );
        // Modifiers first, released in reverse: the exact chord order
        // compile pins.
        let t = crate::input::action::compile(&c.action(0, Vec2::ZERO, Vec2::ZERO)).unwrap();
        assert_eq!(
            t.ops,
            vec![
                (
                    0,
                    crate::input::action::Op::Key(bevy_input::keyboard::KeyCode::ControlLeft, true)
                ),
                (
                    0,
                    crate::input::action::Op::Key(bevy_input::keyboard::KeyCode::KeyS, true)
                ),
                (
                    1,
                    crate::input::action::Op::Key(bevy_input::keyboard::KeyCode::KeyS, false)
                ),
                (
                    1,
                    crate::input::action::Op::Key(
                        bevy_input::keyboard::KeyCode::ControlLeft,
                        false
                    )
                ),
            ]
        );
    }

    #[test]
    fn a_chord_is_its_own_candidate_next_to_its_members() {
        // Ctrl+S declared as a chord and S declared alone: two
        // candidates, one per gesture.
        let bound = names(&["KeyS"]);
        let chords_bound = chords(&[&["ControlLeft", "KeyS"]]);
        let surface = build(
            &World::new(),
            &SurfaceInputs {
                keys: KeyEvidence {
                    bound: &bound,
                    chords_bound: &chords_bound,
                    ..Default::default()
                },
                mouse_buttons: &[],
                learned: &BTreeSet::new(),
                pads: PadEvidence::default(),
            },
        );
        let got: Vec<(&str, Evidence)> = surface
            .candidates
            .iter()
            .map(|c| (c.label.as_str(), c.evidence))
            .collect();
        assert_eq!(
            got,
            vec![
                ("key:KeyS", Evidence::Declared),
                ("keys:ControlLeft+KeyS", Evidence::Declared),
            ]
        );
    }

    /// Review round 2, item 5: the same chord arrives from different
    /// producers in different orders — a Leafwing binding keeps
    /// binding order ([KeyS, ControlLeft]), the source scan keeps
    /// source order ([ControlLeft, KeyS]). Every list is normalized
    /// to modifiers first before dedup, so the chord is ONE
    /// candidate, not two, at the strongest evidence any source
    /// gives it.
    #[test]
    fn the_same_chord_in_different_orders_from_different_sources_is_one_candidate() {
        let bound = chords(&[&["KeyS", "ControlLeft"]]);
        let code = chords(&[&["ControlLeft", "KeyS"]]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &bound,
                chords_code: &code,
                ..Default::default()
            },
            &mut out,
        );
        let got: Vec<(&str, Evidence)> =
            out.iter().map(|c| (c.label.as_str(), c.evidence)).collect();
        assert_eq!(
            got,
            vec![("keys:ControlLeft+KeyS", Evidence::Declared)],
            "normalized to one form, declared tier wins: {got:?}"
        );
        // A binding-order chord inside one tier also collapses:
        // [KeyS, ControlLeft] and [ControlLeft, KeyS] bound on the
        // same action are the same chord.
        let bound = chords(&[&["KeyS", "ControlLeft"], &["ControlLeft", "KeyS"]]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &bound,
                ..Default::default()
            },
            &mut out,
        );
        assert_eq!(out.len(), 1, "{out:?}");
    }

    /// Review round 5, item 3: a DECLARED all-modifier chord (BEI
    /// ShiftLeft + CONTROL, LW modified(Control, Shift)) compiles
    /// to `Action::Keys` fine and is tried — while the same shape
    /// from the CODE tier, a text-scan guess, stays dropped.
    #[test]
    fn a_declared_all_modifier_chord_is_tried_but_a_code_guess_is_not() {
        // Declared: Ctrl+Shift is a real binding — try it.
        let bound = chords(&[&["ControlLeft", "ShiftLeft"]]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &bound,
                ..Default::default()
            },
            &mut out,
        );
        assert_eq!(
            out.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            vec!["keys:ControlLeft+ShiftLeft"],
            "a declared modifier-only chord compiles and is tried: {out:?}"
        );
        // Code tier: a bare modifier pile with nothing to pair it
        // with is not evidence enough to guess — still dropped.
        let code = chords(&[&["ControlLeft", "ShiftLeft"]]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_code: &code,
                ..Default::default()
            },
            &mut out,
        );
        assert!(out.is_empty(), "a code-tier guess stays dropped: {out:?}");
        // Review round 6, item 1: normalization dedupes BEFORE the
        // member-count check, so [KeyS, KeyS] is one key, not a
        // two-member chord pressing KeyS twice.
        let dup = chords(&[&["KeyS", "KeyS"]]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &dup,
                ..Default::default()
            },
            &mut out,
        );
        assert!(out.is_empty(), "a repeated member is not a chord: {out:?}");
        // And the same chord spelled with different key order is
        // still one candidate (non-modifier order normalizes).
        let bound = chords(&[
            &["ControlLeft", "KeyB", "KeyA"],
            &["KeyA", "ControlLeft", "KeyB"],
        ]);
        let mut out = Vec::new();
        chord_candidates(
            &KeyEvidence {
                chords_bound: &bound,
                ..Default::default()
            },
            &mut out,
        );
        assert_eq!(out.len(), 1, "{out:?}");
    }

    #[test]
    fn pad_evidence_builds_deduplicated_candidates_by_tier() {
        let bound = [
            ("south".to_string(), PadInput::Button),
            ("left_stick_x".to_string(), PadInput::Axis),
        ];
        let code = [
            ("left_stick_x".to_string(), PadInput::Axis),
            ("start".to_string(), PadInput::Button),
            ("NoSuchButton".to_string(), PadInput::Button),
        ];
        let surface = build(
            &World::new(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &BTreeSet::new(),
                pads: PadEvidence {
                    bound: &bound,
                    code: &code,
                },
            },
        );
        assert_eq!(
            surface.pads,
            PadNames {
                declared: bound.to_vec(),
                code: vec![
                    ("start".to_string(), PadInput::Button),
                    ("NoSuchButton".to_string(), PadInput::Button),
                ],
            }
        );
        let got: Vec<(String, Evidence)> =
            surface.keyed().map(|(key, c)| (key, c.evidence)).collect();
        assert_eq!(
            got,
            vec![
                (
                    "pad_button:south|pad_button:south|".to_string(),
                    Evidence::Declared
                ),
                (
                    "pad_axis:left_stick_x+|pad_axis:left_stick_x+|".to_string(),
                    Evidence::Declared
                ),
                (
                    "pad_axis:left_stick_x-|pad_axis:left_stick_x-|".to_string(),
                    Evidence::Declared
                ),
                (
                    "pad_button:start|pad_button:start|".to_string(),
                    Evidence::Code
                ),
            ],
            "pad candidates are deduplicated by (name, kind) at the strongest tier"
        );
        for c in &surface.candidates {
            assert!(c.regions.is_empty(), "pads are non-spatial");
            assert!(c.entity.is_none());
        }
        let button = surface
            .by_key("pad_button:south|pad_button:south|")
            .expect("south candidate");
        assert_eq!(
            button.action(0, Vec2::ZERO, Vec2::ZERO),
            Action::PadButton {
                button: "south".into(),
                hold: 1,
            }
        );
        let axis = surface
            .by_key("pad_axis:left_stick_x+|pad_axis:left_stick_x+|")
            .expect("positive axis candidate");
        assert_eq!(
            axis.action(0, Vec2::ZERO, Vec2::ZERO),
            Action::PadAxis {
                axis: "left_stick_x".into(),
                value: 1.0,
                hold: 1,
            }
        );
        let negative = surface
            .by_key("pad_axis:left_stick_x-|pad_axis:left_stick_x-|")
            .expect("negative axis candidate");
        assert_eq!(
            negative.action(0, Vec2::ZERO, Vec2::ZERO),
            Action::PadAxis {
                axis: "left_stick_x".into(),
                value: -1.0,
                hold: 1,
            }
        );
    }

    #[test]
    fn unknown_pad_names_drop() {
        let bound = [
            ("NoSuchButton".to_string(), PadInput::Button),
            ("NoSuchAxis".to_string(), PadInput::Axis),
        ];
        let surface = build(
            &World::new(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &BTreeSet::new(),
                pads: PadEvidence {
                    bound: &bound,
                    code: &[],
                },
            },
        );
        assert!(surface.candidates.is_empty(), "{:#?}", surface.candidates);
    }

    #[test]
    fn blind_clicks_drop_unknown_buttons_and_duplicates() {
        let mut out = Vec::new();
        blind_clicks(
            &names(&["Left", "left", "primary", "right"]),
            Vec2::new(10.0, 10.0),
            &mut out,
        );
        let labels: Vec<&str> = out.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["anywhere:Left", "anywhere:right"]);
    }

    #[test]
    fn a_click_aims_inside_its_region() {
        let c = Candidate {
            gesture: Gesture::Click {
                button: "left".into(),
            },
            evidence: Evidence::Hittable,
            label: "node".into(),
            archetype: None,
            entity: None,
            regions: vec![
                Rect::new(0.0, 0.0, 10.0, 10.0),
                Rect::new(100.0, 200.0, 140.0, 220.0),
            ],
        };
        let window = Vec2::new(800.0, 600.0);
        assert_eq!(
            c.action(1, Vec2::new(0.5, 0.25), window),
            Action::Click {
                button: "left".into(),
                at: [120.0, 205.1],
                count: 1,
                hold: 1,
            }
        );
        // Out-of-range region and fraction clamp.
        let Action::Click { at, .. } = c.action(9, Vec2::new(2.0, -1.0), window) else {
            panic!("a click");
        };
        // Strictly inside the edges picking excludes.
        assert!(
            Vec2::from(at).abs_diff_eq(Vec2::new(139.6, 200.2), 0.001),
            "{at:?}"
        );
    }

    #[test]
    fn a_destinationless_drag_heads_toward_the_window_center() {
        let c = Candidate {
            gesture: Gesture::Drag {
                button: "left".into(),
                to: None,
            },
            evidence: Evidence::Hittable,
            label: "sprite".into(),
            archetype: None,
            entity: None,
            regions: vec![Rect::new(0.0, 0.0, 20.0, 20.0)],
        };
        let window = Vec2::new(800.0, 600.0);
        let Action::Drag { path, .. } = c.action(0, Vec2::ZERO, window) else {
            panic!("a drag");
        };
        assert_eq!(path.len(), DRAG_POINTS);
        assert!(Vec2::from(path[0]).abs_diff_eq(Vec2::splat(0.2), 0.001));
        let end = Vec2::from(path[DRAG_POINTS - 1]);
        let moved = end - Vec2::from(path[0]);
        assert!((moved.length() - 150.0).abs() < 0.01, "{moved:?}");
        assert!(moved.x > 0.0 && moved.y > 0.0, "{moved:?}");
        assert!(crate::input::action::compile(&c.action(0, Vec2::ZERO, window)).is_ok());
    }

    #[test]
    fn identical_unlabeled_buttons_get_distinct_keys() {
        let button = |i| Candidate {
            gesture: Gesture::Click {
                button: "Left".to_string(),
            },
            evidence: Evidence::Declared,
            label: "button".to_string(),
            archetype: None,
            entity: None,
            regions: vec![bevy_math::Rect::new(i as f32, 0.0, i as f32 + 10.0, 10.0)],
        };
        let cands = vec![button(0), button(1), button(2)];
        let keys = ActionSurface::unique_keys(&cands);
        assert_eq!(keys.len(), 3);
        assert_ne!(
            keys[0], keys[1],
            "three unlabeled buttons are distinct: {keys:?}"
        );
        assert_ne!(
            keys[1], keys[2],
            "three unlabeled buttons are distinct: {keys:?}"
        );
    }

    #[test]
    fn despawning_a_copy_keeps_the_others_keys_and_the_screen() {
        let button = |x: f32| Candidate {
            gesture: Gesture::Click {
                button: "Left".to_string(),
            },
            evidence: Evidence::Declared,
            label: "button".to_string(),
            archetype: None,
            entity: None,
            regions: vec![Rect::new(x, 100.0, x + 60.0, 130.0)],
        };
        let three = vec![button(0.0), button(100.0), button(200.0)];
        let two = vec![button(0.0), button(200.0)];
        let keys3 = ActionSurface::unique_keys(&three);
        let keys2 = ActionSurface::unique_keys(&two);
        assert_eq!(keys2[0], keys3[0], "the first copy keeps its key");
        assert_eq!(keys2[1], keys3[2], "the last copy keeps its key");
        // Reordered copies keep theirs too.
        let reordered = ActionSurface::unique_keys(&[button(200.0), button(0.0)]);
        assert_eq!(reordered, vec![keys2[1].clone(), keys2[0].clone()]);
        // Sub-grid layout jitter does not rename a copy.
        assert_eq!(
            ActionSurface::unique_keys(&[button(2.0), button(199.0)]),
            keys2
        );
        // Copies in one grid cell still get distinct keys.
        let stacked = ActionSurface::unique_keys(&[button(0.0), button(0.0)]);
        assert_ne!(stacked[0], stacked[1]);
        assert_eq!(
            screen_key(&three),
            screen_key(&two),
            "a copy despawning does not change the screen"
        );
    }

    #[test]
    fn a_fourth_identical_button_does_not_change_the_screen() {
        let three: Vec<Candidate> = (1..=3)
            .map(|i| entity_button(i, 100.0 * i as f32))
            .collect();
        let mut four = three.clone();
        four.push(entity_button(4, 400.0));
        assert_eq!(screen_key(&three), screen_key(&four));
        assert_ne!(
            screen_key(&three),
            screen_key(&[entity_button(1, 100.0), {
                let mut other = entity_button(5, 500.0);
                other.label = "Quit".to_string();
                other
            }]),
            "a new label is still a new screen"
        );
    }

    fn entity_button(index: u32, x: f32) -> Candidate {
        Candidate {
            gesture: Gesture::Click {
                button: "Left".to_string(),
            },
            evidence: Evidence::Declared,
            label: "button".to_string(),
            archetype: None,
            entity: Some(Entity::from_raw_u32(index).expect("a valid index")),
            regions: vec![Rect::new(x, 100.0, x + 60.0, 130.0)],
        }
    }

    #[test]
    fn an_entity_backed_drag_keeps_its_key_when_its_destination_moves() {
        let drag = |to: Vec2| Candidate {
            gesture: Gesture::Drag {
                button: "left".to_string(),
                to: Some(to),
            },
            evidence: Evidence::Declared,
            label: "card".to_string(),
            archetype: Some(vec![1, 2]),
            entity: Some(Entity::from_raw_u32(4).expect("a valid index")),
            regions: vec![Rect::new(0.0, 0.0, 40.0, 60.0)],
        };
        assert_eq!(
            ActionSurface::unique_keys(&[drag(Vec2::new(300.0, 200.0))]),
            ActionSurface::unique_keys(&[drag(Vec2::new(80.0, 500.0))]),
        );
    }

    #[test]
    fn a_lone_button_keeps_its_key_when_a_twin_spawns() {
        let lone = ActionSurface::unique_keys(&[entity_button(5, 0.0)]);
        // The twin spawns BEFORE it in surface order, in the same
        // grid cell even: the lone button's key does not move.
        let twins = ActionSurface::unique_keys(&[entity_button(9, 0.0), entity_button(5, 0.0)]);
        assert_eq!(twins[1], lone[0], "{lone:?} vs {twins:?}");
        assert_ne!(twins[0], twins[1]);
        assert_eq!(
            lone[0], "click:Left#e5v0",
            "gesture, button and entity only"
        );
    }

    #[test]
    fn a_moving_copy_keeps_its_key_across_grid_cells() {
        let at =
            |x: f32| ActionSurface::unique_keys(&[entity_button(5, x), entity_button(6, 500.0)]);
        let start = at(0.0);
        for x in [17.0, 40.0, 333.0] {
            assert_eq!(at(x), start, "moved to {x}");
        }
    }

    #[test]
    fn keys_ignore_label_digits_and_drag_float_noise() {
        let buy = |gold: u32| Candidate {
            gesture: Gesture::Click {
                button: "Left".to_string(),
            },
            evidence: Evidence::Declared,
            label: format!("Buy ({gold} gold)"),
            archetype: Some(vec![1, 2]),
            entity: None,
            regions: vec![bevy_math::Rect::new(0.0, 0.0, 10.0, 10.0)],
        };
        assert_eq!(
            ActionSurface::unique_keys(&[buy(12)]),
            ActionSurface::unique_keys(&[buy(11)]),
            "a label counter must not change the key"
        );
        let drag = |to: Vec2| Candidate {
            gesture: Gesture::Drag {
                button: "Left".to_string(),
                to: Some(to),
            },
            evidence: Evidence::Hittable,
            label: "card".to_string(),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        assert_eq!(
            ActionSurface::unique_keys(&[drag(Vec2::new(999.997, 730.004))]),
            ActionSurface::unique_keys(&[drag(Vec2::new(1000.001, 729.996))]),
            "drag destinations round to whole pixels"
        );
    }

    #[test]
    fn the_screen_key_ignores_keys_blind_clicks_and_digits_in_labels() {
        let click = |label: &str, evidence| Candidate {
            gesture: Gesture::Click {
                button: "left".into(),
            },
            evidence,
            label: label.into(),
            archetype: None,
            entity: None,
            regions: vec![Rect::new(0.0, 0.0, 1.0, 1.0)],
        };
        let key = Candidate {
            gesture: Gesture::Key("KeyA".into()),
            evidence: Evidence::Blind,
            label: "key:KeyA".into(),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        };
        let a = screen_key(&[click("Score 10", Evidence::Declared)]);
        let b = screen_key(&[
            click("Score 990", Evidence::Declared),
            key,
            click("anywhere:left", Evidence::Blind),
        ]);
        assert_eq!(a, b);
        assert_ne!(a, screen_key(&[click("Play", Evidence::Declared)]));
    }

    #[test]
    fn instances_of_one_archetype_share_a_candidate() {
        let mut g = Groups::default();
        let r = |x: f32| Rect::new(x, 0.0, x + 10.0, 10.0);
        let click = || Gesture::Click {
            button: "left".into(),
        };
        g.add("node", vec![1, 2], r(0.0), click);
        g.add("node", vec![1, 3], r(20.0), click);
        g.add("node", vec![1, 2], r(40.0), click);
        assert_eq!(g.order.len(), 2);
        assert_eq!(g.order[0].regions, vec![r(0.0), r(40.0)]);
    }

    #[test]
    fn a_bare_world_offers_keys_and_blind_clicks_strongest_first() {
        let world = World::new();
        let blind = names(&["Space"]);
        let bound = names(&["KeyW"]);
        let buttons = names(&["left"]);
        let learned = BTreeSet::new();
        let surface = build(
            &world,
            &SurfaceInputs {
                keys: KeyEvidence {
                    bound: &bound,
                    blind: &blind,
                    ..Default::default()
                },
                mouse_buttons: &buttons,
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        let got: Vec<(&str, Evidence)> = surface
            .candidates
            .iter()
            .map(|c| (c.label.as_str(), c.evidence))
            .collect();
        assert_eq!(
            got,
            vec![
                ("key:KeyW", Evidence::Declared),
                ("key:Space", Evidence::Blind),
                ("anywhere:left", Evidence::Blind),
            ]
        );
        // No window: the default window's extent.
        assert_eq!(surface.window, Vec2::new(1280.0, 720.0));
        assert_eq!(
            surface.candidates[2].regions,
            vec![Rect::new(0.0, 0.0, 1280.0, 720.0)]
        );
    }

    /// The headless layout app `ui_surface`'s geometry test uses.
    #[cfg(feature = "takeover")]
    fn ui_app() -> bevy_app::App {
        use bevy_app::prelude::*;
        use bevy_camera::{Camera, Camera2d, ComputedCameraValues, RenderTargetInfo, Viewport};
        use bevy_input::prelude::*;
        use bevy_math::UVec2;
        use bevy_transform::prelude::*;
        use bevy_ui::{prelude::UiScale, UiPlugin};
        use bevy_window::WindowPlugin;

        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            WindowPlugin::default(),
            TransformPlugin,
            bevy_text::TextPlugin,
            UiPlugin,
            bevy_camera::visibility::VisibilityPlugin,
            bevy_input_focus::InputFocusPlugin,
            bevy_picking::InteractionPlugin,
            bevy_picking::PickingPlugin,
            bevy_ui_widgets::UiWidgetsPlugins,
        ));
        bevy_asset::AssetApp::init_asset::<bevy_image::Image>(&mut app);
        bevy_asset::AssetApp::init_asset::<bevy_image::TextureAtlasLayout>(&mut app);
        bevy_asset::AssetApp::init_asset::<bevy_mesh::Mesh>(&mut app);
        bevy_asset::AssetApp::init_asset::<bevy_mesh::skinning::SkinnedMeshInverseBindposes>(
            &mut app,
        );
        app.init_resource::<bevy_time::Time<bevy_time::Real>>();
        app.init_resource::<UiScale>();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<Touches>();
        app.init_resource::<bevy_input_focus::InputFocus>();
        app.init_resource::<bevy_input_focus::InputFocusVisible>();
        let size = UVec2::new(1280, 720);
        app.world_mut().spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: size,
                        scale_factor: 1.,
                    }),
                    ..Default::default()
                },
                viewport: Some(Viewport {
                    physical_size: size,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ));
        app
    }

    #[cfg(feature = "takeover")]
    fn node(left: f32, top: f32, w: f32, h: f32) -> bevy_ui::Node {
        use bevy_ui::{Node, PositionType, Val};
        Node {
            width: Val::Px(w),
            height: Val::Px(h),
            position_type: PositionType::Absolute,
            left: Val::Px(left),
            top: Val::Px(top),
            ..Default::default()
        }
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn ui_targets_are_declared_and_undeclared_nodes_are_hittable_per_archetype() {
        let mut app = ui_app();
        let world = app.world_mut();
        // A backdrop (not a target) holding a declared Pickable button,
        // whose plain child the click would bubble from (not a
        // candidate of its own).
        let backdrop = world.spawn(node(0.0, 0.0, 1280.0, 720.0)).id();
        let button = world
            .spawn((node(10.0, 10.0, 100.0, 40.0), ChildOf(backdrop)))
            .observe(|_: On<bevy_picking::events::PointerClick>| {})
            .id();
        world.spawn((node(0.0, 0.0, 20.0, 20.0), ChildOf(button)));
        // A zero-size declared wrapper is no target itself: its icon
        // is the way to reach its observer, so the icon is hittable.
        #[derive(Component)]
        struct Icon;
        let wrapper = world
            .spawn((node(500.0, 500.0, 0.0, 0.0), ChildOf(backdrop)))
            .observe(|_: On<bevy_picking::events::PointerClick>| {})
            .id();
        world.spawn((node(0.0, 0.0, 30.0, 30.0), Icon, ChildOf(wrapper)));
        // Three plain tiles of one archetype: one hittable candidate.
        #[derive(Component)]
        struct Tile;
        let tiles: Vec<Entity> = (0..3)
            .map(|i| {
                world
                    .spawn((node(200.0 + 50.0 * i as f32, 300.0, 40.0, 40.0), Tile))
                    .id()
            })
            .collect();
        // A declared root panel is a container: its slots stay
        // hittable on their own.
        #[derive(Component)]
        struct Slot;
        let panel = world
            .spawn((
                node(900.0, 400.0, 300.0, 200.0),
                bevy_picking::Pickable::default(),
            ))
            .id();
        for i in 0..2 {
            world.spawn((
                node(10.0 + 60.0 * i as f32, 10.0, 50.0, 50.0),
                Slot,
                ChildOf(panel),
            ));
        }
        // A panel Pickable only to block clicks is a container too.
        #[derive(Component)]
        struct Cell;
        let blocker = world
            .spawn((
                node(900.0, 100.0, 200.0, 100.0),
                bevy_picking::Pickable::default(),
                ChildOf(backdrop),
            ))
            .id();
        world.spawn((node(10.0, 10.0, 30.0, 30.0), Cell, ChildOf(blocker)));
        // Not hittable: click-through, hidden, parked off the window.
        world.spawn((
            node(600.0, 10.0, 40.0, 40.0),
            bevy_picking::Pickable::IGNORE,
        ));
        world.spawn((
            node(700.0, 10.0, 40.0, 40.0),
            bevy_camera::visibility::Visibility::Hidden,
        ));
        world.spawn(node(-400.0, 10.0, 40.0, 40.0));
        // Half off the window: only the visible half is a region.
        #[derive(Component)]
        struct Edge;
        world.spawn((node(1260.0, 600.0, 40.0, 40.0), Edge));
        // A declared button parked off the window: its child on the
        // window is no way around it (clicks bubble to the button).
        let parked = world
            .spawn((node(1300.0, 100.0, 40.0, 30.0), ChildOf(backdrop)))
            .observe(|_: On<bevy_picking::events::PointerClick>| {})
            .id();
        world.spawn((node(-60.0, 0.0, 30.0, 20.0), ChildOf(parked)));
        // A drop-only slot waits for a drag, but stays hittable.
        world
            .spawn((node(400.0, 600.0, 40.0, 40.0), ChildOf(backdrop)))
            .observe(|_: On<bevy_picking::events::PointerDragDrop>| {});
        // A disabled button, and its label: no candidate at all.
        #[derive(Component)]
        struct Label;
        let disabled = world
            .spawn((
                node(500.0, 600.0, 60.0, 30.0),
                crate::input::adapter::InteractionDisabled,
                ChildOf(backdrop),
            ))
            .observe(|_: On<bevy_picking::events::PointerClick>| {})
            .id();
        world.spawn((node(0.0, 0.0, 30.0, 20.0), Label, ChildOf(disabled)));
        for _ in 0..2 {
            app.update();
        }

        let learned = BTreeSet::new();
        let surface = build(
            app.world(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        let got: Vec<(Evidence, usize)> = surface
            .candidates
            .iter()
            .map(|c| (c.evidence, c.regions.len()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Evidence::Declared, 1),
                (Evidence::Declared, 1),
                (Evidence::Declared, 1),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 3),
                (Evidence::Hittable, 2),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 1),
            ]
        );
        assert_eq!(
            surface.candidates[0].regions,
            vec![Rect::new(10.0, 10.0, 110.0, 50.0)]
        );
        assert_eq!(
            surface.candidates[4].regions[2],
            Rect::new(300.0, 300.0, 340.0, 340.0)
        );
        assert_eq!(
            surface.candidates[7].regions,
            vec![Rect::new(1260.0, 600.0, 1280.0, 640.0)]
        );
        let screen = surface.screen;

        // Once the tiles' archetype reacted, they are learned, not
        // merely hittable.
        let tile_key = crate::discovery::ui_surface::archetype_key(app.world(), tiles[0]).unwrap();
        // The bare-node archetype (backdrop, button child, off-window
        // node) learned too: none of those is a learned target.
        let bare_key = crate::discovery::ui_surface::archetype_key(app.world(), backdrop).unwrap();
        // The blocking panel's archetype learned: still a container,
        // its cell still hittable (learning does not change the screen).
        let panel_key = crate::discovery::ui_surface::archetype_key(app.world(), blocker).unwrap();
        let learned = BTreeSet::from([tile_key, bare_key, panel_key]);
        let surface = build(
            app.world(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        let got: Vec<(Evidence, usize)> = surface
            .candidates
            .iter()
            .map(|c| (c.evidence, c.regions.len()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Evidence::Declared, 1),
                (Evidence::Declared, 1),
                (Evidence::Declared, 1),
                (Evidence::Learned, 3),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 2),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 1),
                (Evidence::Hittable, 1),
            ]
        );
        // Same screen, whatever was learned on it.
        assert_eq!(surface.screen, screen);
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn a_reacted_click_teaches_its_archetype_to_the_next_surface() {
        use crate::input::reaction::{ReactionBits, ReactionRecord};
        use crate::input::scheduler::Scheduler;
        #[derive(Component)]
        struct Tile;
        let mut app = ui_app();
        let first = app
            .world_mut()
            .spawn((node(100.0, 100.0, 40.0, 40.0), Tile))
            .id();
        for _ in 0..2 {
            app.update();
        }
        let build_with = |world: &World, learned: &BTreeSet<Vec<usize>>| {
            build(
                world,
                &SurfaceInputs {
                    keys: KeyEvidence::default(),
                    mouse_buttons: &[],
                    learned,
                    pads: PadEvidence::default(),
                },
            )
        };
        let mut learned = BTreeSet::new();
        let surface = build_with(app.world(), &learned);
        assert_eq!(surface.candidates.len(), 1, "{:#?}", surface.candidates);
        assert_eq!(surface.candidates[0].evidence, Evidence::Hittable);
        let (hittable_key, _) = surface.keyed().next().expect("the tile");
        // The scheduler clicks the tile, and the click reacts.
        let mut scheduler = Scheduler::default();
        scheduler.plan(&surface);
        let work = scheduler.emit(&surface).expect("the tile's first try");
        let record = ReactionRecord {
            frame: 0,
            end_frame: 10,
            action: work.action,
            error: None,
            changed: ReactionBits::default(),
            novel: ReactionBits::STATES,
            baseline: ReactionBits::default(),
        };
        let aimed = scheduler
            .ingest(&record, &surface)
            .expect("a reacted record names its candidate");
        learned.insert(
            aimed
                .learnable_archetype()
                .expect("a click teaches its archetype")
                .clone(),
        );
        // Another widget of the same archetype, on a later screen.
        app.world_mut().despawn(first);
        app.world_mut()
            .spawn((node(600.0, 300.0, 40.0, 40.0), Tile));
        for _ in 0..2 {
            app.update();
        }
        let surface = build_with(app.world(), &learned);
        assert_eq!(surface.candidates.len(), 1, "{:#?}", surface.candidates);
        assert_eq!(surface.candidates[0].evidence, Evidence::Learned);
        let (learned_key, _) = surface.keyed().next().expect("the tile");
        assert_eq!(
            learned_key, hittable_key,
            "learning does not rename the group"
        );
        assert_eq!(
            surface.candidates[0].regions,
            vec![Rect::new(600.0, 300.0, 640.0, 340.0)]
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn a_scaled_node_covers_what_it_draws() {
        let mut app = ui_app();
        app.world_mut().spawn((
            node(100.0, 100.0, 40.0, 40.0),
            bevy_ui::UiTransform {
                scale: Vec2::splat(0.5),
                ..Default::default()
            },
        ));
        for _ in 0..2 {
            app.update();
        }
        let learned = BTreeSet::new();
        let surface = build(
            app.world(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        assert_eq!(surface.candidates.len(), 1, "{:#?}", surface.candidates);
        let got = surface.candidates[0].regions[0];
        let want = Rect::new(110.0, 110.0, 130.0, 130.0);
        assert!(
            got.min.abs_diff_eq(want.min, 0.01) && got.max.abs_diff_eq(want.max, 0.01),
            "{got:?}"
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn on_screen_sprites_are_hittable_for_clicks_and_drags() {
        use bevy::color::Color;
        use bevy_app::prelude::*;
        use bevy_camera::prelude::Camera2d;
        use bevy_sprite::Sprite;
        use bevy_transform::prelude::Transform;

        let mut app = App::new();
        app.add_plugins(
            bevy::DefaultPlugins
                .build()
                .disable::<bevy_winit::WinitPlugin>(),
        );
        // No GPU here: render systems missing their device must not
        // abort the test.
        app.set_error_handler(bevy_ecs::error::warn);
        // The driver registers the injected marker the camera pick
        // filters on; without it the pick's query cannot be built.
        app.world_mut()
            .register_component::<crate::injected::HarnessInjected>();
        app.add_systems(Startup, |mut commands: Commands| {
            // No render target resolves without a GPU: preset what
            // the camera would compute for a 1280x720 window.
            let size = bevy_math::UVec2::new(1280, 720);
            commands.spawn((
                Camera2d,
                bevy_camera::Camera {
                    computed: bevy_camera::ComputedCameraValues {
                        target_info: Some(bevy_camera::RenderTargetInfo {
                            physical_size: size,
                            scale_factor: 1.,
                        }),
                        ..Default::default()
                    },
                    viewport: Some(bevy_camera::Viewport {
                        physical_size: size,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ));
            // On screen, two of one archetype: centered at the window
            // center and 100 px right of it (y up in world space).
            for x in [0.0, 100.0] {
                commands.spawn((
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(x, 0., 0.),
                ));
            }
            // Off screen: not a candidate.
            commands.spawn((
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(5000., 0., 0.),
            ));
            // Click-through: not a candidate.
            commands.spawn((
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(-200., 0., 0.),
                bevy_picking::Pickable::IGNORE,
            ));
            // A click observer on the sprite declares it.
            commands
                .spawn((
                    bevy_ecs::name::Name::new("Card"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    bevy_picking::Pickable::default(),
                    Transform::from_xyz(0., 200., 0.),
                ))
                .observe(|_: On<bevy_picking::events::PointerClick>| {});
            // An observer on a sprite without `Pickable`: sprite picking
            // never delivers its event, so it is only a raw-cursor
            // (hittable) target.
            commands
                .spawn((
                    bevy_ecs::name::Name::new("Ghost"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(-500., 250., 0.),
                ))
                .observe(|_: On<bevy_picking::events::PointerClick>| {});
            // Declared but disabled: no candidate, not even hittable.
            commands
                .spawn((
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(-300., 200., 0.),
                    crate::input::adapter::InteractionDisabled,
                ))
                .observe(|_: On<bevy_picking::events::PointerClick>| {});
            // An observer on a parent with no renderable (a scene
            // root) declares its rendered children.
            commands
                .spawn((
                    bevy_ecs::name::Name::new("Root"),
                    Transform::from_xyz(300., 200., 0.),
                    bevy_camera::visibility::Visibility::default(),
                ))
                .observe(|_: On<bevy_picking::events::PointerClick>| {})
                .with_child((
                    bevy_mesh::Mesh2d::default(),
                    Transform::default(),
                    bevy_camera::primitives::Aabb::from_min_max(
                        bevy_math::Vec3::new(-10., -10., 0.),
                        bevy_math::Vec3::new(10., 10., 0.),
                    ),
                ));
            // A world piece that drags (and does nothing on click).
            commands
                .spawn((
                    bevy_ecs::name::Name::new("Piece"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    bevy_picking::Pickable::default(),
                    Transform::from_xyz(400., -100., 0.),
                ))
                .observe(|_: On<bevy_picking::events::PointerDragStart>| {});
            // A drop-only observer waits for a drag: it is no declared
            // click, its sprite stays hittable, and drags aim at it.
            commands
                .spawn((
                    bevy_ecs::name::Name::new("Pile"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    bevy_picking::Pickable::default(),
                    Transform::from_xyz(-400., -100., 0.),
                ))
                .observe(|_: On<bevy_picking::events::PointerDragDrop>| {});
            // Drawn by another camera's layer: not projected here.
            commands.spawn((
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(-300., -200., 0.),
                bevy_camera::visibility::RenderLayers::layer(1),
            ));
        });
        app.finish();
        app.cleanup();
        for _ in 0..3 {
            app.update();
        }
        let learned = BTreeSet::new();
        let surface = build(
            app.world(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        let sprites: Vec<&Candidate> = surface
            .candidates
            .iter()
            .filter(|c| c.label == "sprite" && c.regions.len() == 2)
            .collect();
        assert_eq!(sprites.len(), 2, "{:#?}", surface.candidates);
        assert!(matches!(sprites[0].gesture, Gesture::Click { .. }));
        assert!(matches!(sprites[1].gesture, Gesture::Drag { to: None, .. }));
        let c = surface.window * 0.5;
        assert_eq!(
            sprites[0].regions,
            vec![
                Rect::from_center_size(c, Vec2::new(40., 30.)),
                Rect::from_center_size(c + Vec2::new(100., 0.), Vec2::new(40., 30.)),
            ]
        );
        assert!(sprites.iter().all(|s| s.evidence == Evidence::Hittable));
        let card: Vec<&Candidate> = surface
            .candidates
            .iter()
            .filter(|c| c.label == "Card")
            .collect();
        assert_eq!(card.len(), 1, "{:#?}", surface.candidates);
        assert_eq!(card[0].evidence, Evidence::Declared);
        assert_eq!(
            card[0].regions,
            vec![Rect::from_center_size(
                c - Vec2::new(0., 200.),
                Vec2::new(40., 30.)
            )]
        );
        let root: Vec<&Candidate> = surface
            .candidates
            .iter()
            .filter(|c| c.label == "Root")
            .collect();
        assert_eq!(root.len(), 1, "{:#?}", surface.candidates);
        assert_eq!(root[0].evidence, Evidence::Declared);
        let want = Rect::from_center_size(c + Vec2::new(300., -200.), Vec2::new(20., 20.));
        let got = root[0].regions[0];
        assert!(
            root[0].regions.len() == 1
                && got.min.abs_diff_eq(want.min, 0.01)
                && got.max.abs_diff_eq(want.max, 0.01),
            "{:?}",
            root[0].regions
        );
        let pile = Rect::from_center_size(c + Vec2::new(-400., 100.), Vec2::new(40., 30.));
        let near = |a: Vec2, b: Vec2| a.abs_diff_eq(b, 0.01);
        assert!(
            surface.candidates.iter().any(|x| x.label == "sprite"
                && x.evidence == Evidence::Hittable
                && x.regions.len() == 1
                && near(x.regions[0].center(), pile.center())),
            "{:#?}",
            surface.candidates
        );
        let piece: Vec<&Candidate> = surface
            .candidates
            .iter()
            .filter(|x| x.label == "Piece")
            .collect();
        assert_eq!(piece.len(), 1, "{:#?}", surface.candidates);
        assert!(
            matches!(piece[0].gesture, Gesture::Drag { to: Some(to), .. } if near(to, pile.center())),
            "{:?}",
            piece[0].gesture
        );
        assert!(
            !surface.candidates.iter().any(|x| x.label == "Ghost"),
            "{:#?}",
            surface.candidates
        );
        // Card, Root, Piece's drag, and the hittable clicks and drags
        // of the pair, the pile and the ghost.
        assert_eq!(surface.candidates.len(), 9, "{:#?}", surface.candidates);

        // Once the sprites' archetype reacted, they are learned.
        let learned = BTreeSet::from([sprites[0].archetype.clone().unwrap()]);
        let surface = build(
            app.world(),
            &SurfaceInputs {
                keys: KeyEvidence::default(),
                mouse_buttons: &[],
                learned: &learned,
                pads: PadEvidence::default(),
            },
        );
        // Clicks are promoted; drags were never seen reacting.
        let sprites: Vec<(&Gesture, Evidence)> = surface
            .candidates
            .iter()
            .filter(|c| c.label == "sprite" && c.regions.len() == 2)
            .map(|c| (&c.gesture, c.evidence))
            .collect();
        assert!(
            matches!(
                sprites[..],
                [
                    (Gesture::Click { .. }, Evidence::Learned),
                    (Gesture::Drag { .. }, Evidence::Hittable)
                ]
            ),
            "{sprites:?}"
        );
    }
}
