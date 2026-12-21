//! Learned novelty policy for explorer v2 (opt-in `bot.policy =
//! "learned"`).
//!
//! This module owns only the *ordering* of explorer actions; the
//! candidate generator, input delivery, surface discovery, archive,
//! replay, report serialization and oracles are unchanged. The default
//! `scheduler` policy never enters this module's selection path.
//!
//! # State
//!
//! The tabular state is the archive place signature minus the
//! action-scoped resource-change component: state-configuration hash +
//! `ActionSurface::screen` + quantized content digest. The quantization
//! cell is [`PLACE_QUANTIZATION_CELL`] (initially the archive's 32-unit
//! grid) so granularity can be tuned without touching the archive key.
//!
//! # Reward
//!
//! Only an action reaction that [`ReactionDetector`](super::reaction::ReactionDetector)
//! attributes to the action (not the idle baseline: timers, particles,
//! animation) earns novelty reward. For an attributed transition to a
//! resulting place, prior attributed visits decay by a deterministic
//! fixed-point exponential:
//!
//! ```text
//! decayed_visits = sum prior visits exp(-age_frames / DECAY_FRAMES)
//! reward = 1 / sqrt(1 + decayed_visits)
//! ```
//!
//! All arithmetic is integer fixed-point (Q20); frames are driver
//! frames, never wall clock. The run seed only drives deterministic
//! tie-breaking between exactly equal scores.
//!
//! # Learner
//!
//! Count-based tabular UCB/Q over `(place signature, candidate key)`.
//! Evidence tiers are optimistic initial priors, and untried
//! `(state, action)` pairs are heavily prioritized so existing coverage
//! is not lost. Once counts exist, the Q value plus UCB exploration
//! bonus replaces evidence ordering. The table is bounded with
//! deterministic least-visited eviction.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::World;

use super::archive::{state_config_hash, PlaceTracker};
use super::surface::Evidence;
use crate::digest::{fnv_hasher, hash_u64, hash_usize};

/// Quantization cell (world units) for the policy place signature's
/// content digest. Initially identical to the archive's 32-unit grid.
pub(crate) const PLACE_QUANTIZATION_CELL: f32 = 32.0;
/// Approximate exponential decay horizon in driver frames (300 frames =
/// 5 s at 60 Hz).
pub(crate) const DECAY_FRAMES: u64 = 300;
/// Fixed-point scale (Q20).
pub(crate) const FIXED_ONE: u64 = 1 << 20;
/// exp(-1 / DECAY_FRAMES) in Q20, rounded to nearest.
const DECAY_PER_FRAME_Q20: u64 = 1_045_087;
/// Natural logarithm of two in Q20.
const LN2_Q20: u64 = 726_817;
/// UCB exploration constant (c = 0.5) in Q20.
pub(crate) const UCB_C_Q20: u64 = FIXED_ONE / 2;
/// Q-learning step size (alpha = 0.5) in Q20.
const LEARN_RATE_Q20: u64 = FIXED_ONE / 2;
/// Untried state-action bonus in Q20 (heavily prioritized).
const UNTRIED_BONUS_Q20: u64 = 4 * FIXED_ONE;
/// Maximum `(state, action)` entries retained; least-visited evicted.
pub(crate) const MAX_LEARNED_ENTRIES: usize = 4096;
/// Maximum state visit-decay rows retained; least-visited evicted.
const MAX_STATE_VISITS: usize = 2048;

/// Policy place signature: archive state-configuration hash + screen +
/// quantized content digest, excluding the action-scoped resource set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PolicyStateKey(u64);

impl PolicyStateKey {
    fn from_parts(state_config: u64, screen: u64, digest: u64) -> Self {
        let mut h = fnv_hasher();
        h = hash_u64(h, state_config);
        h = hash_u64(h, screen);
        h = hash_u64(h, digest);
        Self(h)
    }

    #[cfg(any(test, feature = "tooling"))]
    pub(crate) fn test(value: u64) -> Self {
        Self(value)
    }
}

