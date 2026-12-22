use super::run::RunState;
use super::RunViolations;
use crate::rules::Rule;
use bevy_ecs::prelude::*;
use bevy_transform::prelude::Transform;

// ---------------------------------------------------------------------------
// Oracles (frozen_world diagnostic)
// ---------------------------------------------------------------------------

/// Sorted-bits transform value hash (canonical: equal transform SETS
/// hash equal regardless of entity/spawn order — mirrors the state
/// digest's translation fold). Hashes the FULL Transform — translation
/// AND rotation AND scale bits — so a world rewriting the same
/// translation with rotating/animating orientation or scale cannot
/// counterfeit value-identity. Used by the phantom-write detector to
/// notice that a world which rewrites identical transform values every
/// frame is not changing at all.
fn transform_value_hash<'a>(transforms: impl Iterator<Item = &'a Transform>) -> u64 {
    let mut parts: Vec<[u64; 10]> = transforms
        .map(|t| {
            [
                t.translation.x.to_bits() as u64,
                t.translation.y.to_bits() as u64,
                t.translation.z.to_bits() as u64,
                t.rotation.x.to_bits() as u64,
                t.rotation.y.to_bits() as u64,
                t.rotation.z.to_bits() as u64,
                t.rotation.w.to_bits() as u64,
                t.scale.x.to_bits() as u64,
                t.scale.y.to_bits() as u64,
                t.scale.z.to_bits() as u64,
            ]
        })
        .collect();
    parts.sort_unstable();
    let mut hasher = crate::digest::fnv_hasher();
    hasher = crate::digest::hash_usize(hasher, parts.len());
    for bits in parts {
        for b in bits {
            hasher = crate::digest::hash_u64(hasher, b);
        }
    }
    hasher
}

/// Frozen-world oracle: detects when the world stops changing. Counts
/// consecutive frames with no `Changed<Transform>` anywhere (plus, under
/// the `takeover` feature, no visible Bevy UI component change) and
/// reports a `frozen_world` diagnostic once the streak exceeds the grace
/// window.
/// Needs no marker: "anything changed" is the liveness evidence.
///
/// Phantom-write hardening: `Changed<Transform>` firing every frame
/// does NOT prove change — a system can rewrite identical values (the
/// classic churning-but-dead signature). Every
/// [`RunState::PHANTOM_INTERVAL_FRAMES`] frames the oracle hashes the
/// sorted transform VALUES; a bit-identical interval where every frame
/// still flagged `Changed<Transform>` is a PHANTOM INTERVAL, and
/// `phantom_grace_intervals` consecutive phantom intervals report
/// `frozen_world` with a "phantom writes" detail. A softer secondary
/// signal reports "mostly phantom writes" when ≥90% of frames flagged
/// (not necessarily all) and the values stayed bit-identical; its
/// counter resets only on a genuine value change. No streak dependency:
/// the phantom regime lives exactly where the frozen streak never
/// builds, so this check is independent of `frozen_frames`.
///
/// Runs after the liveness watchers so same-frame activity is counted.
///
/// Detail refinement: a visually-silent streak is not necessarily a
/// soft-lock. When the broadened state digest ([`crate::digest`]) was
/// recorded AND kept changing through the streak (some reflected game
/// resource mutated, or entities spawned/despawned), the sim was
/// demonstrably stepping and the detail says so — a "soft-lock?" there
/// sends the developer hunting a deadlock that does not exist
/// (field-report case: a match clock ticking in a resource while the
/// presenter never writes Transform/UI). Without digest evidence the
/// honest answer is the legacy "soft-lock?" — the oracle cannot know.
/// Classify and report a grace crossing (or a late escalation) for the
/// frozen-world oracle. `signal` is the explorer signal observed on
/// `frame` (`None` for non-explorer bots); `crossed` distinguishes the
/// first crossing (which may report the idle advisory) from a late
/// diagnostic escalation.
#[allow(clippy::too_many_arguments)]
fn classify_frozen_crossing(
    state: &mut RunState,
    violations: &mut RunViolations,
    frame: u64,
    frozen_frames: u64,
    stepping: Option<bool>,
    signal: Option<(u64, bool, bool)>,
    crossed: bool,
) {
    let watched = if cfg!(feature = "takeover") {
        "no Transform or UI change"
    } else {
        "no Transform change"
    };
    // Tri-state detail: PROVEN stepping (the digest kept changing
    // through the visually-silent streak) gets the refined wording —
    // a field-reported match-clock tick proved the sim ran while
    // "soft-lock?" sent its developer hunting a deadlock that did
    // not exist. A FLAT digest is weaker evidence than it looks:
    // the digest covers Transforms, spawns, and REFLECTED
    // RESOURCES (plus UiTransforms under the `takeover`
    // feature), but not e.g. sprite-color or material
    // mutations — so it corroborates nothing and the detail keeps
    // the legacy "soft-lock?" wording, with `stepping: false` in
    // `_meta` for machines. No recorded digest ⇒ unknown ⇒ legacy
    // wording, no meta (the battery's discovery annotation can
    // still attach, it only fills `meta == None`).
    // Plain frozen path: intentionally keeps the RAW explorer signal
    // (no phantom-streak reaction filter). Clean menu / loading-screen
    // fixtures rely on a reaction just before the streak keeping the
    // crossing advisory. Only the phantom-write path filters
    // pre-streak reactions (see `phantom_idle_signal`).
    if let Some(idle) = explorer_idle(signal, frozen_frames > probing_grace_frames(state)) {
        if crossed {
            let detail = match idle {
                ExplorerIdle::Untried(untried) => format!(
                    "{watched} for {frozen_frames} frames — idle with {untried} untried \
                     candidate(s) — waiting for input?"
                ),
                ExplorerIdle::RecentReaction => format!(
                    "{watched} for {frozen_frames} frames — idle with 0 untried candidates \
                     — input reacted recently; waiting for input?"
                ),
                ExplorerIdle::Probing => format!(
                    "{watched} for {frozen_frames} frames — idle with 0 untried candidates \
                     — surface exhausted but explorer is still probing; waiting for input?"
                ),
            };
            violations
                .1
                .report(Rule::FrozenWorldIdle, "world", detail, frame);
        }
    } else {
        let detail = match stepping {
            Some(true) => format!(
                "{watched} for {frozen_frames} frames — stepping but visually silent: \
                 the state digest kept changing while nothing moved, so the \
                 sim is running; presenter layers must write Transform/UI \
                 every frame to be observable"
            ),
            _ => format!("{watched} for {frozen_frames} frames — soft-lock?"),
        };
        violations
            .1
            .report(Rule::FrozenWorld, "world", detail, frame);
        state.frozen_streak_reported = true;
        // Attach `_meta.stepping` alongside the verbatim detail when
        // (and only when) digest evidence exists; anchored at the
        // FIRST crossing so the entry stays its own reproduction
        // anchor (later crossings only bump count/last_frame).
        if stepping.is_some() {
            if let Some(entry) = violations
                .1
                .entries
                .get_mut(&(Rule::FrozenWorld.name().to_string(), "world".to_string()))
            {
                if entry.meta.is_none() {
                    entry.meta = Some(crate::discovery::surface::ViolationMeta {
                        stepping,
                        pairwise_episode: None,
                        tracks_episode: None,
                        unpromoted_rule: None,
                    });
                }
            }
        }
    }
}

