use super::*;

// ---------------------------------------------------------------------------
// The L4 temporal operator: response — resource-leaf episode rule on
// the stagnant_resource recorder doctrine (O5, judgement layer).
//
// It watches a NUMERIC LEAF on a reflected resource and judges a
// TEMPORAL OBLIGATION against a driver clock (the frame clock in
// seconds by default, a declared resource leaf otherwise — the
// pairwise grammar). The window soaks in the DRIVER'S OWN UNITS, the
// harness never converts through `tps`; non-advancing drivers freeze
// windows, retreating drivers reset them, and observation gaps
// (absent resource, non-finite sample, absent driver) break
// continuity so no obligation is judged across unknowable time.
//
// Verdict doctrine:
// - response: arms when the leaf rises above `arm_above`; the
//   obligation is a fall by ≥ `drop` from the ARMED value within
//   `window_s` of driver advance. The deadline is INCLUSIVE: a
//   servicing fall observed at elapsed ≤ `window_s` fulfils, while
//   elapsed > `window_s` is late (even if the fall arrives on that
//   late frame) and an unserviced obligation whose elapsed span
//   reaches `window_s` fails. One finding per unfulfilled arming,
//   signature = worst shortfall (drop − largest achieved fall).
//   Never-armed is green (the fixture owns the trigger-proof).
//
// The growth-family siblings (growing_since, stays, declared_reset)
// were retired: no scenario-level catch anywhere in the validation
// campaigns. This module keeps the shared
// recorder machinery alive for `response` alone.
//
// A single-App run closes still-open temporal stretches at run end via
// `close_temporal_episodes`, judging the span that accrued before the
// run-end audit; there are no cross-App carry/reset boundaries.
// ---------------------------------------------------------------------------

/// One frame's temporal-operator observation for one invariant
/// (the owned-data phase-split doctrine: no world borrow crosses
/// the read/write seam).
struct T4Outcome {
    /// The watched leaf's value (present when resource + path
    /// resolved this frame).
    watched: Option<f64>,
    /// The driver sample (frame-clock seconds, or the declared
    /// driver leaf). `None` = a gap this frame.
    driver: Option<f64>,
    /// First config error this frame, if any.
    config_error: Option<String>,
}

/// Bookkeeping for the L4 temporal operator (the
/// stagnant_resource doctrine: per-frame recorder ownership, one
/// state machine per invariant, full-series observability flags
/// for the vacuity audit).
#[derive(Resource, Default)]
pub(crate) struct TemporalBookkeeping {
    /// Invariant name → the resource AND watched leaf resolved in
    /// at least one observed frame (existence evidence; the
    /// audit's anti-vacuity input).
    pub matched: std::collections::HashSet<String>,
    /// Invariant name → a resolution/config failure was seen
    /// during the run (already reported as `oracle_error`); the
    /// audit suppresses its vacuity entry so the game is not
    /// blamed twice.
    pub config_errored: std::collections::HashSet<String>,
    /// Invariant name → the once-per-error-class seen-set for
    /// `report_config_error_once` (this book owns recurrence
    /// folding the same way `WatchedResources::oracle_error_seen`
    /// does for the resource tier).
    pub oracle_error_seen: std::collections::HashSet<String>,
    /// Invariant name → a prior frame was only partially observed
    /// (absent resource, non-finite sample, absent driver): the
    /// obligation clock cannot span it. A gap-resume frame re-seeds
    /// state instead of folding a cross-gap delta.
    pub gaps: std::collections::HashSet<String>,
    /// Invariant name → run-total positive driver advance (held
    /// evidence; also proves the run COULD elapse obligations —
    /// a run whose driver never advanced proves nothing temporal
    /// either way).
    pub driver_total_advance: std::collections::HashMap<String, f64>,
    /// Invariant name → run-total fully observed frames (held
    /// evidence).
    pub frames_matched: std::collections::HashMap<String, u64>,
    /// Invariant name → the worst run-total sample, with the
    /// frame FIRST seen at (the extrema doctrine): response —
    /// the largest fall achieved while armed (the "how close to
    /// servicing" trace). Finding-grade samples ride the findings;
    /// this is the passing run's near-miss trace.
    pub worst_sample: std::collections::HashMap<String, (f64, u64)>,
    /// Invariant name → per-invariant state machine (cleared at
    /// every fresh-App episode boundary, like a gap).
    pub machines: std::collections::HashMap<String, T4Machine>,
}