/// Compute the learned policy's place signature. Reuses the archive's
/// state-configuration notion and content digest quantization (with the
/// policy cell constant) but deliberately omits the resource-change set.
pub(crate) fn policy_state_key(
    world: &mut World,
    tracker: &mut PlaceTracker,
    ran_states: &[String],
    screen: u64,
) -> PolicyStateKey {
    let digest = crate::digest::compute_content_digest_quantized(world, PLACE_QUANTIZATION_CELL);
    let state_config = state_config_hash(world, tracker, ran_states);
    PolicyStateKey::from_parts(state_config, screen, digest)
}

/// Per-run report statistics for the learned policy.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LearnedSummary {
    pub policy: String,
    pub place_quantization_cell: f32,
    pub decay_frames: u64,
    pub ucb_c: f64,
    pub states_seen: usize,
    pub states_visited: usize,
    pub states_repeated: u64,
    pub actions_selected: u64,
    pub candidates_tried: usize,
    pub updates: u64,
    pub attributed_reactions: u64,
    pub table_entries: usize,
    pub evictions: u64,
    /// Identity sets backing the run-wide distinct counts when an
    /// episode driver merges per-episode summaries in-process. They are
    /// deliberately not serialized: the report artifact carries the
    /// resulting counts, and a loaded report is never merged again.
    #[serde(skip)]
    pub(crate) seen_state_ids: BTreeSet<u64>,
    #[serde(skip)]
    pub(crate) visited_state_ids: BTreeSet<u64>,
    #[serde(skip)]
    pub(crate) tried_candidate_keys: BTreeSet<String>,
}

impl LearnedSummary {
    /// Add another episode's counters into this (per-run merged report).
    /// Cardinality stats are recomputed as exact run-wide unions using
    /// the carried identity sets; additive counters sum. If either side
    /// came from a deserialized report (identity sets absent), the
    /// distinct counts fall back conservatively to the larger count.
    pub fn merge_from(&mut self, other: &LearnedSummary) {
        let self_seen = self.states_seen;
        let other_seen = other.states_seen;
        if !self.seen_state_ids.is_empty() || !other.seen_state_ids.is_empty() {
            self.seen_state_ids
                .extend(other.seen_state_ids.iter().copied());
            self.states_seen = self_seen.max(other_seen).max(self.seen_state_ids.len());
        } else {
            self.states_seen = self_seen.max(other_seen);
        }
        let self_visited = self.states_visited;
        let other_visited = other.states_visited;
        if !self.visited_state_ids.is_empty() || !other.visited_state_ids.is_empty() {
            self.visited_state_ids
                .extend(other.visited_state_ids.iter().copied());
            self.states_visited = self_visited
                .max(other_visited)
                .max(self.visited_state_ids.len());
        } else {
            self.states_visited = self_visited.max(other_visited);
        }
        let self_tried = self.candidates_tried;
        let other_tried = other.candidates_tried;
        if !self.tried_candidate_keys.is_empty() || !other.tried_candidate_keys.is_empty() {
            self.tried_candidate_keys
                .extend(other.tried_candidate_keys.iter().cloned());
            self.candidates_tried = self_tried
                .max(other_tried)
                .max(self.tried_candidate_keys.len());
        } else {
            self.candidates_tried = self_tried.max(other_tried);
        }
        self.states_repeated = self.states_repeated.saturating_add(other.states_repeated);
        self.actions_selected = self.actions_selected.saturating_add(other.actions_selected);
        self.updates = self.updates.saturating_add(other.updates);
        self.attributed_reactions = self
            .attributed_reactions
            .saturating_add(other.attributed_reactions);
        self.table_entries = self.table_entries.max(other.table_entries);
        self.evictions = self.evictions.saturating_add(other.evictions);
    }
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    q: u64,
    visits: u64,
}

#[derive(Clone, Copy, Debug)]
struct StateVisits {
    decayed_q20: u64,
    last_frame: u64,
    visit_count: u64,
}

/// Deterministic fixed-point tabular learner / selector.
pub(crate) struct LearnedPolicy {
    seed: u64,
    entries: BTreeMap<(PolicyStateKey, String), Entry>,
    visits: BTreeMap<PolicyStateKey, StateVisits>,
    seen_states: BTreeSet<PolicyStateKey>,
    visited_states: BTreeSet<PolicyStateKey>,
    tried_candidates: BTreeSet<String>,
    actions_selected: u64,
    updates: u64,
    attributed_reactions: u64,
    states_repeated: u64,
    evictions: u64,
}