/// Maximum probing-advisory streak as a multiple of the grace window.
/// Twice the grace window gives 1800 silent frames at the 900-frame
/// battery grace, comfortably above the clean mines benchmark's longest
/// inert-probe lull (~1286 frames, 601->1887) while still reporting a
/// genuinely static/soft-locked world at frame 1801, well inside the
/// 5000-frame benchmark budget.
const FROZEN_PROBING_GRACE_MULTIPLIER: u64 = 2;

fn probing_grace_frames(state: &RunState) -> u64 {
    state
        .frozen_grace_frames
        .saturating_mul(FROZEN_PROBING_GRACE_MULTIPLIER)
}

/// Whether an explorer reaction frame falls inside the silent streak of
/// `frames` frames ending at `frame` (inclusive). Written without a
/// saturating subtraction so a reaction at frame 0 counts as inside a
/// run-start streak.
fn reaction_in_streak(last_reaction: Option<u64>, frame: u64, frames: u64) -> bool {
    last_reaction.is_some_and(|last| last.saturating_add(frames) > frame)
}

/// Filter the explorer signal for the phantom-write path: a reaction
/// that predates the current phantom streak only explains why the
/// silence began and must not classify it as idle. Active probes are
/// left intact — the bounded probing grace still protects genuine
/// probe-active wait-for-input states. The plain frozen path keeps the
/// raw signal on purpose: clean menus/loading screens rely on a
/// reaction just before the streak staying advisory.
fn phantom_idle_signal(
    signal: (u64, bool, bool, Option<u64>),
    frame: u64,
    frames: u64,
) -> (u64, bool, bool) {
    let (untried, recent_reaction, recent_probe, last_reaction) = signal;
    (
        untried,
        recent_reaction && reaction_in_streak(last_reaction, frame, frames),
        recent_probe,
    )
}

/// Whether the bounded probing grace for the current exhausted surface
/// has expired. Counts both the phantom streak's own length (the
/// original bound, which still applies when the surface exhausts
/// mid-streak) and time since the surface first reached zero untried
/// candidates: a brief reaction must not hand a soft-locked phantom
/// world a fresh 2x grace window every time it interrupts the streak.
fn phantom_probing_expired(state: &RunState, frame: u64, frames: u64) -> bool {
    let grace = probing_grace_frames(state);
    frames > grace
        || state
            .phantom_probe_start_frame
            .is_some_and(|start| frame.saturating_sub(start) > grace)
}

/// Why the explorer is still legitimately idle (advisory, not a
/// soft-lock) rather than having stopped having an input effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExplorerIdle {
    /// Fresh surface candidates remain untried.
    Untried(u64),
    /// Input produced a reaction recently.
    RecentReaction,
    /// Every first-pass candidate was tried but the explorer is still
    /// actively emitting probes (refill/blind candidates), so there is
    /// no evidence that input stopped.
    Probing,
}

/// Classify an explorer frozen-world signal: `Some(reason)` when the
/// explorer is still legitimately waiting for input, `None` when
/// diagnostic applies (surface exhausted, no recent reaction, and either
/// probes stopped or the bounded probing grace expired — or no
/// explorer signal at all).
fn explorer_idle(signal: Option<(u64, bool, bool)>, probing_expired: bool) -> Option<ExplorerIdle> {
    let (untried, recent_reaction, recent_probe) = signal?;
    if untried > 0 {
        Some(ExplorerIdle::Untried(untried))
    } else if recent_reaction {
        Some(ExplorerIdle::RecentReaction)
    } else if recent_probe && !probing_expired {
        Some(ExplorerIdle::Probing)
    } else {
        None
    }
}

/// Classify a deferred grace crossing once the explorer signal observed on
/// the crossing frame is available. Called at the start of the oracle run
/// (and by the driver loop after publishing the final frame's signal).
pub(super) fn resolve_pending_frozen_crossing(
    state: &mut RunState,
    violations: &mut RunViolations,
) {
    if let Some(pending) = state.pending_frozen_crossing {
        if let Some(signal) = state
            .explorer_signal
            .filter(|sig| sig.frame == pending.frame)
        {
            state.pending_frozen_crossing = None;
            classify_frozen_crossing(
                state,
                violations,
                pending.frame,
                pending.frozen_frames,
                pending.stepping,
                Some((signal.untried, signal.recent_reaction, signal.recent_probe)),
                pending.crossed,
            );
        }
    }
}

