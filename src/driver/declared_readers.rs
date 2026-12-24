//! Input-reader capability adapter (`input-readers`): Leafwing and BEI
//! declared-reader runtime state, per-frame observation, the BEI key-surface
//! bridge for the explorer, and final-run reconciliation. Feature gates live
//! here; the driver loop only calls this adapter.

use super::explorer::ExplorerChordsPads;
use bevy_app::App;
use bevy_ecs::prelude::*;

/// The BEI-declared KEY surface (`input-readers`), captured post-
/// update by the driver loop from `discovery::bei::read_declared`
/// for the explorer's declared-surface seeding. The bot's
/// in-schedule code cannot reach driver-loop locals, and seeding
/// the explorer pool from the game's real intent surface is exactly
/// this kind of one-way, one-writer channel. Holds KEY-ELIGIBLE
/// canonical names only (bare Keyboard / MouseButton with empty
/// mod_keys; motion/wheel/gamepad/AnyKey/Custom/None never seed a
/// key-press pool).
#[cfg(feature = "input-readers")]
#[derive(Resource, Default)]
pub(super) struct BeiKeySurface {
    /// Canonical key names, deterministically ordered (reader row
    /// order — context entity, action entity, binding entity).
    pub(super) keys: Vec<String>,
}

#[cfg(feature = "input-readers")]
#[derive(Default)]
struct LeafwingState {
    declared: Vec<crate::discovery::lw::LwDeclaration>,
    tap_stats: Vec<crate::discovery::lw::LwTapStats>,
    declared_captured: bool,
}

#[cfg(feature = "input-readers")]
#[derive(Default)]
struct BeiState {
    declared: Vec<crate::discovery::bei::BeiDeclaration>,
    run_stats: Vec<crate::discovery::bei::BeiRunStat>,
    declared_captured: bool,
}

/// Loop-owned declared-reader state. Absent-capability builds carry a
/// zero-sized value and all adapter methods are no-ops.
#[derive(Default)]
pub(super) struct DeclaredReaders {
    #[cfg(feature = "input-readers")]
    leafwing: LeafwingState,
    #[cfg(feature = "input-readers")]
    bei: BeiState,
}

/// Per-run report contribution computed by [`DeclaredReaders::finalize`].
pub(super) struct DeclaredReadersOutcome {
    #[cfg(feature = "input-readers")]
    pub(super) lw_declared: Vec<crate::discovery::lw::LwDeclaration>,
    #[cfg(feature = "input-readers")]
    pub(super) lw_tap_stats: Vec<crate::discovery::lw::LwTapStats>,
    #[cfg(feature = "input-readers")]
    pub(super) lw_reconciled: Option<crate::discovery::lw::ReconciledLw>,
    #[cfg(feature = "input-readers")]
    pub(super) bei_declared: Vec<crate::discovery::bei::BeiDeclaration>,
    #[cfg(feature = "input-readers")]
    pub(super) bei_run_stats: Vec<crate::discovery::bei::BeiRunStat>,
    #[cfg(feature = "input-readers")]
    pub(super) bei_findings: Option<Vec<crate::discovery::bei::BeiFinding>>,
}

impl DeclaredReaders {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Install the resources the input readers need before the run starts.
    pub(super) fn install(&mut self, app: &mut App) {
        #[cfg(feature = "input-readers")]
        app.insert_resource(BeiKeySurface::default());
        #[cfg(not(feature = "input-readers"))]
        let _ = app;
    }

    /// Post-update observation for every captured frame.
    pub(super) fn observe(&mut self, app: &mut App) {
        #[cfg(feature = "input-readers")]
        {
            observe_leafwing(
                app,
                &mut self.leafwing.declared,
                &mut self.leafwing.tap_stats,
                &mut self.leafwing.declared_captured,
            );
            observe_bei(
                app,
                &mut self.bei.declared,
                &mut self.bei.run_stats,
                &mut self.bei.declared_captured,
            );
        }
        #[cfg(not(feature = "input-readers"))]
        let _ = app;
    }