/// The per-invariant temporal state machine. `last` is the
/// previous fully-observed (watched, driver) sample — the seam
/// every driver-delta is attributed across.
pub(crate) struct T4Machine {
    /// The previous fully-observed (watched, driver) sample.
    last: Option<(f64, f64)>,
    /// The frame of the last fully-observed sample (the drain's
    /// honest report frame — the judgment moment at run end).
    last_frame: u64,
    /// The operator phase.
    phase: T4Phase,
}

/// The operator phasing.
pub(crate) enum T4Phase {
    /// response: idle (re-arms on the next rise above arm_above).
    ResponseIdle,
    /// response: armed at `armed_value` since `origin_driver`;
    /// `best_fall` = the largest fall achieved from the armed
    /// value so far (the shortfall signature's input).
    ResponseArmed {
        armed_value: f64,
        origin_driver: f64,
        best_fall: f64,
    },
}

/// Driver-loop recorder for the L4 temporal operator (the
/// stagnant_resource recorder doctrine verbatim: read phase
/// resolves leaves against the registry, write phase folds into
/// the per-invariant machine).
pub(crate) fn record_temporal_operators(world: &mut World, frame: u64, tps: u64) {
    let invariants: Vec<Invariant> = world
        .get_resource::<ScenarioInvariants>()
        .map(|invariants| {
            invariants
                .0
                .iter()
                .filter(|i| i.rule == InvariantRule::Response)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if invariants.is_empty() {
        return;
    }
    let Some(atr) = world.get_resource::<AppTypeRegistry>().cloned() else {
        world.resource_scope(|world, mut book: Mut<TemporalBookkeeping>| {
            let mut violations = world.resource_mut::<RunViolations>();
            for inv in &invariants {
                book.config_errored.insert(inv.name.clone());
                let why = &no_atr_message("L4 temporal operators");
                report_config_error_once(
                    &mut violations.0,
                    &mut book.oracle_error_seen,
                    &inv.name,
                    why,
                    frame,
                );
            }
        });
        return;
    };
    let registry = atr.0.read();
    let mut outcomes: Vec<T4Outcome> = Vec::with_capacity(invariants.len());
    for inv in &invariants {
        outcomes.push(eval_temporal(world, &registry, inv, frame, tps));
    }
    drop(registry);
    world.resource_scope(|world, mut book: Mut<TemporalBookkeeping>| {
        let mut violations = world.resource_mut::<RunViolations>();
        for (inv, outcome) in invariants.iter().zip(outcomes.iter()) {
            apply_t4_outcome(inv, outcome, frame, &mut book, &mut violations.0);
        }
    });
}

/// Read-phase evaluation of one L4 invariant: resolve the watched
/// leaf and the driver sample.
fn eval_temporal(
    world: &World,
    registry: &TypeRegistry,
    inv: &Invariant,
    frame: u64,
    tps: u64,
) -> T4Outcome {
    let err = |why: String| T4Outcome {
        watched: None,
        driver: None,
        config_error: Some(why),
    };
    let Some(resource_name) = inv.resource.as_deref() else {
        return err("temporal operators require 'resource' (validated)".into());
    };
    let Some(watched_path) = inv.path.as_deref() else {
        return err("temporal operators require 'path' (validated)".into());
    };
    let resource = match reflect_resource(world, registry, resource_name) {
        Ok(ResourceView::Value(r)) => r,
        Ok(ResourceView::Absent) => {
            // Late-arrival/removal/teardown: a gap, never an
            // error (the post-run audit decides vacuity).
            return T4Outcome {
                watched: None,
                driver: None,
                config_error: None,
            };
        }
        Err(why) => return err(why),
    };
    let watched = match reflect_numeric_path(resource, watched_path, "resource") {
        Ok(v) => v,
        Err(why) => return err(why),
    };
    let driver = match (inv.driver_resource.as_deref(), inv.driver_path.as_deref()) {
        (Some(res_name), Some(path)) => {
            match sample_declared_driver(world, registry, res_name, path) {
                Ok(Some(v)) => Some(v),
                // Absent resource / non-finite sample: a gap, not
                // an error (the pairwise doctrine).
                Ok(None) => None,
                Err(why) => return err(why),
            }
        }
        (None, None) => frame_clock(frame, tps),
        // Validation guarantees both halves or neither; defensive
        // only.
        _ => return err("temporal driver needs both halves (validated)".into()),
    };
    T4Outcome {
        watched: Some(watched),
        driver,
        config_error: None,
    }
}

/// Write-phase fold of one frame's temporal outcome. Owns ALL
/// verdict logic; held evidence is a pure side-read (computed
/// before the machines consume the frame).
fn apply_t4_outcome(
    inv: &Invariant,
    outcome: &T4Outcome,
    frame: u64,
    book: &mut TemporalBookkeeping,
    violations: &mut crate::state::Violations,
) {
    if let Some(why) = &outcome.config_error {
        book.config_errored.insert(inv.name.clone());
        report_config_error_once(
            violations,
            &mut book.oracle_error_seen,
            &inv.name,
            &format!("invariant '{}': {why}", inv.name),
            frame,
        );
        return;
    }
    // Absent resource = a gap (late arrival, teardown): no
    // attributable observation this frame.
    let Some(watched_value) = outcome.watched else {
        book.gaps.insert(inv.name.clone());
        return;
    };
    // Absent/non-finite driver = a gap: the window math cannot
    // span it (the sample_declared_driver doctrine: non-finite
    // driver samples arrive as None).
    let Some(driver_value) = outcome.driver else {
        book.gaps.insert(inv.name.clone());
        return;
    };
    if !watched_value.is_finite() || !driver_value.is_finite() {
        // The stagnant NaN doctrine: a non-finite WATCHED sample
        // poisons every later comparison, and folding across the
        // frame would credit driver advance that was never
        // witnessed. Judge loudly (once) and treat the frame as a
        // GAP: the next clean sample re-seeds the machine.
        book.gaps.insert(inv.name.clone());
        if !book.config_errored.contains(&inv.name) {
            book.config_errored.insert(inv.name.clone());
            let (owner, path) = if !watched_value.is_finite() {
                (
                    inv.resource.as_deref().unwrap_or("?"),
                    inv.path.as_deref().unwrap_or("?"),
                )
            } else {
                (
                    inv.driver_resource.as_deref().unwrap_or(""),
                    inv.driver_path.as_deref().unwrap_or(""),
                )
            };
            let driver_note = if watched_value.is_finite() {
                format!(
                    "driver {}.{} went non-finite",
                    if owner.is_empty() {
                        "frame clock"
                    } else {
                        owner
                    },
                    if path.is_empty() { "(seconds)" } else { path }
                )
            } else {
                format!("watched leaf {owner}.{path} went non-finite")
            };
            report_config_error_once(
                violations,
                &mut book.oracle_error_seen,
                &inv.name,
                &format!(
                    "invariant '{}': {driver_note} — the temporal operator \
                     cannot judge it (investigate the game's arithmetic: division \
                     by zero, uninitialized accumulator); later non-finite \
                     samples are covered by this one finding",
                    inv.name
                ),
                frame,
            );
        }
        return;
    }
    book.matched.insert(inv.name.clone());
    *book.frames_matched.entry(inv.name.to_string()).or_insert(0) += 1;
    // Phase-split inside the book: take the machine OUT (no
    // aliased borrows — t4_step needs `book` for the held
    // trackers) and put it back after the fold.
    let mut machine = book
        .machines
        .remove(&inv.name)
        .unwrap_or_else(|| T4Machine {
            last: None,
            last_frame: frame,
            phase: t4_initial_phase(inv),
        });
    // Continuity: a gap-resume frame carries NO attributable
    // advance (whatever happened during the gap is unknowable).
    let gap_resume = book.gaps.remove(&inv.name);
    if gap_resume {
        t4_reseed(&mut machine, watched_value, driver_value);
        book.machines.insert(inv.name.clone(), machine);
        return;
    }
    // Held evidence: the run-total positive advance, attributed
    // exactly the way the machines attribute it (across the
    // `last` seam, positive deltas only, retreats never debit).
    if let Some((_, last_driver)) = machine.last {
        let delta = driver_value - last_driver;
        if delta > 0.0 {
            *book
                .driver_total_advance
                .entry(inv.name.clone())
                .or_insert(0.0) += delta;
        }
    }
    t4_step(
        &mut machine,
        inv,
        watched_value,
        driver_value,
        frame,
        book,
        violations,
    );
    book.machines.insert(inv.name.clone(), machine);
}

/// The seed phase for a fresh machine (validation guarantees the
/// operator fields; the Options are defensive only).
fn t4_initial_phase(_inv: &Invariant) -> T4Phase {
    T4Phase::ResponseIdle
}

/// Seed/re-seed the machine after a continuity break (gap resume
/// — the first observed frame has `last = None` and seeds inside
/// `t4_step` instead).
fn t4_reseed(machine: &mut T4Machine, watched_value: f64, driver_value: f64) {
    machine.last = Some((watched_value, driver_value));
    // An armed obligation's window cannot span a gap: disarm
    // without a finding (unknowable, not guilty — the obligation
    // re-arms on the next rise).
    machine.phase = T4Phase::ResponseIdle;
}

/// One step of the machine on a continuous observed frame.
fn t4_step(
    machine: &mut T4Machine,
    inv: &Invariant,
    watched_value: f64,
    driver_value: f64,
    frame: u64,
    book: &mut TemporalBookkeeping,
    violations: &mut crate::state::Violations,
) {
    let window_s = inv.window_s.map(|w| w as f64).unwrap_or(f64::INFINITY);
    let driver_label = t4_driver_label(inv);
    let resource_label = format!(
        "{}.{}",
        inv.resource.as_deref().unwrap_or("?"),
        inv.path.as_deref().unwrap_or("?")
    );
    // First observed frame (or the machine's bookkeeping seam is
    // empty): seed `last` and the operator's resting state.
    let Some((_, last_driver)) = machine.last else {
        machine.last = Some((watched_value, driver_value));
        machine.last_frame = frame;
        return;
    };
    let driver_delta = driver_value - last_driver;
    // Consume the observed sample: every subsequent delta is
    // measured from HERE (the stagnant doctrine — the sample is
    // consumed even on retreat/freeze so no advance is
    // double-counted).
    machine.last = Some((watched_value, driver_value));
    machine.last_frame = frame;
    // Retreat: the clock rewinds — no obligation can elapse
    // across a rewind. Disarm without a finding (seek/replay:
    // demand observed, time rewound — unverifiable, not guilty).
    // Re-arms on the next rise above arm_above.
    if driver_delta < 0.0 {
        machine.phase = T4Phase::ResponseIdle;
        return;
    }
    // Freeze (delta == 0): time stopped — no window advances.
    // Window ELAPSE judgments all no-op; the step machinery
    // handles this naturally: `advance` guards every elapse
    // check.
    let advance = driver_delta > 0.0;
    let arm_above = inv.arm_above.unwrap_or(f64::INFINITY);
    let drop = inv.drop_amount.unwrap_or(f64::INFINITY);
    match machine.phase {
        T4Phase::ResponseIdle => {
            if watched_value > arm_above {
                machine.phase = T4Phase::ResponseArmed {
                    armed_value: watched_value,
                    origin_driver: driver_value,
                    best_fall: 0.0,
                };
            }
        }
        T4Phase::ResponseArmed {
            armed_value,
            origin_driver,
            ref mut best_fall,
        } => {
            let fall = armed_value - watched_value;
            let elapsed = driver_value - origin_driver;
            if fall > *best_fall {
                *best_fall = fall;
                // Largest achieved fall: the held trace's
                // near-miss ("how close to servicing").
                t4_track_worst(book, &inv.name, fall, frame);
            }
            if fall >= drop && elapsed <= window_s {
                // Serviced within the inclusive deadline: fulfilled,
                // back to idle (re-arms on the next rise).
                machine.phase = T4Phase::ResponseIdle;
            } else if advance && elapsed >= window_s {
                // Window elapsed unserviced (or serviced late):
                // ONE finding. The deadline check must precede
                // serving: a drop observed after `window_s` is not
                // timely. An unserviced arming's signature is the
                // shortfall; a late service met the drop after the
                // deadline and reports the late elapsed instead
                // (never a negative shortfall).
                let detail = if *best_fall >= drop {
                    format!(
                        "{resource_label} rose above arm_above \
                         {arm_above:.3} (armed at {armed_value:.3}) but \
                         fell {fall:.3} of the required {drop:.3} only \
                         after window {window_s:.3} elapsed (elapsed \
                         {elapsed:.3}) — late service; armed demand was \
                         not serviced in time (driver: {driver_label})",
                        fall = *best_fall,
                    )
                } else {
                    let shortfall = drop - *best_fall;
                    format!(
                        "{resource_label} rose above arm_above \
                         {arm_above:.3} (armed at {armed_value:.3}) but \
                         fell only {fall:.3} of the required {drop:.3} \
                         within window {window_s:.3} (shortfall \
                         {shortfall:.3}) — armed demand was not serviced \
                         in time (driver: {driver_label})",
                        fall = *best_fall,
                    )
                };
                violations.report(crate::rules::Rule::Response, &inv.name, detail, frame);
                machine.phase = T4Phase::ResponseIdle;
            }
            // Else: obligation open, window not yet
            // elapsed (or frozen).
        }
    }
}

/// Strictly-greater sample replaces; ties keep the earlier frame
/// (the extrema doctrine).
fn t4_track_worst(book: &mut TemporalBookkeeping, name: &str, value: f64, frame: u64) {
    match book.worst_sample.get(name) {
        Some((best, _)) if value <= *best => {}
        _ => {
            book.worst_sample.insert(name.to_string(), (value, frame));
        }
    }
}

/// The human-facing driver label for findings ("frame clock" or
/// "resource.path").
pub(crate) fn t4_driver_label(inv: &Invariant) -> String {
    match (inv.driver_resource.as_deref(), inv.driver_path.as_deref()) {
        (Some(res), Some(path)) => format!("{res}.{path}"),
        _ => "frame clock (seconds)".to_string(),
    }
}

/// Run-end drain for the L4 temporal operator: obligations still
/// open at the last frame are judged on the spans they accrued
/// (the pairwise drain doctrine — an open episode is a complete
/// stretch on its own).
///
/// - response: an armed obligation still open at run end is
///   judged if its span reached the window (the run ending is
///   not a service; time simply ran out).
pub(crate) fn close_temporal_episodes(world: &mut World) {
    let invariants: Vec<Invariant> = world
        .get_resource::<ScenarioInvariants>()
        .map(|invariants| {
            invariants
                .0
                .iter()
                .filter(|i| i.rule == InvariantRule::Response)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if invariants.is_empty() {
        return;
    }
    world.resource_scope(|world, mut book: Mut<TemporalBookkeeping>| {
        let mut violations = world.resource_mut::<RunViolations>();
        for inv in &invariants {
            let machine = book
                .machines
                .remove(&inv.name)
                .unwrap_or_else(|| T4Machine {
                    last: None,
                    last_frame: 0,
                    phase: t4_initial_phase(inv),
                });
            let window_s = inv.window_s.map(|w| w as f64).unwrap_or(f64::INFINITY);
            let resource_label = format!(
                "{}.{}",
                inv.resource.as_deref().unwrap_or("?"),
                inv.path.as_deref().unwrap_or("?")
            );
            let driver_label = t4_driver_label(inv);
            // The last observed sample the machine consumed —
            // the drain measures accrued spans against it; a
            // machine that never observed anything is re-filed
            // untouched (the audit owns the never-resolved
            // vacuity).
            let Some((_, last_driver)) = machine.last else {
                book.machines.insert(inv.name.clone(), machine);
                continue;
            };
            let drain_frame = machine.last_frame;
            if let T4Phase::ResponseArmed {
                armed_value,
                origin_driver,
                best_fall,
            } = machine.phase
            {
                let drop = inv.drop_amount.unwrap_or(f64::INFINITY);
                let elapsed = last_driver - origin_driver;
                if best_fall < drop && elapsed >= window_s {
                    let shortfall = drop - best_fall;
                    violations.0.report(
                        crate::rules::Rule::Response,
                        &inv.name,
                        format!(
                            "{resource_label} rose above arm_above (armed \
                             at {armed_value:.3}) and stayed unserviced \
                             through run end — best fall {best_fall:.3} of \
                             required {drop:.3} within window \
                             {window_s:.3} (shortfall {shortfall:.3}; \
                             driver: {driver_label})",
                        ),
                        drain_frame,
                    );
                }
            }
            // Re-file the machine (the held collector reads
            // `worst_sample` from the book; the machine
            // itself is book-owned state either way).
            book.machines.insert(inv.name.clone(), machine);
        }
    });
}

/// Post-run audit for the L4 temporal operator. Vacuity:
/// - never resolved (resource/leaf absent the whole run): the
///   resource-tier vacuity, gating (a rule with nothing to watch
///   proves nothing).
/// - response never-armed: green — the fixture owns the
///   trigger-proof; no entry.
pub(crate) fn audit_temporal_operators(
    invariants: &[Invariant],
    book: &TemporalBookkeeping,
    last_frame: u64,
) -> Vec<crate::state::ViolationEntry> {
    let mut entries = Vec::new();
    for inv in invariants
        .iter()
        .filter(|i| i.rule == InvariantRule::Response)
    {
        if book.config_errored.contains(&inv.name) {
            continue;
        }
        if !book.matched.contains(&inv.name) {
            entries.push(vacuous_resource_entry(&inv.name, last_frame));
        }
    }
    entries
}