pub(super) fn frozen_world_oracle_system(
    mut state: ResMut<RunState>,
    mut violations: ResMut<RunViolations>,
    digest: Option<Res<crate::digest::StateDigestRecorder>>,
    // Probe hygiene: all three queries exclude harness-injected
    // entities (the screen-liveness rig's camera). Otherwise the
    // probe's spawn-tick `Added<Transform>` would reset the frozen
    // streak, its mere existence would satisfy
    // `saw_transform_entity`, and its constant pose would join the
    // phantom value-hash — the rig would blind every frozen-world
    // signal. `Without` filters compile in feature-off builds too
    // (the marker type is always defined; no entity carries it).
    q: Query<
        (),
        (
            Changed<Transform>,
            Without<crate::injected::HarnessInjected>,
        ),
    >,
    q_all: Query<(), (With<Transform>, Without<crate::injected::HarnessInjected>)>,
    q_values: Query<&Transform, bevy_ecs::query::Without<crate::injected::HarnessInjected>>,
) {
    if !q_all.is_empty() {
        state.saw_transform_entity = true;
    }
    let transform_activity = !q.is_empty();
    let ui_activity = state.ui_activity_this_frame;
    state.ui_activity_this_frame = false;
    if ui_activity {
        state.phantom_ui_activity_since_sample = true;
    }

    // Resolve a deferred grace crossing first: the explorer signal for
    // the crossing frame was published by the driver loop after that
    // frame's `app.update()`, so it is available at the START of the
    // next oracle run — before this frame's activity can reset the
    // streak. Classifying here anchors the finding at the crossing
    // frame and uses that frame's signals.
    if let Some(sig) = state.explorer_signal {
        if sig.untried == 0 {
            state.phantom_probe_start_frame.get_or_insert(sig.frame);
        } else {
            state.phantom_probe_start_frame = None;
        }
    }
    resolve_pending_frozen_crossing(&mut state, &mut violations);
    resolve_pending_phantom_crossing(&mut state, &mut violations);

    if transform_activity || ui_activity {
        state.frozen_frames = 0;
        state.frozen_streak_reported = false;
        state.pending_frozen_crossing = None;
    } else {
        state.frozen_frames += 1;
    }
    // Report once per crossing (guard so we don't spam every frame).
    // An explorer streak that started idle-advisory (untried candidates
    // or recent reactions) re-evaluates its classification as it
    // continues: once the input signals become "all candidates tried and
    // no recent reaction" it still reports frozen_world, once per
    // streak, anchored at the first frame the diagnostic condition held.
    let crossing = state.frozen_grace_frames.saturating_add(1);
    let crossed = state.frozen_frames == crossing;
    let late_report = state.frozen_frames > crossing && !state.frozen_streak_reported;
    if crossed || late_report {
        // Stepping evidence (tri-state): did the broadened state
        // digest keep changing across the JUST-ENDED streak? Frame
        // alignment: the digest recorder (a driver-loop recorder,
        // invoked after `app.update()` each tick) has, at report tick
        // `frame`, recorded digests for frames 0..=frame-1. Each pair
        // `(d[k-1], d[k])` differs iff digest-visible state changed
        // during tick k. Which ticks are "silent" is decided by THIS
        // oracle's `Changed<Transform>` view: if the game's mutating
        // system runs BEFORE the oracle in Update, the final active
        // tick's change is visible that same tick and the window
        // (`start = len - frozen_frames`, the streak being
        // `frozen_frames` ticks long) starts at the digest whose
        // pair attributes to the FIRST silent tick — genuine stepping
        // evidence. If the game's system runs AFTER the oracle, the
        // final mutation is only visible NEXT tick, the streak starts
        // one tick later, and the change itself sits in the boundary
        // pair that the window EXCLUDES — under-claimed (safe: refusal
        // over silence), never fabricated. In both alignments the
        // window contains no pair that attributes to a tick the
        // oracle counted active; starting one digest FURTHER back is
        // what would fabricate "stepping" from pre-streak activity.
        // Refusals (fail-open honesty): a `stop_after` cutoff that
        // stopped recording before this tick, a too-short window
        // (< 2 comparable digests), and a frame counter that cannot
        // be represented on this target (32-bit `usize`) all yield
        // NO evidence rather than a guess.
        let stepping = digest.as_deref().and_then(|rec| {
            let frame = usize::try_from(state.frame).ok()?;
            let frozen = usize::try_from(state.frozen_frames).ok()?;
            let start = rec.digests.len().saturating_sub(frozen);
            (rec.digests.len() >= frame && rec.digests.len() - start >= 2).then(|| {
                rec.digests[start..]
                    .windows(2)
                    .any(|pair| pair[0].hash != pair[1].hash)
            })
        });
        // Honest frozen_world classification: an explorer v2 run whose
        // current surface still has untried candidates (or whose input
        // produced reactions recently) is idle waiting for input, not
        // soft-locked — report the informational `frozen_world_idle`
        // advisory. Once every candidate has been tried and none
        // reacted recently, the input stopped having an effect and the
        // `frozen_world` diagnostic applies. Non-explorer bots
        // carry no signal and keep the legacy diagnostic behavior.
        //
        // The crossing frame's own signal arrives one frame later (the
        // driver loop publishes after `app.update()`), so defer the
        // classification until it exists rather than classifying with
        // the previous frame's signal.
        let current_signal = match state.explorer_signal {
            Some(sig) if sig.frame == state.frame => {
                Some(Some((sig.untried, sig.recent_reaction, sig.recent_probe)))
            }
            Some(_) => {
                state.pending_frozen_crossing = Some(super::run::PendingFrozenCrossing {
                    frame: state.frame,
                    frozen_frames: state.frozen_frames,
                    stepping,
                    crossed,
                });
                None
            }
            // No explorer signal at all (non-explorer bot): legacy diagnostic.
            None => Some(None),
        };
        if let Some(signal) = current_signal {
            let frame = state.frame;
            let frozen_frames = state.frozen_frames;
            classify_frozen_crossing(
                &mut state,
                &mut violations,
                frame,
                frozen_frames,
                stepping,
                signal,
                crossed,
            );
        }
    }

    // ----- Phantom-write detection -----
    // Sample every K frames; within a sample interval count frames
    // where the change-detection flags fired. A PHANTOM interval is
    // one whose value hash equals the previous sample's AND every
    // frame in it flagged Changed<Transform>.
    state.phantom_frames_since_sample += 1;
    if transform_activity {
        state.phantom_changed_frames += 1;
    }
    if state.phantom_frames_since_sample >= RunState::PHANTOM_INTERVAL_FRAMES {
        let hash = transform_value_hash(q_values.iter());
        let frames_in_interval = state.phantom_frames_since_sample;
        let flagged = state.phantom_changed_frames;
        let all_flagged = flagged == frames_in_interval;
        let dominant_flagged = flagged * 10 >= 9 * frames_in_interval;
        let hash_same = state.phantom_last_hash == Some(hash);
        let interval_was_phantom = all_flagged && hash_same;
        // Dominant-phantom interval: ≥90% flagged AND hash unchanged.
        // The hash is the authoritative change signal; flag density is
        // corroborating churn evidence. RESET only on a hash CHANGE
        // (something genuinely moved); a density dip below 90% with an
        // identical hash is still a dead interval.
        let interval_was_dominant_phantom = dominant_flagged && hash_same;
        // Honest UI liveness: a visible UI response during the interval
        // means the world is demonstrably alive regardless of phantom
        // Transform rewrites — reset the phantom counters instead of
        // flagging.
        if state.phantom_ui_activity_since_sample {
            state.phantom_consecutive_intervals = 0;
            state.phantom_dominant_consecutive_intervals = 0;
        } else {
            if interval_was_phantom {
                state.phantom_consecutive_intervals += 1;
            } else {
                state.phantom_consecutive_intervals = 0;
            }
            if interval_was_dominant_phantom {
                state.phantom_dominant_consecutive_intervals += 1;
            } else if !hash_same {
                state.phantom_dominant_consecutive_intervals = 0;
            }
            // Report once per crossing: exactly at the threshold.
            if state.phantom_consecutive_intervals == state.phantom_grace_intervals + 1 {
                let frames =
                    state.phantom_consecutive_intervals * RunState::PHANTOM_INTERVAL_FRAMES;
                let detail = format!(
                    "phantom writes: Changed<Transform> fired on every frame \
                     for {frames} frames while transform values stayed \
                     bit-identical across every sampled interval — the world \
                     is rewriting itself, not changing"
                );
                start_phantom_streak(
                    &mut state,
                    &mut violations,
                    frames,
                    detail,
                    "phantom transform writes",
                );
            }
            // Secondary crossing: dominant (not every-frame) phantom churn.
            // Only meaningful while the strict counter has NOT fired (the
            // strict report above is the stronger finding for the same
            // underlying regime).
            if state.phantom_dominant_consecutive_intervals == state.phantom_grace_intervals + 1
                && state.phantom_consecutive_intervals <= state.phantom_grace_intervals
            {
                let frames = state.phantom_dominant_consecutive_intervals
                    * RunState::PHANTOM_INTERVAL_FRAMES;
                let detail = format!(
                    "mostly phantom writes: Changed<Transform> fired on ≥90% \
                     of frames for {frames} frames while transform values \
                     stayed bit-identical across every sampled interval — the \
                     world is almost entirely rewriting itself, not changing"
                );
                start_phantom_streak(
                    &mut state,
                    &mut violations,
                    frames,
                    detail,
                    "mostly phantom transform writes",
                );
            }
        }
        if state.phantom_ui_activity_since_sample
            || (state.phantom_consecutive_intervals <= state.phantom_grace_intervals
                && state.phantom_dominant_consecutive_intervals <= state.phantom_grace_intervals)
        {
            clear_phantom_streak(&mut state);
        }
        state.phantom_ui_activity_since_sample = false;
        state.phantom_last_hash = Some(hash);
        state.phantom_frames_since_sample = 0;
        state.phantom_changed_frames = 0;
    }

    // Late escalation for the phantom path: a phantom segment that
    // crossed as idle advisory must still report frozen_world once the explorer runs
    // out of untried candidates and no reaction is recent — mirroring
    // the plain frozen streak's late diagnostic re-evaluation.
    if state.phantom_streak_detail.is_some()
        && !state.phantom_streak_reported
        && state.pending_phantom_crossing.is_none()
        && !state.phantom_ui_activity_since_sample
    {
        let frames = state
            .phantom_consecutive_intervals
            .max(state.phantom_dominant_consecutive_intervals)
            * RunState::PHANTOM_INTERVAL_FRAMES;
        let detail = state
            .phantom_streak_detail
            .clone()
            .expect("checked phantom_streak_detail is Some");
        let idle_kind =
            if state.phantom_dominant_consecutive_intervals > state.phantom_consecutive_intervals {
                "mostly phantom transform writes"
            } else {
                "phantom transform writes"
            };
        let probing_expired = phantom_probing_expired(&state, state.frame, frames);
        match state.explorer_signal {
            Some(sig) if sig.frame == state.frame => {
                if explorer_idle(
                    Some(phantom_idle_signal(
                        (
                            sig.untried,
                            sig.recent_reaction,
                            sig.recent_probe,
                            sig.last_reaction_frame,
                        ),
                        state.frame,
                        frames,
                    )),
                    probing_expired,
                )
                .is_none()
                {
                    violations
                        .1
                        .report(Rule::FrozenWorld, "world", detail, state.frame);
                    state.phantom_streak_reported = true;
                }
            }
            Some(_) => {
                state.pending_phantom_crossing = Some(super::run::PendingPhantomCrossing {
                    frame: state.frame,
                    frames,
                    detail,
                    idle_kind: idle_kind.to_string(),
                    initial: false,
                });
            }
            None => {
                violations
                    .1
                    .report(Rule::FrozenWorld, "world", detail, state.frame);
                state.phantom_streak_reported = true;
            }
        }
    }
}

