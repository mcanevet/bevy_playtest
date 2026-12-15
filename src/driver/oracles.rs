use super::run::RunState;
use super::RunViolations;
use crate::rules::Rule;
use bevy_ecs::prelude::*;
use bevy_time::Time;
use bevy_transform::prelude::Transform;

// ---------------------------------------------------------------------------
// Oracles (frame timing, frozen_world)
// ---------------------------------------------------------------------------

/// Frame timing oracle: Welford running mean + anomaly detection.
pub(super) fn frame_timing_oracle_system(mut state: ResMut<RunState>, time: Res<Time>) {
    let delta_ms = time.delta_secs_f64() * 1000.0;
    state.frame_timing.observe(delta_ms);
    if state.frame_timing.is_anomalous(delta_ms) {
        state.frame_timing.anomalies += 1;
    }
}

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
/// the `takeover` feature, no `Changed<UiTransform>`) and reports
/// a `frozen_world` violation once the streak exceeds the grace window.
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
/// counter resets only on a genuine value change. No streak gating:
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
    if transform_activity || ui_activity {
        state.frozen_frames = 0;
    } else {
        state.frozen_frames += 1;
    }
    // Report once per crossing (guard so we don't spam every frame).
    if state.frozen_frames == state.frozen_grace_frames + 1 {
        let watched = if cfg!(feature = "takeover") {
            "no Transform or UI change"
        } else {
            "no Transform change"
        };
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
        let detail = match stepping {
            Some(true) => format!(
                "{watched} for {} frames — stepping but visually silent: \
                 the state digest kept changing while nothing moved, so the \
                 sim is running; presenter layers must write Transform/UI \
                 every frame to be observable",
                state.frozen_frames
            ),
            _ => format!("{watched} for {} frames — soft-lock?", state.frozen_frames),
        };
        violations
            .0
            .report(Rule::FrozenWorld, "world", detail, state.frame);
        // Attach `_meta.stepping` alongside the verbatim detail when
        // (and only when) digest evidence exists; anchored at the
        // FIRST crossing so the entry stays its own reproduction
        // anchor (later crossings only bump count/last_frame).
        if stepping.is_some() {
            if let Some(entry) = violations
                .0
                .entries
                .get_mut(&(Rule::FrozenWorld.name().to_string(), "world".to_string()))
            {
                if entry.meta.is_none() {
                    entry.meta = Some(crate::discovery::surface::ViolationMeta {
                        stepping,
                        pairwise_episode: None,
                        structure_episode: None,
                        consistency_episode: None,
                        forbidden_episode: None,
                        containment_episode: None,
                        tracks_episode: None,
                        stagnation_episode: None,
                        occupancy_episode: None,
                        eventually_enters_miss: None,
                        action_effect_miss: None,
                        unpromoted_rule: None,
                    });
                }
            }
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
            violations.0.report(
                Rule::FrozenWorld,
                "world",
                format!(
                    "phantom writes: Changed<Transform> fired on every frame \
                     for {} frames while transform values stayed bit-identical \
                     across every sampled interval — the world is rewriting \
                     itself, not changing",
                    state.phantom_consecutive_intervals * RunState::PHANTOM_INTERVAL_FRAMES
                ),
                state.frame,
            );
        }
        // Secondary crossing: dominant (not every-frame) phantom churn.
        // Only meaningful while the strict counter has NOT fired (the
        // strict report above is the stronger finding for the same
        // underlying regime).
        if state.phantom_dominant_consecutive_intervals == state.phantom_grace_intervals + 1
            && state.phantom_consecutive_intervals <= state.phantom_grace_intervals
        {
            violations.0.report(
                Rule::FrozenWorld,
                "world",
                format!(
                    "mostly phantom writes: Changed<Transform> fired on ≥90% \
                     of frames for {} frames while transform values stayed \
                     bit-identical across every sampled interval — the world \
                     is almost entirely rewriting itself, not changing",
                    state.phantom_dominant_consecutive_intervals
                        * RunState::PHANTOM_INTERVAL_FRAMES
                ),
                state.frame,
            );
        }
        state.phantom_last_hash = Some(hash);
        state.phantom_frames_since_sample = 0;
        state.phantom_changed_frames = 0;
    }
}

/// UI liveness watcher (`takeover` feature): Bevy 0.20 UI nodes carry
/// `UiTransform`, not `Transform`, so a pure-UI game that responds to
/// input looks frozen to the transform-only oracle. This watcher feeds
/// UI changes into the same liveness evidence; it must run BEFORE
/// `frozen_world_oracle_system` (chained at registration).
#[cfg(feature = "takeover")]
pub(super) fn ui_liveness_system(
    mut state: ResMut<RunState>,
    q: Query<(), Changed<bevy_ui::prelude::UiTransform>>,
    q_all: Query<(), With<bevy_ui::prelude::UiTransform>>,
) {
    if !q_all.is_empty() {
        state.saw_ui_entity = true;
    }
    if !q.is_empty() {
        state.ui_activity_this_frame = true;
    }
}