impl LearnedPolicy {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            seed,
            entries: BTreeMap::new(),
            visits: BTreeMap::new(),
            seen_states: BTreeSet::new(),
            visited_states: BTreeSet::new(),
            tried_candidates: BTreeSet::new(),
            actions_selected: 0,
            updates: 0,
            attributed_reactions: 0,
            states_repeated: 0,
            evictions: 0,
        }
    }

    /// Record that this policy state was observed on a frame.
    pub(crate) fn observe_state(&mut self, state: PolicyStateKey) {
        self.seen_states.insert(state);
    }

    /// Record selection of `key` on this state (before its reaction
    /// closes). Initializes the evidence prior for a fresh pair.
    pub(crate) fn record_selected(&mut self, state: PolicyStateKey, key: &str, evidence: Evidence) {
        for attempt in 0..2 {
            if !self.entries.contains_key(&(state, key.to_string()))
                && self.entries.len() >= MAX_LEARNED_ENTRIES
            {
                self.evict_one_entry();
                if attempt == 1 {
                    break;
                }
            } else {
                break;
            }
        }
        self.entries
            .entry((state, key.to_string()))
            .or_insert(Entry {
                q: prior_q20(evidence),
                visits: 0,
            });
        self.tried_candidates.insert(key.to_string());
        self.actions_selected = self.actions_selected.saturating_add(1);
    }

    /// Update the learner from one closed action window. `reacted` must
    /// be the ReactionDetector's attributed reaction verdict
    /// (`ReactionRecord::reacted`), so autonomous baseline changes earn
    /// no reward and record no place visit. Returns the fixed-point
    /// reward (Q20) applied to this update.
    pub(crate) fn observe_outcome(
        &mut self,
        state: PolicyStateKey,
        key: &str,
        evidence: Evidence,
        reacted: bool,
        result_state: PolicyStateKey,
        frame: u64,
    ) -> u64 {
        let reward = if reacted {
            self.attributed_reactions = self.attributed_reactions.saturating_add(1);
            if !self.visited_states.insert(result_state) {
                self.states_repeated = self.states_repeated.saturating_add(1);
            }
            self.record_visit(result_state, frame)
        } else {
            0
        };
        if !self.entries.contains_key(&(state, key.to_string()))
            && self.entries.len() >= MAX_LEARNED_ENTRIES
        {
            self.evict_one_entry();
        }
        let entry = self
            .entries
            .entry((state, key.to_string()))
            .or_insert(Entry {
                q: prior_q20(evidence),
                visits: 0,
            });
        let delta = (reward as i128 - entry.q as i128) * LEARN_RATE_Q20 as i128;
        let next = entry.q as i128 + (delta >> 20);
        entry.q = next.clamp(0, i64::from(u32::MAX) as i128) as u64;
        entry.visits = entry.visits.saturating_add(1);
        self.updates = self.updates.saturating_add(1);
        reward
    }

    /// Rank all candidate keys on the current surface (lower rank is
    /// preferred) for `state` using the fixed evidence priors and
    /// learned UCB/Q scores. Deterministic for a fixed seed.
    pub(crate) fn rank_candidates<I>(
        &self,
        state: PolicyStateKey,
        candidates: I,
    ) -> BTreeMap<String, usize>
    where
        I: IntoIterator<Item = (String, Evidence)>,
    {
        let mut scored: Vec<(String, u64)> = candidates
            .into_iter()
            .map(|(key, evidence)| {
                let score = self.score(state, &key, evidence);
                (key, score)
            })
            .collect();
        scored.sort_by(|(ka, sa), (kb, sb)| {
            sb.cmp(sa)
                .then_with(|| self.tie_hash(ka).cmp(&self.tie_hash(kb)))
                .then_with(|| ka.cmp(kb))
        });
        scored
            .into_iter()
            .enumerate()
            .map(|(rank, (key, _))| (key, rank))
            .collect()
    }

    /// Score one `(state, key)` candidate in Q20.
    pub(crate) fn score(&self, state: PolicyStateKey, key: &str, evidence: Evidence) -> u64 {
        let entry = self.entries.get(&(state, key.to_string()));
        match entry {
            None => UNTRIED_BONUS_Q20.saturating_add(prior_q20(evidence)),
            Some(entry) if entry.visits == 0 => {
                UNTRIED_BONUS_Q20.saturating_add(entry.q.max(prior_q20(evidence)))
            }
            Some(entry) => {
                let total_visits = self.state_total_visits(state);
                entry
                    .q
                    .saturating_add(self.ucb_bonus(total_visits, entry.visits))
            }
        }
    }

    /// Per-run report statistics.
    pub(crate) fn summary(&self) -> LearnedSummary {
        LearnedSummary {
            policy: "learned".to_string(),
            place_quantization_cell: PLACE_QUANTIZATION_CELL,
            decay_frames: DECAY_FRAMES,
            ucb_c: UCB_C_Q20 as f64 / FIXED_ONE as f64,
            states_seen: self.seen_states.len(),
            states_visited: self.visited_states.len(),
            states_repeated: self.states_repeated,
            actions_selected: self.actions_selected,
            candidates_tried: self.tried_candidates.len(),
            updates: self.updates,
            attributed_reactions: self.attributed_reactions,
            table_entries: self.entries.len(),
            evictions: self.evictions,
            seen_state_ids: self.seen_states.iter().map(|s| s.0).collect(),
            visited_state_ids: self.visited_states.iter().map(|s| s.0).collect(),
            tried_candidate_keys: self.tried_candidates.clone(),
        }
    }

    fn state_total_visits(&self, state: PolicyStateKey) -> u64 {
        self.entries
            .iter()
            .filter(|((s, _), _)| *s == state)
            .map(|(_, e)| e.visits)
            .sum()
    }

    fn ucb_bonus(&self, total_visits: u64, visits: u64) -> u64 {
        if total_visits <= 1 || visits == 0 {
            return 0;
        }
        let ln = ln_int_q20(total_visits);
        let base = sqrt_fixed_q20(ln / visits);
        fixed_mul(UCB_C_Q20, base)
    }

    fn record_visit(&mut self, state: PolicyStateKey, frame: u64) -> u64 {
        if !self.visits.contains_key(&state) && self.visits.len() >= MAX_STATE_VISITS {
            if let Some(oldest) = self
                .visits
                .iter()
                .min_by(|(ka, va), (kb, vb)| {
                    (va.visit_count, va.last_frame, **ka).cmp(&(
                        vb.visit_count,
                        vb.last_frame,
                        **kb,
                    ))
                })
                .map(|(k, _)| *k)
            {
                self.visits.remove(&oldest);
            }
        }
        let entry = self.visits.entry(state).or_insert(StateVisits {
            decayed_q20: 0,
            last_frame: frame,
            visit_count: 0,
        });
        let delta = frame.saturating_sub(entry.last_frame);
        let decayed = fixed_mul(entry.decayed_q20, decay_factor_q20(delta));
        let reward = novelty_reward_q20(decayed);
        entry.decayed_q20 = decayed.saturating_add(FIXED_ONE);
        entry.last_frame = entry.last_frame.max(frame);
        entry.visit_count = entry.visit_count.saturating_add(1);
        reward
    }

    fn evict_one_entry(&mut self) {
        let victim = self
            .entries
            .iter()
            .min_by(|(ka, ea), (kb, eb)| {
                (ea.visits, ka.0, ka.1.as_str()).cmp(&(eb.visits, kb.0, kb.1.as_str()))
            })
            .map(|(k, _)| k.clone());
        if let Some(victim) = victim {
            self.entries.remove(&victim);
            self.evictions = self.evictions.saturating_add(1);
        }
    }

    fn tie_hash(&self, key: &str) -> u64 {
        let mut h = self.seed ^ 0x9e37_79b9_7f4a_7c15;
        h = hash_usize(h, key.len());
        for b in key.bytes() {
            h = hash_u64(h, u64::from(b));
        }
        splitmix64(h)
    }
}