fn clear_phantom_streak(state: &mut RunState) {
    state.phantom_streak_detail = None;
    state.phantom_streak_reported = false;
    state.pending_phantom_crossing = None;
}

/// Begin a phantom-write streak at its grace crossing: retain the diagnostic
/// detail for a possible late escalation and classify the crossing with
/// the explorer signal.
fn start_phantom_streak(
    state: &mut RunState,
    violations: &mut RunViolations,
    frames: u64,
    detail: String,
    idle_kind: &str,
) {
    state.phantom_streak_detail = Some(detail.clone());
    state.phantom_streak_reported = false;
    report_phantom_crossing(state, violations, frames, detail, idle_kind, true);
}

/// Report (or defer) a phantom-write crossing, classified with the same
/// explorer idle signal as the plain frozen-world crossing: an active
/// explorer on a settled phantom scene that still has untried
/// candidates or recent reactions is idle waiting for input, not
/// soft-locked. The crossing frame's signal arrives one frame later, so
/// defer when it is not yet available.
fn report_phantom_crossing(
    state: &mut RunState,
    violations: &mut RunViolations,
    frames: u64,
    detail: String,
    idle_kind: &str,
    initial: bool,
) {
    match state.explorer_signal {
        Some(sig) if sig.frame == state.frame => {
            emit_phantom_crossing(
                state,
                violations,
                state.frame,
                frames,
                detail,
                idle_kind,
                Some((
                    sig.untried,
                    sig.recent_reaction,
                    sig.recent_probe,
                    sig.last_reaction_frame,
                )),
                initial,
            );
        }
        Some(_) => {
            state.pending_phantom_crossing = Some(super::run::PendingPhantomCrossing {
                frame: state.frame,
                frames,
                detail,
                idle_kind: idle_kind.to_string(),
                initial,
            });
        }
        None => emit_phantom_crossing(
            state,
            violations,
            state.frame,
            frames,
            detail,
            idle_kind,
            None,
            initial,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_phantom_crossing(
    state: &mut RunState,
    violations: &mut RunViolations,
    frame: u64,
    frames: u64,
    detail: String,
    idle_kind: &str,
    signal: Option<(u64, bool, bool, Option<u64>)>,
    initial: bool,
) {
    // Same filtered predicate as the direct late-escalation branch: a
    // pre-streak reaction cannot keep the streak idle, while active
    // probes keep the bounded probing grace intact.
    let signal = signal.map(|sig| phantom_idle_signal(sig, frame, frames));
    if let Some(idle) = explorer_idle(signal, phantom_probing_expired(state, frame, frames)) {
        if !initial {
            return;
        }
        let idle_detail = match idle {
            ExplorerIdle::Untried(untried) => format!(
                "{idle_kind} for {frames} frames — idle with {untried} untried \
                 candidate(s) — waiting for input?"
            ),
            ExplorerIdle::RecentReaction => format!(
                "{idle_kind} for {frames} frames — idle with 0 untried \
                 candidates — input reacted recently; waiting for input?"
            ),
            ExplorerIdle::Probing => format!(
                "{idle_kind} for {frames} frames — idle with 0 untried \
                 candidates — surface exhausted but explorer is still probing; \
                 waiting for input?"
            ),
        };
        violations
            .1
            .report(Rule::FrozenWorldIdle, "world", idle_detail, frame);
    } else {
        violations
            .1
            .report(Rule::FrozenWorld, "world", detail, frame);
        state.phantom_streak_reported = true;
    }
}

/// Resolve a deferred phantom-write crossing with its frame's explorer signal.
pub(super) fn resolve_pending_phantom_crossing(
    state: &mut RunState,
    violations: &mut RunViolations,
) {
    let ready = state.pending_phantom_crossing.as_ref().and_then(|pending| {
        state
            .explorer_signal
            .filter(|sig| sig.frame == pending.frame)
            .map(|sig| {
                (
                    sig.untried,
                    sig.recent_reaction,
                    sig.recent_probe,
                    sig.last_reaction_frame,
                )
            })
    });
    if let Some(signal) = ready {
        let pending = state
            .pending_phantom_crossing
            .take()
            .expect("checked above");
        emit_phantom_crossing(
            state,
            violations,
            pending.frame,
            pending.frames,
            pending.detail,
            &pending.idle_kind,
            Some(signal),
            pending.initial,
        );
    }
}

/// UI liveness watcher (`takeover` feature): Bevy 0.20 UI nodes carry
/// `UiTransform`, not `Transform`, so a pure-UI game that responds to
/// input looks frozen to the transform-only oracle. Visible responses
/// can also be color/text/image/visibility changes without any transform
/// movement, so this watcher treats changes of those visual UI
/// components as activity too. Harness-injected probe entities are
/// excluded. It must run BEFORE `frozen_world_oracle_system` (chained
/// at registration).
#[cfg(feature = "takeover")]
type UiNodeFilter = (
    Without<crate::injected::HarnessInjected>,
    bevy_ecs::query::Or<(
        With<bevy_ui::prelude::Node>,
        With<bevy_ui::prelude::UiTransform>,
        With<bevy::text::TextSpan>,
    )>,
);

#[cfg(feature = "takeover")]
type UiNodeQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static bevy_ui::prelude::UiTransform>,
        Option<&'static bevy_ui::prelude::BackgroundColor>,
        Option<&'static bevy_ui::prelude::BorderColor>,
        Option<&'static bevy_ui::widget::Text>,
        Option<&'static bevy::text::TextSpan>,
        Option<&'static bevy::text::TextColor>,
        Option<&'static bevy_ui::widget::ImageNode>,
        Option<&'static bevy_camera::visibility::Visibility>,
    ),
    UiNodeFilter,
>;

/// Digits stripped from UI text values before hashing (mirrors
/// `reaction.rs`'s `without_digits`): a ticking counter, clock or score
/// must not look like visible change on its own.
#[cfg(feature = "takeover")]
fn ui_text_without_digits(text: &str) -> String {
    text.chars().filter(|c| !c.is_numeric()).collect()
}

/// Value hash over UI nodes' visible component values. Value-identity
/// check: same-value rewrites through `Mut<T>` set Bevy's `Changed<T>`
/// flag but are not liveness. Scoped to UI nodes (`Node` or
/// `UiTransform`), so non-UI entities (sprites, lights, cameras) never
/// count.
#[cfg(feature = "takeover")]
fn ui_value_hash(q: &UiNodeQuery) -> u64 {
    let mut parts: Vec<String> = q
        .iter()
        .map(
            |(transform, background, border, text, text_span, text_color, image, visibility)| {
                let text = text
                    .map(|t| ui_text_without_digits(&t.0))
                    .unwrap_or_default();
                let text_span = text_span
                    .map(|t| ui_text_without_digits(&t.0))
                    .unwrap_or_default();
                format!(
                    "{transform:?}|{background:?}|{border:?}|{text}|{text_span}|{text_color:?}|{image:?}|{visibility:?}"
                )
            },
        )
        .collect();
    parts.sort_unstable();
    let mut hasher = crate::digest::fnv_hasher();
    hasher = crate::digest::hash_usize(hasher, parts.len());
    for part in parts {
        hasher = crate::digest::hash_usize(hasher, part.len());
        for b in part.bytes() {
            hasher ^= u64::from(b);
            hasher = hasher.wrapping_mul(0x100000001b3);
        }
    }
    hasher
}

#[cfg(feature = "takeover")]
pub(super) fn ui_liveness_system(mut state: ResMut<RunState>, q: UiNodeQuery) {
    if !q.is_empty() {
        state.saw_ui_entity = true;
    }
    let hash = ui_value_hash(&q);
    // The first observation only seeds the hash: an empty UI (no UI
    // nodes at all) must not count as activity on frame 0. A change
    // from a previous hash (including nodes appearing/disappearing
    // later) is a visible response.
    let changed = state.ui_value_hash.is_some_and(|prev| prev != hash);
    state.ui_value_hash = Some(hash);
    if changed {
        state.ui_activity_this_frame = true;
    }
}

#[cfg(test)]
mod frozen_world_classification_tests {
    use super::*;
    use crate::driver::run::ExplorerSignal;
    use crate::driver::RunViolations;
    use crate::rules::Rule;
    use bevy_app::App;

    fn publish_signal(app: &mut App, frame: u64, untried: u64, recent_reaction: bool) {
        app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
            frame,
            untried,
            recent_reaction,
            recent_probe: false,
            last_reaction_frame: recent_reaction.then_some(frame),
        });
    }

    fn run_classified(untried: Option<u64>, recent_reaction: bool) -> RunViolations {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        for frame in 0..6 {
            app.update();
            if let Some(untried) = untried {
                publish_signal(&mut app, frame, untried, recent_reaction);
            }
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        app.world_mut().remove_resource::<RunViolations>().unwrap()
    }

    #[test]
    fn untried_explorer_candidates_classify_as_idle_advisory() {
        let violations = run_classified(Some(3), false);
        let entry = violations
            .1
            .entries
            .get(&("frozen_world_idle".to_string(), "world".to_string()))
            .expect("frozen_world_idle advisory");
        assert!(
            entry.detail.contains("idle with 3 untried candidate(s)"),
            "{}",
            entry.detail
        );
        assert!(Rule::FrozenWorldIdle.is_informational());
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }

    #[test]
    fn recent_explorer_reactions_keep_idle_advisory_without_untried() {
        let violations = run_classified(Some(0), true);
        let entry = violations
            .1
            .entries
            .get(&("frozen_world_idle".to_string(), "world".to_string()))
            .expect("frozen_world_idle advisory");
        assert!(
            entry.detail.contains("input reacted recently"),
            "{}",
            entry.detail
        );
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }

    #[test]
    fn all_tried_and_no_recent_reaction_is_frozen_world_diagnostic() {
        let violations = run_classified(Some(0), false);
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("frozen_world diagnostic");
        assert!(entry.detail.contains("soft-lock?"), "{}", entry.detail);
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
    }

    #[test]
    fn exhausted_surface_with_recent_probe_stays_idle_advisory() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        // Probing grace is 2 * grace = 8 frames; stay within it.
        state.frozen_grace_frames = 4;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        for frame in 0..8 {
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                recent_reaction: false,
                recent_probe: true,
                last_reaction_frame: None,
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world_mut().remove_resource::<RunViolations>().unwrap();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world_idle".to_string(), "world".to_string()))
            .expect("frozen_world_idle advisory while probes continue");
        assert!(entry.detail.contains("still probing"), "{}", entry.detail);
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }

    #[test]
    fn prolonged_probing_escalates_to_diagnostic_after_bounded_window() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        // Probing grace is 2 * grace = 4 frames: the streak crosses at
        // 3 frames as advisory, then reports at 5 frames even though
        // refill probes keep arriving.
        for frame in 0..10 {
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                recent_reaction: false,
                recent_probe: true,
                last_reaction_frame: None,
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world_mut().remove_resource::<RunViolations>().unwrap();
        assert!(violations
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("continued probes must eventually report frozen_world diagnostic");
        assert!(entry.detail.contains("soft-lock?"), "{}", entry.detail);
        assert_eq!(entry.first_frame, 5, "anchored at the first expired frame");
    }

    #[test]
    fn probing_streak_transitions_to_diagnostic_when_probes_stop() {
        let mut app = new_app(10);
        // Probing grace is 20 frames; stop probes well before it expires.
        for _ in 0..14 {
            step_signal(&mut app, 0, false, true);
        }
        assert!(app
            .world()
            .resource::<RunViolations>()
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
        assert!(!app
            .world()
            .resource::<RunViolations>()
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
        let report_frame = app.world().resource::<RunState>().frame;
        for _ in 0..4 {
            step_signal(&mut app, 0, false, false);
        }
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("probing advisory must report when probes stop");
        assert!(entry.detail.contains("soft-lock?"), "{}", entry.detail);
        assert_eq!(
            entry.first_frame, report_frame,
            "anchored at the first frame without probes"
        );
    }

    #[test]
    fn idle_streak_transitions_to_diagnostic_when_untried_hit_zero() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        // Cross the grace window while still idle-advisory.
        for frame in 0..5 {
            app.update();
            publish_signal(&mut app, frame, 2, false);
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        assert!(
            app.world()
                .resource::<RunViolations>()
                .1
                .entries
                .contains_key(&("frozen_world_idle".to_string(), "world".to_string())),
            "idle advisory reported at the crossing"
        );
        assert!(!app
            .world()
            .resource::<RunViolations>()
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
        // The streak continues; candidates run out and no reaction is recent.
        let report_frame = app.world().resource::<RunState>().frame;
        for _ in 0..5 {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            publish_signal(&mut app, frame, 0, false);
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("frozen_world diagnostic after the transition");
        assert!(entry.detail.contains("soft-lock?"), "{}", entry.detail);
        assert_eq!(
            entry.first_frame, report_frame,
            "anchored at the first frame the diagnostic condition holds"
        );
        assert_eq!(entry.count, 1, "reported once per streak");
    }

    #[test]
    fn no_explorer_coverage_keeps_legacy_diagnostic() {
        let violations = run_classified(None, false);
        assert!(violations
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
    }

    fn new_app(grace: u64) -> App {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = grace;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        app
    }

    /// Drive one oracle frame the way the driver loop does: `app.update()`
    /// observes the frame, then the surface signal for that frame is
    /// published after the update.
    fn step_signal(app: &mut App, untried: u64, recent_reaction: bool, recent_probe: bool) {
        let frame = app.world().resource::<RunState>().frame;
        app.update();
        app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
            frame,
            untried,
            recent_reaction,
            recent_probe,
            last_reaction_frame: recent_reaction.then_some(frame),
        });
        app.world_mut().resource_mut::<RunState>().frame += 1;
    }

    fn step_frame(app: &mut App, untried: u64, recent_reaction: bool) {
        step_signal(app, untried, recent_reaction, false);
    }

    #[test]
    fn missed_diagnostic_crossing_uses_crossing_frame_signal() {
        // Frame 0 sees the spawn's Changed<Transform>; grace = 1 makes the
        // crossing happen on frame 2. Frame 1 had untried > 0, frame 2 has
        // 0 untried and no reaction (diagnostic holds). Frame 3 brings
        // Transform activity, resetting the streak.
        let mut app = new_app(1);
        step_frame(&mut app, 3, false); // frame 0 oracle (no signal yet)
        step_frame(&mut app, 3, false); // frame 1 oracle reads frame 0
        step_frame(&mut app, 0, false); // frame 2 crossing: diagnostic holds
                                        // Frame 3: activity resets the streak; the deferred crossing still
                                        // resolves with frame 2's signal at the start of the oracle run.
        app.world_mut().spawn(Transform::default());
        app.update();
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("frozen_world diagnostic from the crossing frame");
        assert_eq!(entry.first_frame, 2, "anchored at the crossing frame");
        assert_eq!(entry.count, 1);
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn ui_visual_changes_prevent_frozen_world_diagnostic() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            BackgroundColor::default(),
            Text::new("0"),
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<(&mut BackgroundColor, &mut Text)>,
                 mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    if f.is_multiple_of(3) {
                        for (mut bg, mut text) in q.iter_mut() {
                            *bg = BackgroundColor(bevy::color::Color::srgb(0.1, 0.2, 0.3));
                            text.0 = if f.is_multiple_of(6) {
                                "a".to_string()
                            } else {
                                "b".to_string()
                            };
                        }
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..40 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            !violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "UI visual changes must prevent the frozen_world diagnostic: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn text_color_only_change_prevents_frozen_world_diagnostic() {
        use bevy::text::TextColor;
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            Text::new("label"),
            TextColor::WHITE,
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut TextColor>, mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    if f.is_multiple_of(3) {
                        for mut tc in &mut q {
                            tc.0 = if f.is_multiple_of(6) {
                                bevy::color::Color::srgb(0.9, 0.1, 0.1)
                            } else {
                                bevy::color::Color::srgb(0.1, 0.1, 0.9)
                            };
                        }
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..40 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            !violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "TextColor-only UI changes must prevent the frozen_world diagnostic: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn text_span_changes_are_ui_liveness_but_numeric_spans_are_not() {
        use bevy::text::{TextColor, TextSpan};
        use bevy_ui::prelude::*;

        // Non-digit TextSpan recolor/relabel must not report frozen_world.
        let mut app = App::new();
        let parent = app
            .world_mut()
            .spawn((Node::default(), UiTransform::default(), Text::new("p")))
            .id();
        let child = app
            .world_mut()
            .spawn((TextSpan::new("a"), TextColor::WHITE))
            .id();
        app.world_mut().entity_mut(parent).add_child(child);
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<(&mut TextSpan, &mut TextColor)>,
                 mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    if f.is_multiple_of(3) {
                        for (mut span, mut color) in q.iter_mut() {
                            span.0 = if f.is_multiple_of(6) {
                                "a".to_string()
                            } else {
                                "b".to_string()
                            };
                            color.0 = if f.is_multiple_of(6) {
                                bevy::color::Color::srgb(0.9, 0.1, 0.1)
                            } else {
                                bevy::color::Color::srgb(0.1, 0.1, 0.9)
                            };
                        }
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..40 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        assert!(
            !app.world()
                .resource::<RunViolations>()
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "TextSpan text/color changes must not report frozen_world"
        );

        // Ticking numeric TextSpan alone must still report.
        let mut app = App::new();
        app.world_mut()
            .spawn((TextSpan::new("0"), TextColor::WHITE));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut TextSpan>, mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    for mut span in q.iter_mut() {
                        span.0 = f.to_string();
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        assert!(
            app.world()
                .resource::<RunViolations>()
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "ticking numeric TextSpan alone must still report frozen_world"
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn ticking_numeric_text_only_still_reports_frozen_world() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut()
            .spawn((Node::default(), UiTransform::default(), Text::new("0")));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Text>, mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    for mut text in q.iter_mut() {
                        text.0 = f.to_string();
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "ticking numeric Text alone must still report frozen_world: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn phantom_late_diagnostic_defers_while_ui_is_active() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            BackgroundColor::default(),
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        state.phantom_grace_intervals = 0;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Transform>| {
                    for mut t in &mut q {
                        t.translation.x = 1.0;
                    }
                },
                |mut q: Query<&mut BackgroundColor>, mut frame: bevy_ecs::prelude::Local<u64>| {
                    let f = *frame;
                    *frame += 1;
                    // UI changes start after the phantom idle crossing.
                    if f >= 40 {
                        for mut bg in q.iter_mut() {
                            bg.0 = if f.is_multiple_of(2) {
                                bevy::color::Color::srgb(0.9, 0.1, 0.1)
                            } else {
                                bevy::color::Color::srgb(0.1, 0.1, 0.9)
                            };
                        }
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        // Cross the phantom threshold as idle advisory, then exhaust
        // candidates while the UI keeps changing visibly.
        for _ in 0..(2 * RunState::PHANTOM_INTERVAL_FRAMES + 30) {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            let (untried, recent) = if frame < 40 { (2, false) } else { (0, false) };
            publish_signal(&mut app, frame, untried, recent);
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            !violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "phantom late diagnostic must not report while UI is active: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn static_ui_still_reports_frozen_world() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            BackgroundColor::default(),
            Text::new("static"),
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "static UI must still report frozen_world: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn injected_ui_probe_is_not_liveness_activity() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            BackgroundColor::default(),
            crate::injected::HarnessInjected,
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut BackgroundColor>| {
                    for mut bg in &mut q {
                        *bg = BackgroundColor(bevy::color::Color::srgb(0.5, 0.5, 0.5));
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "harness-injected UI probe must not count as activity: {:?}",
            violations.1.entries
        );
    }

    #[test]
    fn phantom_writes_with_idle_explorer_advise_instead_of_reporting() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        state.phantom_grace_intervals = 0;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Transform>| {
                    for mut t in &mut q {
                        t.translation.x = 1.0;
                    }
                },
                frozen_world_oracle_system,
            ),
        );
        // Cross the phantom threshold while the explorer is idle-advisory.
        for _ in 0..(2 * RunState::PHANTOM_INTERVAL_FRAMES + 5) {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            publish_signal(&mut app, frame, 2, false);
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        let idle = violations
            .1
            .entries
            .get(&("frozen_world_idle".to_string(), "world".to_string()))
            .expect("phantom writes with untried candidates must advise idle");
        assert!(
            idle.detail.contains("phantom transform writes"),
            "idle detail must describe phantom writes accurately: {}",
            idle.detail
        );
        assert!(
            idle.detail.contains("idle with 2 untried candidate(s)"),
            "{}",
            idle.detail
        );
        assert!(
            !violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "phantom writes with an honest idle signal must not report: {:?}",
            violations.1.entries
        );

        // The phantom streak continues; the explorer exhausts candidates
        // and no reaction is recent -> late escalation reports frozen_world
        // anchored at the first frame the diagnostic condition holds.
        let report_frame = app.world().resource::<RunState>().frame;
        for _ in 0..(RunState::PHANTOM_INTERVAL_FRAMES + 5) {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            publish_signal(&mut app, frame, 0, false);
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("phantom idle advisory must escalate to frozen_world diagnostic");
        assert!(
            entry.detail.contains("phantom writes"),
            "escalated detail must keep the phantom detail: {}",
            entry.detail
        );
        assert_eq!(
            entry.first_frame, report_frame,
            "anchored at the first frame the diagnostic condition held"
        );
        assert_eq!(entry.count, 1, "reported once per phantom streak");
    }

    #[test]
    fn reaction_in_streak_boundaries_include_frame_zero() {
        // Streak of 30 frames ending at frame 100 covers 71..=100.
        assert!(!reaction_in_streak(Some(70), 100, 30));
        assert!(reaction_in_streak(Some(71), 100, 30));
        assert!(reaction_in_streak(Some(100), 100, 30));
        // Run-start streak: a reaction at frame 0 is inside.
        assert!(reaction_in_streak(Some(0), 0, 30));
        assert!(reaction_in_streak(Some(0), 29, 30));
        // And with no reaction frame recorded, nothing is inside.
        assert!(!reaction_in_streak(None, 100, 30));
    }

    #[test]
    fn phantom_crossing_ignores_reactions_that_predate_the_streak() {
        fn run(stale_reaction: bool) -> RunViolations {
            let mut app = App::new();
            app.world_mut().spawn(Transform::default());
            let mut state = RunState::default();
            state.frozen_grace_frames = 2;
            state.phantom_grace_intervals = 0;
            app.insert_resource(state);
            app.init_resource::<RunViolations>();
            app.add_systems(
                bevy_app::Update,
                (
                    |mut q: Query<&mut Transform>| {
                        for mut t in &mut q {
                            t.translation.x = 1.0;
                        }
                    },
                    frozen_world_oracle_system,
                ),
            );
            for _ in 0..(2 * RunState::PHANTOM_INTERVAL_FRAMES + 5) {
                let frame = app.world().resource::<RunState>().frame;
                app.update();
                app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                    frame,
                    untried: 0,
                    recent_reaction: true,
                    recent_probe: false,
                    last_reaction_frame: Some(if stale_reaction { 0 } else { frame }),
                });
                app.world_mut().resource_mut::<RunState>().frame += 1;
            }
            app.world_mut().remove_resource::<RunViolations>().unwrap()
        }

        // A reaction just before the silent streak is not evidence that
        // input still works during it: report the exhausted phantom world.
        let gated = run(true);
        assert!(gated
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
        assert!(!gated
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));

        // A reaction observed inside the streak keeps the wait-for-input
        // advisory honest (the clean desk_toy shape).
        let idle = run(false);
        assert!(idle
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
        assert!(!idle
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }

    fn phantom_grace_900_app() -> App {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 900;
        state.phantom_grace_intervals = 900 / RunState::PHANTOM_INTERVAL_FRAMES;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Transform>| {
                    for mut t in &mut q {
                        t.translation.x = 1.0;
                    }
                },
                frozen_world_oracle_system,
            ),
        );
        app
    }

    #[test]
    fn phantom_probe_active_crossing_preserves_bounded_grace() {
        let mut app = phantom_grace_900_app();
        let mut crossing_frame = None;
        let mut report_frame = None;
        for frame in 0..2100 {
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                // Stale pre-streak reaction: raw true, but predates the
                // phantom streak. Active probes keep the bounded grace.
                recent_reaction: true,
                recent_probe: true,
                last_reaction_frame: Some(0),
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
            let violations = app.world().resource::<RunViolations>();
            let has_gate = violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string()));
            let idle = violations
                .1
                .entries
                .get(&("frozen_world_idle".to_string(), "world".to_string()));
            if let Some(idle) = idle {
                if crossing_frame.is_none() {
                    crossing_frame = Some(idle.first_frame);
                    assert!(idle.detail.contains("still probing"));
                    assert!(!has_gate, "probe-active crossing must stay advisory");
                }
            }
            if has_gate {
                report_frame = Some(frame);
                break;
            }
        }
        let crossing = crossing_frame.expect("phantom crossing reported idle");
        assert!(
            (900..1000).contains(&crossing),
            "grace-900 crossing expected near frame 930, got {crossing}"
        );
        let reported = report_frame.expect("bounded probing grace must expire and report");
        assert!(
            reported > 1800,
            "probe-active world must stay advisory through the 1800-frame grace, reported at {reported}"
        );
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("frozen_world diagnostic");
        assert_eq!(
            entry.first_frame, 1801,
            "the bounded probing grace expires strictly after 1800 frames"
        );
        assert!(entry.detail.contains("phantom writes"), "{}", entry.detail);
    }

    #[test]
    fn phantom_probe_stop_before_grace_reports() {
        let mut app = phantom_grace_900_app();
        // Cross with active probes: stays advisory while probes continue.
        for frame in 0..1050 {
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                recent_reaction: false,
                recent_probe: true,
                last_reaction_frame: None,
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        {
            let violations = app.world().resource::<RunViolations>();
            assert!(violations
                .1
                .entries
                .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));
            assert!(!violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())));
        }
        let report_frame = app.world().resource::<RunState>().frame;
        // Oracle-branch unit test: `recent_probe` is cleared directly on
        // the next signal, modelling probes stopped without the real
        // driver's grace+300 recent_probe retention window. Gating must
        // follow on the next resolved signal, before the 1800-frame
        // bounded probing grace would expire on its own.
        for _ in 0..5 {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                recent_reaction: false,
                recent_probe: false,
                last_reaction_frame: None,
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("probes stopping must report frozen_world");
        assert!(
            entry.first_frame >= report_frame,
            "anchored at the first post-probe frame: {} < {}",
            entry.first_frame,
            report_frame
        );
        assert!(entry.detail.contains("phantom writes"), "{}", entry.detail);
    }

    #[test]
    fn phantom_direct_late_escalation_uses_same_reaction_filter() {
        fn run(last_reaction: Option<u64>) -> RunViolations {
            let mut app = App::new();
            app.world_mut().spawn(Transform::default());
            let mut state = RunState::default();
            state.frozen_grace_frames = 2;
            state.phantom_grace_intervals = 0;
            app.insert_resource(state);
            app.init_resource::<RunViolations>();
            app.add_systems(bevy_app::Update, frozen_world_oracle_system);
            // Warm up so the spawn's Changed<Transform> is consumed.
            app.update();
            app.world_mut().resource_mut::<RunState>().frame = 100;
            {
                let mut state = app.world_mut().resource_mut::<RunState>();
                state.phantom_streak_detail = Some("phantom writes".to_string());
                state.phantom_consecutive_intervals = 2;
                // Signal matching state.frame takes the DIRECT late
                // escalation branch instead of the deferred one.
                state.explorer_signal = Some(ExplorerSignal {
                    frame: 100,
                    untried: 0,
                    recent_reaction: true,
                    recent_probe: false,
                    last_reaction_frame: last_reaction,
                });
            }
            app.update();
            app.world_mut().remove_resource::<RunViolations>().unwrap()
        }

        // Reaction at frame 0 predates the 60-frame streak ending at 100.
        let stale = run(Some(0));
        assert!(stale
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
        assert!(!stale
            .1
            .entries
            .contains_key(&("frozen_world_idle".to_string(), "world".to_string())));

        // Reaction at frame 99 is inside the streak: no late diagnostic.
        let inside = run(Some(99));
        assert!(!inside
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }

    #[test]
    fn phantom_writes_with_continued_probes_escalate_after_bounded_window() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = 2;
        state.phantom_grace_intervals = 0;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Transform>| {
                    for mut t in &mut q {
                        t.translation.x = 1.0;
                    }
                },
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..(2 * RunState::PHANTOM_INTERVAL_FRAMES + 5) {
            let frame = app.world().resource::<RunState>().frame;
            app.update();
            app.world_mut().resource_mut::<RunState>().explorer_signal = Some(ExplorerSignal {
                frame,
                untried: 0,
                recent_reaction: false,
                recent_probe: true,
                last_reaction_frame: None,
            });
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world".to_string(), "world".to_string()))
            .expect("continued probes must eventually report phantom writes");
        assert!(
            entry.detail.contains("phantom writes"),
            "reported phantom detail must keep the phantom wording: {}",
            entry.detail
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn same_value_ui_rewrites_still_report_frozen_world() {
        use bevy_ui::prelude::*;
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            BackgroundColor::default(),
            Text::new("same"),
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut BackgroundColor>| {
                    for mut bg in &mut q {
                        bg.0 = bevy::color::Color::srgb(0.1, 0.2, 0.3);
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        let violations = app.world().resource::<RunViolations>();
        assert!(
            violations
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "same-value UI rewrites must still report frozen_world: {:?}",
            violations.1.entries
        );
    }

    #[cfg(feature = "takeover")]
    #[test]
    fn non_ui_visibility_blink_still_reports_but_ui_node_blink_does_not() {
        use bevy_camera::visibility::Visibility;
        use bevy_ui::prelude::*;

        // Non-UI entity (e.g. a sprite/light) whose Visibility blinks:
        // not UI activity, so the world still reports frozen_world.
        let mut app = App::new();
        app.world_mut().spawn(Visibility::Inherited);
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Visibility>| {
                    for mut v in &mut q {
                        *v = if *v == Visibility::Hidden {
                            Visibility::Visible
                        } else {
                            Visibility::Hidden
                        };
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        assert!(
            app.world()
                .resource::<RunViolations>()
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "blinking non-UI Visibility must still report frozen_world"
        );

        // UI node blink: not frozen.
        let mut app = App::new();
        app.world_mut().spawn((
            Node::default(),
            UiTransform::default(),
            Visibility::Inherited,
        ));
        let mut state = RunState::default();
        state.frozen_grace_frames = 3;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(
            bevy_app::Update,
            (
                |mut q: Query<&mut Visibility>| {
                    for mut v in &mut q {
                        *v = if *v == Visibility::Hidden {
                            Visibility::Visible
                        } else {
                            Visibility::Hidden
                        };
                    }
                },
                ui_liveness_system.before(frozen_world_oracle_system),
                frozen_world_oracle_system,
            ),
        );
        for _ in 0..12 {
            app.update();
            app.world_mut().resource_mut::<RunState>().frame += 1;
        }
        assert!(
            !app.world()
                .resource::<RunViolations>()
                .1
                .entries
                .contains_key(&("frozen_world".to_string(), "world".to_string())),
            "UI node Visibility blink must not report frozen_world"
        );
    }

    #[test]
    fn false_diagnostic_screen_change_uses_crossing_frame_signal() {
        // Frame 0 sees the spawn's Changed<Transform>; grace = 1 makes the
        // crossing happen on frame 2. Frame 1 had 0 untried (diagnostic by old
        // signal), frame 2 adds untried candidates on a new screen (idle
        // advisory holds).
        let mut app = new_app(1);
        step_frame(&mut app, 0, false); // frame 0
        step_frame(&mut app, 0, false); // frame 1
        step_frame(&mut app, 4, false); // frame 2 crossing: idle holds
                                        // Next frame resolves the deferred crossing.
        step_frame(&mut app, 4, false); // frame 3
        let violations = app.world().resource::<RunViolations>();
        let entry = violations
            .1
            .entries
            .get(&("frozen_world_idle".to_string(), "world".to_string()))
            .expect("idle advisory from the crossing frame");
        assert!(
            entry.detail.contains("idle with 4 untried candidate(s)"),
            "{}",
            entry.detail
        );
        assert_eq!(entry.first_frame, 2, "anchored at the crossing frame");
        assert!(!violations
            .1
            .entries
            .contains_key(&("frozen_world".to_string(), "world".to_string())));
    }
}

#[cfg(test)]
mod grace_overflow_tests {
    use super::*;
    use bevy_app::App;

    #[test]
    fn max_frozen_grace_does_not_overflow_crossing_arithmetic() {
        let mut app = App::new();
        app.world_mut().spawn(Transform::default());
        let mut state = RunState::default();
        state.frozen_grace_frames = u64::MAX;
        app.insert_resource(state);
        app.init_resource::<RunViolations>();
        app.add_systems(bevy_app::Update, frozen_world_oracle_system);
        app.update();
    }
}