    /// Declared chords and pads for the explorer surface, re-read every frame.
    pub(super) fn bound_chords_pads(&self) -> ExplorerChordsPads {
        #[cfg(feature = "input-readers")]
        {
            explorer_bound_chords_pads(&self.leafwing.declared, &self.bei.declared)
        }
        #[cfg(not(feature = "input-readers"))]
        {
            ExplorerChordsPads::default()
        }
    }

    /// Finalize reconciliation and hand the report its declared-reader rows.
    pub(super) fn finalize(self) -> DeclaredReadersOutcome {
        #[cfg(feature = "input-readers")]
        {
            // Deterministic ordering: stats accumulate in registry-walk order,
            // which is registration-stable within a run but sort anyway so
            // byte-stability holds across the double run.
            let mut lw_tap_stats = self.leafwing.tap_stats;
            lw_tap_stats
                .sort_by(|a, b| (&a.action_map, &a.action).cmp(&(&b.action_map, &b.action)));
            lw_tap_stats.dedup();
            // Leafwing reconcile on EVERY run (lw-reader): declared bindings
            // joined with this run's intent-tap evidence. The alarm channel
            // (`declared_but_dead`: proven-dead wiring) needs no probe data.
            // No independent liveness evidence exists, so no
            // `context_unverified` grade is emitted (it would otherwise flag
            // every working binding).
            let lw_reconciled = if self.leafwing.declared.is_empty() && lw_tap_stats.is_empty() {
                None
            } else {
                Some(crate::discovery::lw::reconcile_without_liveness(
                    &crate::discovery::lw::LwRunEvidence {
                        declared: self.leafwing.declared.clone(),
                        stats: lw_tap_stats.clone(),
                    },
                ))
            };
            // BEI reconcile (`input-readers`): declared bindings joined with
            // run tap evidence — DeclaredButDead alarms per the locked
            // six-clause conjunction, plus chord-class and
            // context-inactive notes.
            let bei_findings = if self.bei.declared.is_empty() && self.bei.run_stats.is_empty() {
                None
            } else {
                Some(crate::discovery::bei::reconcile(
                    &self.bei.declared,
                    &self.bei.run_stats,
                ))
            };
            DeclaredReadersOutcome {
                lw_declared: self.leafwing.declared,
                lw_tap_stats,
                lw_reconciled,
                bei_declared: self.bei.declared,
                bei_run_stats: self.bei.run_stats,
                bei_findings,
            }
        }
        #[cfg(not(feature = "input-readers"))]
        {
            DeclaredReadersOutcome {}
        }
    }
}

/// The declared key surface captured into the world's [`BeiKeySurface`].
/// Empty when the reader capability is not compiled in.
pub(super) fn bound_keys(world: &World) -> Vec<String> {
    #[cfg(feature = "input-readers")]
    {
        world
            .get_resource::<BeiKeySurface>()
            .map(|b| b.keys.clone())
            .unwrap_or_default()
    }
    #[cfg(not(feature = "input-readers"))]
    {
        let _ = world;
        Vec::new()
    }
}

/// Whether the driver should stop polling the Leafwing declared
/// tier and LATCH the read. Polling stops only once the read is
/// worth keeping: a read with at least one NON-PAD row. A pad-only
/// InputMap at boot (the chord work made `read_declared` return its
/// rows) keeps the poll alive, so a keyboard InputMap spawned later
/// is still read. While polling continues, the latest read is kept
/// either way — the pad rows are real evidence and must reach
/// `PlaytestReport::lw_declared`.
#[cfg(feature = "input-readers")]
fn lw_should_capture(declared: &[crate::discovery::lw::LwDeclaration]) -> bool {
    declared
        .iter()
        .any(|row| !crate::discovery::lw::is_pad_row(row))
}