/// Optimistic initial Q prior from the evidence tier, in Q20.
pub(crate) fn prior_q20(evidence: Evidence) -> u64 {
    match evidence {
        Evidence::Declared => FIXED_ONE,
        Evidence::Code => FIXED_ONE - FIXED_ONE / 8, // 0.875
        Evidence::Learned => FIXED_ONE - FIXED_ONE / 4, // 0.75
        Evidence::Hittable => FIXED_ONE / 2,         // 0.5
        Evidence::Blind => FIXED_ONE / 4,            // 0.25
    }
}

/// Deterministic fixed-point exponential decay over `frames` driver
/// frames (`exp(-frames / DECAY_FRAMES)` in Q20).
pub(crate) fn decay_factor_q20(frames: u64) -> u64 {
    pow_fixed_q20(DECAY_PER_FRAME_Q20, frames)
}

/// Fixed-point novelty reward `1 / sqrt(1 + decayed_visits)` in Q20,
/// where `decayed_visits_q20` is the decayed visit count in Q20.
pub(crate) fn novelty_reward_q20(decayed_visits_q20: u64) -> u64 {
    let denom = (FIXED_ONE as u128).saturating_add(decayed_visits_q20 as u128);
    if denom == 0 {
        return 0;
    }
    // r_fixed^2 = ONE^3 / (ONE + decayed)
    let one_sq = (FIXED_ONE as u128) * (FIXED_ONE as u128);
    let value = (one_sq * FIXED_ONE as u128) / denom;
    isqrt_u128(value) as u64
}