/// Whether a fresh Leafwing read REPLACES the kept one while
/// unlatched. ALWAYS while the kept read is EMPTY (nothing to lose:
/// main polled-and-stored every frame). Otherwise only a NON-SMALLER
/// read does: if the map despawns (or a transient empty read races
/// it), the rows already seen are real evidence and must survive to
/// the report; keeping the last non-empty read is monotone (a later
/// read is the same map's superset-or-equal in practice).
#[cfg(feature = "input-readers")]
fn lw_read_replaces(kept: usize, fresh: usize) -> bool {
    kept == 0 || fresh >= kept
}

/// Whether the loop STORES a fresh unlatched read, superseding the
/// kept rows. A fresh read bearing ANY non-pad row ALWAYS wins: it
/// is the latching keyboard/mouse evidence, and a stale larger pad
/// read must not eat it — a 1-row keyboard map arriving after a
/// 3-row pad map latches AND its rows reach the report. A pad-only
/// fresh read falls back to the size rule: the already-kept rows
/// are real evidence a smaller read must not erase.
#[cfg(feature = "input-readers")]
fn lw_fresh_read_wins(kept: usize, fresh: &[crate::discovery::lw::LwDeclaration]) -> bool {
    lw_should_capture(fresh) || lw_read_replaces(kept, fresh.len())
}

#[cfg(feature = "input-readers")]
fn observe_leafwing(
    app: &mut App,
    declared_state: &mut Vec<crate::discovery::lw::LwDeclaration>,
    tap_stats: &mut Vec<crate::discovery::lw::LwTapStats>,
    captured: &mut bool,
) {
    if !*captured {
        let declared = crate::discovery::lw::read_declared(app.world());
        if lw_fresh_read_wins(declared_state.len(), &declared) {
            *declared_state = declared.clone();
        }
        if lw_should_capture(&declared) {
            *captured = true;
        }
    }
    let pressed = crate::discovery::lw::pressed_keys_this_frame(app.world());
    let held = crate::discovery::lw::held_inputs_this_frame(app.world());
    crate::discovery::lw::tap_manager_pipeline(
        app.world(),
        &pressed,
        &held,
        declared_state,
        tap_stats,
    );
}

#[cfg(feature = "input-readers")]
fn observe_bei(
    app: &mut App,
    declared_state: &mut Vec<crate::discovery::bei::BeiDeclaration>,
    run_stats: &mut Vec<crate::discovery::bei::BeiRunStat>,
    captured: &mut bool,
) {
    if !*captured {
        let declared = crate::discovery::bei::read_declared(app.world());
        if !declared.is_empty() {
            *declared_state = declared;
            *captured = true;
            if let Some(mut res) = app.world_mut().get_resource_mut::<BeiKeySurface>() {
                res.keys = crate::discovery::bei::declared_key_pool(declared_state);
            }
        }
    }
    for row in crate::discovery::bei::tap_manager_pipeline(
        app.world(),
        crate::discovery::bei::pressed_keys_this_frame(app.world()),
    ) {
        row.absorb_into(run_stats);
    }
}

/// Chords whose members include no POISON_KEYS member, the filter
/// single keys get in the code and bound tiers: a chord holding Escape
/// or Tab leaves the screen as surely as the bare key.
#[cfg(feature = "input-readers")]
fn explorer_poison_free_chords(mut chords: Vec<Vec<String>>) -> Vec<Vec<String>> {
    chords.retain(|c| {
        !c.iter()
            .any(|k| crate::discovery::source_scan::POISON_KEYS.contains(&k.as_str()))
    });
    chords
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

/// The Leafwing declared-tier LATCH rule (`input-readers`): the
/// driver captures once and stops re-reading, so it may latch only
/// on a read worth keeping — one with a NON-PAD row. A pad-only
/// InputMap at boot must NOT latch (a keyboard map spawned later
/// would never be read). While unlatched, the loop still STORES
/// each read: the pad rows are real
/// evidence and must reach `PlaytestReport::lw_declared`.
#[cfg(all(test, feature = "input-readers"))]
mod lw_latch_tests {
    use crate::discovery::lw::LwDeclaration;

    fn row(kind: &str, input: &str) -> LwDeclaration {
        LwDeclaration {
            action: "Jump".to_string(),
            input: input.to_string(),
            input_kind: kind.to_string(),
            chord: false,
            chord_group: None,
            chord_raw_len: 0,
            action_map: "test::GameAction".to_string(),
        }
    }

    #[test]
    fn a_pad_only_read_never_latches() {
        // Boot with a pad-only InputMap: rows exist (the chord work
        // kept them), but not one is readable as a key/mouse
        // binding — the driver keeps polling instead of latching.
        let pad_only = vec![row("GamepadButton", "south")];
        assert!(
            !super::lw_should_capture(&pad_only),
            "a pad-only map must not latch"
        );
        assert!(
            !super::lw_should_capture(&[]),
            "an empty read never latches"
        );
    }

    #[test]
    fn the_first_non_pad_row_latches() {
        // A mixed read: any keyboard/mouse row is worth keeping.
        let mixed = vec![row("GamepadAxis", "left_stick_x"), row("KeyCode", "KeyW")];
        assert!(
            super::lw_should_capture(&mixed),
            "one non-pad row is enough to latch"
        );
        // A keyboard-only read latches, as it always did.
        let keyboard = vec![row("KeyCode", "KeyW")];
        assert!(super::lw_should_capture(&keyboard));
    }

    /// Once rows have been seen, a smaller pad-only read never overwrites
    /// them — a despawning pad-only map (leaving an empty read) does
    /// not erase the evidence already collected; an equal or larger
    /// read does replace.
    #[test]
    fn a_smaller_read_never_overwrites_kept_rows() {
        assert!(super::lw_read_replaces(0, 1), "growth replaces");
        assert!(super::lw_read_replaces(2, 2), "equal replaces");
        assert!(
            !super::lw_read_replaces(2, 0),
            "an empty read after a despawn keeps the seen rows"
        );
        assert!(
            !super::lw_read_replaces(3, 1),
            "a shrinking read keeps the bigger, already-seen evidence"
        );
        assert!(
            super::lw_read_replaces(0, 0),
            "empty kept, empty fresh: replaces (nothing to lose)"
        );
    }

    /// The store decision is decoupled from the latch decision. A latching (non-pad-bearing) read ALWAYS
    /// stores before latching — a 1-row keyboard map after a 3-row
    /// pad map must reach the report, not be eaten by the size rule;
    /// a pad-only fresh read still needs the size rule against the
    /// kept rows.
    #[test]
    fn a_latching_read_always_stores_even_when_smaller() {
        // Kept: a 3-row pad read. Fresh: a 1-row KEYBOARD read —
        // smaller, but it latches, so its rows must be stored.
        let pad_rows = vec![
            row("GamepadButton", "south"),
            row("GamepadButton", "north"),
            row("GamepadButton", "west"),
        ];
        let keyboard_fresh = vec![row("KeyCode", "KeyW")];
        assert!(
            super::lw_fresh_read_wins(pad_rows.len(), &keyboard_fresh),
            "a smaller LATCHING read still stores: keyboard evidence beats the size rule"
        );
        // Pad-only fresh reads keep the size rule: a shrinking pad
        // read must not erase the kept rows.
        let pad_fresh = vec![row("GamepadButton", "south")];
        assert!(
            !super::lw_fresh_read_wins(pad_rows.len(), &pad_fresh),
            "a smaller pad-only read keeps the bigger, already-seen evidence"
        );
        // Equal-size pad read: replaces (monotone).
        assert!(super::lw_fresh_read_wins(pad_rows.len(), &pad_rows.clone()));
        // Empty kept: everything wins.
        assert!(super::lw_fresh_read_wins(0, &pad_fresh));
        assert!(
            super::lw_fresh_read_wins(0, &[]),
            "nothing kept, nothing fresh: a store is a no-op either way"
        );
    }
}