fn fixed_mul(a: u64, b: u64) -> u64 {
    ((a as u128 * b as u128) >> 20) as u64
}

fn pow_fixed_q20(mut base: u64, mut exp: u64) -> u64 {
    let mut result = FIXED_ONE;
    while exp > 0 {
        if exp & 1 == 1 {
            result = fixed_mul(result, base);
        }
        exp >>= 1;
        if exp > 0 {
            base = fixed_mul(base, base);
        }
    }
    result
}

fn sqrt_fixed_q20(value_q20: u64) -> u64 {
    isqrt_u128((value_q20 as u128) << 20) as u64
}

fn ln_int_q20(value: u64) -> u64 {
    if value <= 1 {
        return 0;
    }
    ln_q20(value << 20)
}

fn ln_q20(mut x_q20: u64) -> u64 {
    if x_q20 == 0 {
        return 0;
    }
    let mut k = 0u64;
    while x_q20 >= 2 * FIXED_ONE {
        x_q20 >>= 1;
        k += 1;
    }
    // x in [ONE, 2*ONE): ln(x) = 2*(z + z^3/3 + z^5/5 + ...),
    // z = (x-1)/(x+1), z <= 1/3.
    let z = ((x_q20 - FIXED_ONE) << 20) / (x_q20 + FIXED_ONE);
    let z2 = fixed_mul(z, z);
    let mut term = z;
    let mut sum = 0u64;
    for odd in [1u64, 3, 5, 7, 9] {
        sum = sum.saturating_add(term / odd);
        term = fixed_mul(term, z2);
    }
    k.saturating_mul(LN2_Q20)
        .saturating_add(sum.saturating_mul(2))
}

fn isqrt_u128(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = 1u128 << (128 - n.leading_zeros()).div_ceil(2);
    loop {
        let next = (x + n / x) / 2;
        if next >= x {
            return x;
        }
        x = next;
    }
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(any(test, feature = "tooling"))]
pub fn test_summary() -> LearnedSummary {
    let mut p = LearnedPolicy::new(1);
    let s0 = PolicyStateKey::test(500);
    let s1 = PolicyStateKey::test(501);
    p.observe_state(s0);
    p.observe_state(s1);
    p.record_selected(s0, "key:KeyA", Evidence::Declared);
    p.observe_outcome(s0, "key:KeyA", Evidence::Declared, true, s1, 5);
    p.summary()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(e: Evidence) -> Evidence {
        e
    }

    #[test]
    fn reward_decays_with_prior_visits_and_age() {
        let fresh = novelty_reward_q20(0);
        assert_eq!(fresh, FIXED_ONE);
        let once = novelty_reward_q20(FIXED_ONE);
        assert!(once < fresh);
        assert!(once > FIXED_ONE / 2);
        let many = novelty_reward_q20(100 * FIXED_ONE);
        assert!(many < once / 5);
        // Long-gap revisit approaches a fresh place's reward.
        let long = decay_factor_q20(DECAY_FRAMES * 10);
        assert!(
            long < 100,
            "fixed-point decay is negligible after long gaps: {long}"
        );
        let factor_e = decay_factor_q20(DECAY_FRAMES);
        assert!(
            (factor_e as i64 - (FIXED_ONE as i64 * 3679 / 10000)).abs() < 2000,
            "one decay horizon is ~1/e: {factor_e}"
        );
        assert_eq!(decay_factor_q20(0), FIXED_ONE);
        // Determinism: identical calls return identical integer values.
        assert_eq!(novelty_reward_q20(12345), novelty_reward_q20(12345));
        for frame in [0u64, 1, 17, 299, 300, 1000] {
            assert_eq!(decay_factor_q20(frame), decay_factor_q20(frame));
        }
    }

    #[test]
    fn repeated_attributed_visits_decay_reward_but_non_reactions_earn_none() {
        let mut p = LearnedPolicy::new(7);
        let s0 = PolicyStateKey::test(1);
        let s1 = PolicyStateKey::test(2);
        p.record_selected(s0, "key:KeyA", Evidence::Declared);
        // Autonomous change (not attributed): zero reward, no visit.
        let r0 = p.observe_outcome(s0, "key:KeyA", Evidence::Declared, false, s1, 10);
        assert_eq!(r0, 0);
        assert_eq!(p.summary().attributed_reactions, 0);
        assert_eq!(p.summary().states_visited, 0);
        // First attributed reaction to s1: full novelty.
        let r1 = p.observe_outcome(s0, "key:KeyA", Evidence::Declared, true, s1, 20);
        assert_eq!(r1, FIXED_ONE);
        assert_eq!(p.summary().states_visited, 1);
        // Immediate attributed revisit of the same place: decayed reward.
        let r2 = p.observe_outcome(s0, "key:KeyA", Evidence::Declared, true, s1, 21);
        assert!(r2 < r1);
        assert_eq!(p.summary().states_repeated, 1);
        // After a long gap the revisit recovers most of its novelty.
        let r3 = p.observe_outcome(
            s0,
            "key:KeyA",
            Evidence::Declared,
            true,
            s1,
            21 + DECAY_FRAMES * 5,
        );
        assert!(r3 > r2);
    }

    #[test]
    fn evidence_priors_order_untried_candidates_and_untried_beats_tried() {
        let mut p = LearnedPolicy::new(1);
        let state = PolicyStateKey::test(9);
        let declared = p.score(state, "key:KeyA", ev(Evidence::Declared));
        let code = p.score(state, "key:KeyB", Evidence::Code);
        let learned = p.score(state, "key:KeyC", Evidence::Learned);
        let hittable = p.score(state, "key:KeyD", Evidence::Hittable);
        let blind = p.score(state, "key:KeyE", Evidence::Blind);
        assert!(declared > code && code > learned && learned > hittable && hittable > blind);

        // Make the declared key tried with a low Q; an untried blind key
        // still outranks it (coverage preservation).
        p.record_selected(state, "key:KeyA", Evidence::Declared);
        p.observe_outcome(state, "key:KeyA", Evidence::Declared, false, state, 1);
        let tried = p.score(state, "key:KeyA", Evidence::Declared);
        assert!(blind > tried, "untried must stay heavily prioritized");

        let ranks = p.rank_candidates(
            state,
            vec![
                ("key:KeyA".to_string(), Evidence::Declared),
                ("key:KeyE".to_string(), Evidence::Blind),
                ("key:KeyB".to_string(), Evidence::Code),
            ],
        );
        assert_eq!(ranks["key:KeyB"], 0);
        assert_eq!(ranks["key:KeyE"], 1);
        assert_eq!(ranks["key:KeyA"], 2);
    }

    #[test]
    fn selection_is_deterministic_for_the_same_seed_and_state() {
        let state = PolicyStateKey::test(42);
        let candidates = vec![
            ("key:KeyA".to_string(), Evidence::Declared),
            ("key:KeyB".to_string(), Evidence::Declared),
            ("key:KeyC".to_string(), Evidence::Code),
        ];
        let p1 = LearnedPolicy::new(99);
        let p2 = LearnedPolicy::new(99);
        let r1 = p1.rank_candidates(state, candidates.clone());
        let r2 = p2.rank_candidates(state, candidates.clone());
        assert_eq!(r1, r2);
        assert_ne!(r1["key:KeyA"], r1["key:KeyB"]);
        // State is part of the table key: counts on another state do not
        // affect this state's ranking.
        let mut p3 = LearnedPolicy::new(99);
        p3.record_selected(PolicyStateKey::test(7), "key:KeyA", Evidence::Declared);
        p3.observe_outcome(
            PolicyStateKey::test(7),
            "key:KeyA",
            Evidence::Declared,
            true,
            PolicyStateKey::test(7),
            1,
        );
        assert_eq!(p3.rank_candidates(state, candidates), r1);
    }

    #[test]
    fn table_is_bounded_with_deterministic_least_visited_eviction() {
        let mut p = LearnedPolicy::new(3);
        let state = PolicyStateKey::test(1);
        for i in 0..MAX_LEARNED_ENTRIES {
            let key = format!("key:Key{i:05}");
            p.record_selected(state, &key, Evidence::Blind);
            p.observe_outcome(state, &key, Evidence::Blind, false, state, i as u64);
        }
        assert_eq!(p.entries.len(), MAX_LEARNED_ENTRIES);
        // Give one entry extra visits so it survives eviction.
        let keep = "key:Key00001";
        p.observe_outcome(state, keep, Evidence::Blind, false, state, 1);
        let evict_before = p.evictions;
        let new_key = "key:NewKey";
        p.record_selected(state, new_key, Evidence::Declared);
        p.observe_outcome(state, new_key, Evidence::Declared, false, state, 9999);
        assert!(p.entries.len() <= MAX_LEARNED_ENTRIES);
        assert!(p.evictions > evict_before);
        assert!(
            p.entries.contains_key(&(state, keep.to_string())),
            "more-visited entry survives least-visited eviction"
        );

        // Eviction choice is deterministic across identical runs.
        let mut p2 = LearnedPolicy::new(3);
        for i in 0..MAX_LEARNED_ENTRIES {
            let key = format!("key:Key{i:05}");
            p2.record_selected(state, &key, Evidence::Blind);
            p2.observe_outcome(state, &key, Evidence::Blind, false, state, i as u64);
        }
        p2.observe_outcome(state, keep, Evidence::Blind, false, state, 1);
        p2.record_selected(state, new_key, Evidence::Declared);
        p2.observe_outcome(state, new_key, Evidence::Declared, false, state, 9999);
        assert_eq!(
            p.entries.keys().cloned().collect::<Vec<_>>(),
            p2.entries.keys().cloned().collect::<Vec<_>>()
        );
    }

    #[test]
    fn policy_state_adapter_tracks_archive_parts_without_resources() {
        use bevy_ecs::prelude::*;
        let mut world = World::new();
        world.spawn(bevy_transform::prelude::Transform::default());
        let mut tracker = PlaceTracker::default();
        let key1 = policy_state_key(&mut world, &mut tracker, &[], 1);
        let same = policy_state_key(&mut world, &mut tracker, &[], 1);
        assert_eq!(key1, same, "same world/screen yields same policy state");
        let screen2 = policy_state_key(&mut world, &mut tracker, &[], 2);
        assert_ne!(key1, screen2, "screen is part of the state");
        // The state-config fallback labels are part of the state.
        let state2 = policy_state_key(&mut world, &mut tracker, &["OnEnter(Level)".to_string()], 1);
        assert_ne!(key1, state2, "state configuration is part of the state");
        // Content digest changes past the quantization cell change the state.
        let mut transforms = world.query::<&mut bevy_transform::prelude::Transform>();
        transforms.single_mut(&mut world).unwrap().translation.x = 128.0;
        let moved = policy_state_key(&mut world, &mut tracker, &[], 1);
        assert_ne!(state2, moved);
        // An action-attributed resource change is not part of this adapter's
        // key: the function never consults the resource-change tracker.
        let place = crate::input::archive::compute_place_key(&mut world, &mut tracker, &[], 1);
        let policy = policy_state_key(&mut world, &mut tracker, &[], 1);
        assert_eq!(
            policy,
            PolicyStateKey::from_parts(
                place.policy_state_parts_for_test().0,
                place.policy_state_parts_for_test().1,
                place.policy_state_parts_for_test().2,
            ),
            "policy state equals archive state-config + screen + quantized digest"
        );
    }

    #[test]
    fn merge_from_unions_disjoint_distinct_sets_across_episodes_and_sums_counters() {
        let mut p1 = LearnedPolicy::new(1);
        let mut p2 = LearnedPolicy::new(2);
        let a = PolicyStateKey::test(100);
        let b = PolicyStateKey::test(101);
        let c = PolicyStateKey::test(102);
        let d = PolicyStateKey::test(103);
        p1.observe_state(a);
        p1.observe_state(b);
        p2.observe_state(b);
        p2.observe_state(c);
        p1.record_selected(a, "key:Shared", Evidence::Declared);
        p1.record_selected(a, "key:OnlyA", Evidence::Declared);
        p2.record_selected(b, "key:Shared", Evidence::Declared);
        p2.record_selected(b, "key:OnlyB", Evidence::Declared);
        p1.observe_outcome(a, "key:OnlyA", Evidence::Declared, true, d, 10);
        p2.observe_outcome(b, "key:OnlyB", Evidence::Declared, true, c, 20);
        let mut merged = p1.summary();
        merged.merge_from(&p2.summary());
        assert_eq!(merged.states_seen, 3, "union of {{a,b}} and {{b,c}}");
        assert_eq!(merged.states_visited, 2, "union of {{d}} and {{c}}");
        assert_eq!(
            merged.candidates_tried, 3,
            "union of {{Shared,OnlyA}} and {{Shared,OnlyB}}"
        );
        assert_eq!(merged.actions_selected, 4);
        assert_eq!(merged.updates, 2);
        assert_eq!(merged.attributed_reactions, 2);
        assert_eq!(merged.states_repeated, 0);
        assert_eq!(merged.evictions, 0);
    }

    #[test]
    fn merge_from_preserves_counts_when_one_side_was_deserialized() {
        let live = test_summary();
        // Round-trip drops the serde-skipped identity sets while preserving counts.
        let json = serde_json::to_string(&live).unwrap();
        let mut deserialized: LearnedSummary = serde_json::from_str(&json).unwrap();
        assert!(deserialized.seen_state_ids.is_empty());
        deserialized.states_seen = 10;
        deserialized.states_visited = 4;
        deserialized.candidates_tried = 7;
        let before = deserialized.clone();
        let mut merged = live.clone();
        merged.merge_from(&deserialized);
        assert_eq!(
            merged.states_seen, 10,
            "deserialized count must not shrink to live union"
        );
        assert_eq!(merged.states_visited, 4);
        assert_eq!(merged.candidates_tried, 7);
        assert_eq!(merged.updates, before.updates + live.updates);
        assert_eq!(
            merged.attributed_reactions,
            before.attributed_reactions + live.attributed_reactions
        );

        // The same conservative max applies in the other merge direction.
        let mut merged_reverse = deserialized;
        merged_reverse.merge_from(&live);
        assert_eq!(merged_reverse.states_seen, 10);
        assert_eq!(merged_reverse.states_visited, 4);
        assert_eq!(merged_reverse.candidates_tried, 7);
    }

    #[test]
    fn summary_counts_states_seen_visited_updates_and_candidates() {
        let mut p = LearnedPolicy::new(5);
        let s0 = PolicyStateKey::test(10);
        let s1 = PolicyStateKey::test(11);
        p.observe_state(s0);
        p.observe_state(s1);
        p.record_selected(s0, "key:KeyA", Evidence::Code);
        p.record_selected(s0, "key:KeyB", Evidence::Blind);
        p.observe_outcome(s0, "key:KeyA", Evidence::Code, true, s1, 3);
        p.observe_outcome(s0, "key:KeyB", Evidence::Blind, false, s1, 4);
        let summary = p.summary();
        assert_eq!(summary.policy, "learned");
        assert_eq!(summary.states_seen, 2);
        assert_eq!(summary.states_visited, 1);
        assert_eq!(summary.states_repeated, 0);
        assert_eq!(summary.actions_selected, 2);
        assert_eq!(summary.candidates_tried, 2);
        assert_eq!(summary.updates, 2);
        assert_eq!(summary.attributed_reactions, 1);
        assert_eq!(summary.table_entries, 2);
        assert_eq!(summary.decay_frames, DECAY_FRAMES);
        assert_eq!(summary.place_quantization_cell, PLACE_QUANTIZATION_CELL);
    }
}
