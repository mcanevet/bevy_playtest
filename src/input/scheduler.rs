//! The explorer v2 scheduler: decides WHAT to try next.
//!
//! Sits beside the driver loop (not as a system): each frame, after
//! `app.update()`, the driver hands it the freshly built
//! [`ActionSurface`] and the reaction records the
//! [`ReactionDetector`](super::reaction::ReactionDetector) closed, and
//! asks it for the next [`Action`] to queue on the
//! [`ActionQueue`](super::deliver::ActionQueue) when the devices are
//! free. It owns no random draws: its decisions are a pure function of
//! (surface, records so far), so the same game produces the same
//! actions.
//!
//! Policy, in order:
//!
//! 1. every candidate once per screen, strongest evidence first
//!    ([`Evidence`] order), blind last; a new screen key plans a fresh
//!    first pass for every click and drag candidate, reacted ones
//!    included. Keys do not depend on the screen: a key keeps its
//!    first try, its queued search and its search mark across screen
//!    changes (HUD churn flips the screen key often, and keys must
//!    still finish their search or go cold); reacted keys keep being
//!    re-swept by the refill. Gamepad candidates behave like keys here
//!    (non-spatial, no chords with keys or other pads);
//! 2. candidates that did not react on their first try earn ONE small
//!    bounded search, ever: up to [`SEARCH_TRIES`] attempts — clicks get
//!    low-discrepancy points spread over their regions plus a double
//!    click; keys (and gamepad buttons/axes, which behave like keys:
//!    non-spatial, no chords) get ONE attempt, the longer hold
//!    ([`Action::Keys`] compiles to a single press, so a “double press”
//!    would only lengthen it; a real double-tap needs a compound
//!    action, later step). Double clicks are real: [`Action::Click`]
//!    has a `count`;
//! 3. a key that reacts is revisited later and combined with other
//!    reacted keys into CHORDS — one [`Action::Keys`] with both keys.
//!    Click/drag “sequences” are NOT produced: the action language has
//!    no compound action, so two actions a window apart are not a
//!    sequence; replaying sequences belongs to the Go-Explore archive
//!    (later step). Work queued by a reaction (revisit, chord) survives
//!    the screen change that reaction caused;
//! 4. a candidate that exhausted its single search without ever
//!    reacting is demoted (cold): on later screens it is tried after
//!    the blind tier, with one first try only;
//! 5. gamepad candidates are promoted early: when the surface offers
//!    pad candidates and every non-pad candidate on the current screen
//!    has already had its first try with none of them ever reacting,
//!    the pad candidates are ranked as declared (top tier) on that
//!    screen instead of waiting behind the evidence order. Deterministic
//!    and per-screen (re-evaluated by [`Scheduler::plan`]). A pad is
//!    never combined into a chord with keys;
//! 6. when the screen's plan is drained, [`Scheduler::emit`] falls back
//!    to [`Scheduler::refill`]: reacted candidates are re-swept with
//!    rotating aim, cold ones are occasionally retried — input never
//!    stops for the rest of the budget.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use bevy_math::Vec2;

use super::action::Action;
use super::reaction::ReactionRecord;
use super::surface::{ActionSurface, Candidate, Evidence, Gesture};

/// Search attempts a non-reacting candidate earns, after its first try.
pub(crate) const SEARCH_TRIES: u8 = 3;
/// Where the search tries aim inside a region (fractions of its size):
/// spread out on both axes and strictly inside, never on an edge or a
/// corner (picking excludes edges, and a clamped fraction lands on the
/// corner).
const SEARCH_POINTS: [Vec2; 3] = [
    Vec2::new(0.25, 0.375),
    Vec2::new(0.75, 0.625),
    Vec2::new(0.5, 0.875),
];
/// Frames for the "longer hold" search variant.
pub(crate) const LONG_HOLD: u32 = 30;
/// Reacted candidates combined pairwise (strongest first), to bound
/// the chord/sequence combinatorics.
pub(crate) const COMBINE_HEAD: usize = 4;

/// Why a queued action is worth a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probe {
    /// The candidate's first try on this screen.
    First,
    /// Bounded search inside a candidate that did not react.
    Search(u8),
    /// A candidate that reacted, aimed somewhere new.
    Revisit,
    /// Chords of reacted candidates (keys only).
    Combine,
    /// The one-time gamepad connect, before the first pad candidate.
    Connect,
    /// Idle fallback (the plan is drained): a re-sweep of a reacted
    /// candidate or an occasional cold retry, so input keeps flowing
    /// within the budget.
    Refill,
}

/// One scheduled action: what to run, and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Work {
    pub(crate) action: Action,
    pub(crate) probe: Probe,
    /// Owning candidate key, when the work belongs to one candidate
    /// (None for connect/chords). The learned policy uses it to credit
    /// the reward update to the selected key.
    pub(crate) key: Option<String>,
}

impl Work {
    fn new(action: Action, probe: Probe) -> Self {
        Self {
            action,
            probe,
            key: None,
        }
    }

    fn tagged(action: Action, probe: Probe, key: String) -> Self {
        Self {
            action,
            probe,
            key: Some(key),
        }
    }
}

/// How a queued try varies the candidate's plain action.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Variant {
    Base,
    DoubleClick,
    LongHold,
}

/// A candidate's queued try: only WHERE to aim (region index, fraction
/// inside it, variant), not concrete coordinates. The action is built
/// at emission from the candidate as the current surface shows it, so
/// an entity-backed widget that moved since the try was queued is hit
/// where it is now, not where it was.
#[derive(Clone, Debug)]
struct Queued {
    probe: Probe,
    region: usize,
    frac: Vec2,
    variant: Variant,
    /// The candidate to aim at when its key is not on the surface (a
    /// revisit owed to a reaction that changed the screen, for a
    /// candidate without an entity): the surface the reaction's action
    /// was emitted on.
    fallback: Option<AimedAt>,
}

impl Queued {
    fn new(probe: Probe, region: usize, frac: Vec2, variant: Variant) -> Self {
        Self {
            probe,
            region,
            frac,
            variant,
            fallback: None,
        }
    }

    /// The concrete action against `candidate`.
    fn action(&self, candidate: &Candidate, window: Vec2) -> Action {
        let base = candidate.action(self.region, self.frac, window);
        match self.variant {
            Variant::Base => base,
            Variant::DoubleClick => double_click(base),
            Variant::LongHold => long_hold(base),
        }
    }
}

/// A candidate's memory, carried across screens.
#[derive(Clone, Debug, Default)]
struct CandState {
    /// Ever caused a novel change.
    reacted: bool,
    /// Closed reaction windows so far.
    tries: u8,
    /// Already got its one bounded search: never grows another.
    searched: bool,
    /// Exhausted its search without ever reacting: demoted below the
    /// blind tier on later screens.
    cold: bool,
    /// A click or drag: its first try and search belong to a screen.
    spatial: bool,
    /// Stands for one entity: when it leaves the surface, the entity
    /// is gone, and so is any reason to aim at where it was.
    entity: bool,
    /// The [`Scheduler::plan`] count at which it was last on the
    /// surface, for pruning ([`MAX_REMEMBERED`]).
    last_seen: u64,
}

/// Candidate memories kept at most. Entity-backed keys are unique per
/// entity, so HUD churn (score popups spawning and despawning) mints
/// new keys all run long: past the cap, the memories of the candidates
/// absent from the surface the longest are forgotten.
pub(crate) const MAX_REMEMBERED: usize = 4096;

/// Order candidates for the first pass: strongest evidence first,
/// demoted (cold) candidates after the blind tier. Stable: equal keys
/// keep the surface's own order (BTreeMap iteration breaks the tie on
/// the candidate key, which is deterministic).
fn sweep_rank(evidence: Evidence, cold: bool, pad_urgent: bool, is_pad: bool) -> (u8, bool) {
    if pad_urgent && is_pad {
        return (0, false);
    }
    // Evidence is ordered strongest first; flip so weaker sorts later.
    let tier = match evidence {
        Evidence::Declared => 0,
        Evidence::Code => 1,
        Evidence::Learned => 2,
        Evidence::Hittable => 3,
        Evidence::Blind => 4,
    };
    (if cold { 5 } else { tier }, cold)
}

/// Whether a candidate is a gamepad input (button or axis).
fn is_pad_gesture(gesture: &Gesture) -> bool {
    matches!(gesture, Gesture::PadButton(_) | Gesture::PadAxis { .. })
}

/// What an emitted action was aimed at, stored with the emitted entry
/// so a reaction can build follow-ups from the surface the action was
/// emitted on: by the time the window closes, the surface may
/// already describe a NEW screen, where the candidate is gone.
pub(crate) type AimedAt = Arc<Candidate>;

/// Key of an emitted action's owning candidate (shared, cheap to clone).
type KeyId = Arc<str>;

/// The scheduler's memory: candidate states keyed by candidate id,
/// remembered across surface rebuilds and screens.
#[derive(Default)]
pub(crate) struct Scheduler {
    /// Candidate states, keyed by the surface's unique candidate key.
    cands: BTreeMap<String, CandState>,
    /// Work scheduled but not yet handed out, by candidate key.
    queued: BTreeMap<String, VecDeque<Queued>>,
    /// Work that belongs to no one candidate (chords and sequences
    /// belong to two at once).
    transient: VecDeque<Work>,
    /// Owning candidate key, probe and aimed-at candidate of each
    /// emitted action, oldest first (`None` key for combined pairs):
    /// records close in the same order actions are emitted — one
    /// action is in flight at a time.
    emitted: VecDeque<(Option<KeyId>, Probe, Option<AimedAt>)>,
    /// Pairs already combined (their chord is queued).
    combined: std::collections::BTreeSet<(String, String)>,
    /// Per-screen sweep rank of each candidate key ([`sweep_rank`])
    /// plus its index on the surface, recomputed by
    /// [`Scheduler::plan`]: the emit order. The index breaks ties
    /// within a tier, so the surface's own order (e.g. the code tier
    /// ranked most-referenced first) reaches emission instead of the
    /// alphabetical key order.
    ranks: BTreeMap<String, (u8, bool, usize)>,
    /// The screen key the current plan was built for.
    screen: Option<u64>,
    /// Candidate keys that have reacted, in reaction order, capped for
    /// combining ([`COMBINE_HEAD`]).
    reacted: Vec<String>,
    /// Candidate keys whose first try was planned or emitted on the
    /// current screen (kept key-like across screens: `plan` uses it to
    /// avoid queueing a duplicate first pass).
    firsts_done: BTreeMap<String, u64>,
    /// Candidate keys whose First probe was actually emitted (and
    /// ingested) on the current screen: the pad-urgency rule counts
    /// these, not `firsts_done` (which records planned candidates).
    firsts_tried: BTreeMap<String, u64>,
    /// The one-time PadConnect has been emitted: pad candidates may be
    /// emitted only after it.
    pad_connected: bool,
    /// The window size of the surface the plan was built for.
    window: Vec2,
    /// Rotates the idle-fill fallback: which reacted candidate gets
    /// the next refill tick (separate counters per roster, so neither
    /// skips members).
    fill_reacted: usize,
    /// Rotates the cold-retry picks, a separate counter so neither
    /// roster skips members.
    fill_cold: usize,
    /// Ticks since the last refill, choosing reacted vs cold.
    fill_tick: usize,
    /// [`Scheduler::plan`] calls so far: the clock of `last_seen`.
    plans: u64,
    /// Candidate keys ever emitted at least once (coverage bookkeeping,
    /// run-long and never pruned so the report counts every try).
    tried: BTreeSet<String>,
    /// Candidate keys whose action ever reacted (coverage bookkeeping).
    reacted_coverage: BTreeSet<String>,
    /// Input kinds ever emitted (coverage bookkeeping, run-long).
    tried_kinds: BTreeSet<&'static str>,
    /// Candidate key credited by the last ingested record, when it
    /// reacted (transient handoff to the driver's replay confirmation).
    last_key_reaction: Option<String>,
}

impl Scheduler {
    /// Learn from one closed reaction window: mark the candidate that
    /// produced it reacted or (still) not, grow its search or demote
    /// it when the search is spent, and combine it with earlier
    /// reacted candidates.
    ///
    /// Returns the candidate the action was aimed at when the record
    /// reacted, so the caller can learn from it (a reacting click's
    /// archetype).
    pub(crate) fn ingest(
        &mut self,
        record: &ReactionRecord,
        surface: &ActionSurface,
    ) -> Option<AimedAt> {
        self.last_key_reaction = None;
        let (key, probe, aimed) = self.emitted.pop_front()?;
        let reacted = record.reacted().then(|| aimed.clone()).flatten();
        self.learn(record, key, probe, aimed, surface);
        reacted
    }

    /// Candidate key whose action just reacted, consumed by the driver
    /// to schedule replay confirmation (keys and chords only are
    /// confirmed; other input kinds return `None`).
    pub(crate) fn take_key_reaction(&mut self) -> Option<String> {
        self.last_key_reaction.take()
    }

    /// The bookkeeping half of [`Scheduler::ingest`].
    fn learn(
        &mut self,
        record: &ReactionRecord,
        key: Option<KeyId>,
        probe: Probe,
        aimed: Option<AimedAt>,
        surface: &ActionSurface,
    ) {
        let Some(key) = key else {
            return; // a combined pair: nobody owns the record.
        };
        let key = key.to_string();
        let first_try = probe == Probe::First;
        if first_try {
            self.firsts_tried.insert(key.clone(), record.frame);
        }
        let Some(state) = self.cands.get_mut(&key) else {
            return;
        };
        state.tries = state.tries.saturating_add(1);
        if !record.reacted() {
            if !state.reacted && first_try {
                // One bounded search per candidate, grown only from its
                // first try — a failed search try must not grow more.
                self.grow_search(&key, aimed.as_deref());
            } else if !state.reacted
                && state.searched
                && self
                    .queued
                    .get(&key)
                    .is_none_or(|q| !q.iter().any(|w| matches!(w.probe, Probe::Search(_))))
            {
                // Its single search is spent (the LAST queued search
                // try failed — marking cold after the FIRST failed
                // Search record demoted candidates whose Search(1) /
                // Search(2) were about to win) and it never reacted:
                // demote.
                state.cold = true;
            }
            return;
        }
        let first = !state.reacted;
        state.reacted = true;
        self.reacted_coverage.insert(key.clone());
        if matches!(
            aimed.as_deref().map(|c| &c.gesture),
            Some(Gesture::Key(_) | Gesture::Keys(_))
        ) {
            self.last_key_reaction = Some(key.clone());
        }
        // A reaction clears the demotion: a candidate
        // that came back different deserves its evidence tier again.
        state.cold = false;
        if first {
            self.reacted.push(key.clone());
            if self.reacted.len() > COMBINE_HEAD {
                self.reacted.remove(0);
            }
            self.on_first_reaction(&key, aimed.as_deref(), surface);
        }
    }

    /// Queue `work` under `key` (or `transient` when `key` is `None`,
    /// for combined pairs).
    fn push(&mut self, key: &str, try_: Queued) {
        self.queued
            .entry(key.to_string())
            .or_default()
            .push_back(try_);
    }

    /// Queue search work for a candidate that did not react on its
    /// first try (and is not already cold: a cold candidate never earns
    /// a second search, even on a later screen): low-discrepancy
    /// points spread over its regions, a longer hold, a double click.
    /// Keys only get the long hold — `Action::Keys` compiles to one
    /// press, so a “double press” would only lengthen it; a real
    /// double tap needs a compound action (later step).
    fn grow_search(&mut self, key: &str, aimed: Option<&Candidate>) {
        let Some(state) = self.cands.get_mut(key) else {
            return;
        };
        if state.searched || state.cold {
            return; // one bounded search per candidate, ever.
        }
        let Some(candidate) = aimed else {
            return;
        };
        state.searched = true;
        if matches!(
            candidate.gesture,
            Gesture::Key(_)
                | Gesture::Keys(_)
                | Gesture::Text(_)
                | Gesture::PadButton(_)
                | Gesture::PadAxis { .. }
        ) {
            // Keys and declared chords get ONE search variant: the long
            // hold. `Action::Keys` compiles to a single press, so
            // repeating the one-frame press that just failed would be
            // waste. A real double-tap needs a compound action.
            self.push(
                key,
                Queued::new(Probe::Search(0), 0, Vec2::splat(0.5), Variant::LongHold),
            );
            return;
        }
        for (i, frac) in (0..SEARCH_TRIES).zip(SEARCH_POINTS) {
            let region = usize::from(i) % candidate.regions.len().max(1);
            let variant = if i == 0 {
                Variant::DoubleClick
            } else {
                Variant::Base
            };
            self.push(key, Queued::new(Probe::Search(i), region, frac, variant));
        }
    }

    /// A candidate reacted for the first time: queue a revisit (aim
    /// somewhere new on its regions) and pair it with every earlier
    /// reacted candidate — a key chord compiles to one `Action::Keys`,
    /// so chords are kept. Click/drag “sequences” are NOT queued: the
    /// action language has no compound action, so two transient items
    /// a window apart are not a sequence (replaying sequences belongs
    /// to the Go-Explore archive, a later step).
    fn on_first_reaction(&mut self, key: &str, aimed: Option<&Candidate>, surface: &ActionSurface) {
        // The revisit comes from the surface the action was emitted on:
        // after a screen change `surface.by_key(key)` is gone.
        if let Some(candidate) = aimed {
            if !candidate.regions.is_empty() {
                let mut revisit = Queued::new(
                    Probe::Revisit,
                    candidate.regions.len() - 1,
                    Vec2::splat(0.5),
                    Variant::Base,
                );
                revisit.fallback = Some(Arc::new(candidate.clone()));
                self.push(key, revisit);
            }
        }
        let Some(this_candidate) = aimed else {
            return;
        };
        let mut earlier = self.reacted.clone();
        earlier.pop(); // `key` itself was just appended.
        for other in earlier {
            let pair_key = if other.as_str() < key {
                (other.clone(), key.to_string())
            } else {
                (key.to_string(), other.clone())
            };
            if self.combined.contains(&pair_key) {
                continue; // already paired.
            }
            // The partner must be ON THE CURRENT surface for its key
            // name; keys persist across screens.
            let Some(other_candidate) = surface.by_key(&other) else {
                continue;
            };
            // Only key pairs combine (chords). Mixed or click pairs
            // have no compound action yet.
            if let (Gesture::Key(_), Gesture::Key(_)) =
                (&other_candidate.gesture, &this_candidate.gesture)
            {
                self.transient.push_back(Work::new(
                    Action::Keys {
                        keys: chord_keys(other_candidate, this_candidate),
                        hold: 1,
                    },
                    Probe::Combine,
                ));
                // Insert only AFTER the chord is queued: a pair refused
                // here must stay combinable.
                self.combined.insert(pair_key);
            }
        }
    }

    /// Plan the current screen's first pass: (re)build the sweep order
    /// strongest-evidence-first and queue one first try per candidate
    /// — reacted candidates included: keys do not depend on the
    /// screen, and the widget behind a reacted key may well react on
    /// the next screen too. A screen change keeps follow-up work
    /// (revisits, chords) — it is owed to the reaction that caused
    /// the change — but everyone gets a fresh first try.
    pub(crate) fn plan(&mut self, surface: &ActionSurface) {
        if self.screen != Some(surface.screen) {
            self.screen = Some(surface.screen);
            // Only screen-dependent (click and drag) candidates start
            // over: keys keep their first-try mark, queued search and
            // search mark (module doc, policy 1).
            let spatial: std::collections::BTreeSet<String> = self
                .cands
                .iter()
                .filter(|(_, s)| s.spatial)
                .map(|(k, _)| k.clone())
                .collect();
            self.firsts_done.retain(|k, _| !spatial.contains(k));
            self.firsts_tried.retain(|k, _| !spatial.contains(k));
            // Dropped: First and Search items truthfully belong to the
            // old screen (old coordinates, old regions). Kept: Revisit
            // work, owed to the reaction that caused the screen change.
            //
            // Design choice: a candidate whose queued
            // Search items are dropped loses the `searched` mark too —
            // the lost search never ran, so it may be attempted again
            // on a later screen instead of being stuck un-demotable
            // and un-searchable forever.
            let mut dropped_search: Vec<String> = Vec::new();
            for (key, queue) in self.queued.iter_mut() {
                if !spatial.contains(key) {
                    continue;
                }
                if queue.iter().any(|w| matches!(w.probe, Probe::Search(_))) {
                    dropped_search.push(key.clone());
                }
                queue.retain(|w| matches!(w.probe, Probe::Revisit));
            }
            self.queued.retain(|_, q| !q.is_empty());
            for key in dropped_search {
                if let Some(state) = self.cands.get_mut(&key) {
                    state.searched = false;
                }
            }
        }
        self.window = surface.window;
        self.ranks.clear();
        self.plans += 1;
        // Pad prioritisation (module doc, policy 5): promote pads when
        // the surface has pad candidates and every non-pad candidate on
        // the CURRENT screen has actually been emitted (and its first
        // try ingested) with none of them reacting. Deterministic,
        // recomputed each plan; cross-screen remembered keys that are
        // not on this screen do not count.
        let pad_urgent = {
            let has_pad = surface.keyed().any(|(_, c)| is_pad_gesture(&c.gesture));
            let mut non_pad_all_tried = true;
            let mut non_pad_reacted = false;
            for (key, candidate) in surface.keyed() {
                if is_pad_gesture(&candidate.gesture) {
                    continue;
                }
                if !self.firsts_tried.contains_key(&key) {
                    non_pad_all_tried = false;
                }
                if self.cands.get(&key).is_some_and(|s| s.reacted) {
                    non_pad_reacted = true;
                }
            }
            has_pad && non_pad_all_tried && !non_pad_reacted
        };
        for (index, (key, candidate)) in surface.keyed().enumerate() {
            let state = self.cands.entry(key.clone()).or_default();
            // A chord and a pad input are key-like: no region, and
            // their progress survives screen changes.
            state.spatial = !matches!(
                candidate.gesture,
                Gesture::Key(_)
                    | Gesture::Keys(_)
                    | Gesture::Text(_)
                    | Gesture::PadButton(_)
                    | Gesture::PadAxis { .. }
            );
            state.entity = candidate.entity.is_some();
            state.last_seen = self.plans;
            let is_pad = is_pad_gesture(&candidate.gesture);
            let (tier, cold) = sweep_rank(candidate.evidence, state.cold, pad_urgent, is_pad);
            self.ranks.insert(key.clone(), (tier, cold, index));
            if self.firsts_done.contains_key(&key) {
                continue; // tried or planned on this screen already.
            }
            self.firsts_done.insert(key.clone(), surface.screen);
            self.queued.entry(key).or_default().push_back(Queued::new(
                Probe::First,
                0,
                Vec2::splat(0.5),
                Variant::Base,
            ));
        }
        self.prune();
        // Chord repair: a reacted pair whose
        // partner was missing when one of them reacted was left
        // uncombined; when both are back on the surface, queue the
        // chord now.
        let reacted: Vec<String> = self.reacted.clone();
        for (i, a) in reacted.iter().enumerate() {
            for b in reacted.iter().skip(i + 1) {
                // `combined` stores SORTED pairs; looking up reaction
                // order always missed when the earlier-reacting key
                // sorts after the later one — queueing the same chord
                // on every plan() forever.
                let (first, second) = if a < b { (a, b) } else { (b, a) };
                if self.combined.contains(&(first.clone(), second.clone())) {
                    continue;
                }
                let (Some(ca), Some(cb)) = (surface.by_key(first), surface.by_key(second)) else {
                    continue;
                };
                if let (Gesture::Key(_), Gesture::Key(_)) = (&ca.gesture, &cb.gesture) {
                    self.transient.push_back(Work::new(
                        Action::Keys {
                            keys: chord_keys(ca, cb),
                            hold: 1,
                        },
                        Probe::Combine,
                    ));
                    self.combined.insert((first.clone(), second.clone()));
                }
            }
        }
    }

    /// Rank of a queued item for emission: probe class first (the
    /// first pass covers every candidate before the bounded searches
    /// start), then the candidate's evidence tier (cold demoted), then
    /// its position on the surface.
    fn emit_rank(&self, key: &str, probe: Probe) -> (u8, u8, bool, usize) {
        let (tier, cold, index) =
            self.ranks
                .get(key)
                .copied()
                .unwrap_or((u8::MAX, false, usize::MAX));
        let class = match probe {
            Probe::First => 0,
            Probe::Search(_) | Probe::Revisit => 1,
            Probe::Combine => 2,
            Probe::Refill => 3,
            Probe::Connect => u8::MAX,
        };
        (class, tier, cold, index)
    }

    /// The next action to run, if any: strongest evidence first among
    /// the queues, combined work last. Returns `None` when everything
    /// planned so far is already in flight or done.
    pub(crate) fn emit(&mut self, surface: &ActionSurface) -> Option<Work> {
        let work = self.emit_inner(surface, None);
        if let Some(work) = &work {
            self.tried_kinds.insert(work.action.input_kind());
        }
        work
    }

    /// Learned-policy emission: the same queues and refill mechanics,
    /// but candidate keys are ordered by the policy's preference ranks
    /// (lower is preferred) instead of the scheduler's evidence ranks.
    pub(crate) fn emit_with_preference(
        &mut self,
        surface: &ActionSurface,
        prefer: &BTreeMap<String, usize>,
    ) -> Option<Work> {
        let work = self.emit_inner(surface, Some(prefer));
        if let Some(work) = &work {
            self.tried_kinds.insert(work.action.input_kind());
        }
        work
    }

    fn emit_inner(
        &mut self,
        surface: &ActionSurface,
        prefer: Option<&BTreeMap<String, usize>>,
    ) -> Option<Work> {
        // First tries before searches (surface order, then key order,
        // breaks ties): chords only when every candidate queue is
        // drained.
        while let Some(key) = self
            .queued
            .iter()
            .filter(|(_, q)| !q.is_empty())
            .min_by(|(ka, qa), (kb, qb)| {
                if let Some(prefer) = prefer {
                    let pa = prefer.get(*ka).copied().unwrap_or(usize::MAX);
                    let pb = prefer.get(*kb).copied().unwrap_or(usize::MAX);
                    return pa.cmp(&pb).then_with(|| {
                        let ra = self.emit_rank(ka, qa.front().expect("nonempty").probe);
                        let rb = self.emit_rank(kb, qb.front().expect("nonempty").probe);
                        ra.cmp(&rb).then_with(|| ka.cmp(kb))
                    });
                }
                let ra = self.emit_rank(ka, qa.front().expect("nonempty").probe);
                let rb = self.emit_rank(kb, qb.front().expect("nonempty").probe);
                ra.cmp(&rb).then_with(|| ka.cmp(kb))
            })
            .map(|(key, _)| key.clone())
        {
            // Which candidate the action aimed at — resolved from the
            // current surface NOW, because later (when the window
            // closes) a new screen may already hide it.
            let aimed = surface.by_key(&key).cloned().map(Arc::new);
            let probe = self.queued[&key].front().expect("nonempty").probe;
            let entity = self.cands.get(&key).is_some_and(|s| s.entity);
            if aimed.is_none() && (entity || matches!(probe, Probe::First | Probe::Search(_))) {
                // The candidate vanished from this screen: its first
                // try and search were aimed at where it used to be,
                // and an entity-backed candidate's entity is gone.
                self.drop_vanished(&key);
                continue;
            }
            // Pad candidates are scheduled only after the one-time
            // PadConnect action: emit the connect first as its own
            // Work item with its own reaction window, and let the
            // driver wait for that window to close before the first
            // pad candidate runs.
            if !self.pad_connected && aimed.as_deref().is_some_and(|c| is_pad_gesture(&c.gesture)) {
                self.pad_connected = true;
                self.emitted.push_back((None, Probe::Connect, None));
                return Some(Work::new(Action::PadConnect, Probe::Connect));
            }
            let try_ = self
                .queued
                .get_mut(&key)
                .and_then(|q| q.pop_front())
                .expect("queue was just checked nonempty");
            // Built NOW from the candidate as this surface shows it:
            // the try was queued as an aim, not as coordinates.
            let Some(target) = aimed.clone().or_else(|| try_.fallback.clone()) else {
                continue;
            };
            let work = Work::tagged(
                try_.action(&target, surface.window),
                try_.probe,
                key.clone(),
            );
            self.tried.insert(key.clone());
            self.emitted
                .push_back((Some(Arc::from(key.as_str())), work.probe, aimed));
            return Some(work);
        }
        if let Some(work) = self.transient.pop_front() {
            self.emitted.push_back((None, work.probe, None));
            return Some(work);
        }
        match prefer {
            Some(prefer) => self.refill_preferred(surface, prefer),
            None => self.refill(surface),
        }
    }

    /// Learned-policy idle fallback: choose the best-ranked present
    /// candidate and synthesize a refill work item with the scheduler's
    /// rotating aim. Keeps the scheduler's `refill` byte-identical.
    fn refill_preferred(
        &mut self,
        surface: &ActionSurface,
        prefer: &BTreeMap<String, usize>,
    ) -> Option<Work> {
        let present: Vec<(String, &Candidate)> = surface.keyed().collect();
        if present.is_empty() {
            return None;
        }
        let (key, _) = present
            .iter()
            .min_by(|(ka, _), (kb, _)| {
                let pa = prefer.get(ka).copied().unwrap_or(usize::MAX);
                let pb = prefer.get(kb).copied().unwrap_or(usize::MAX);
                pa.cmp(&pb).then_with(|| ka.cmp(kb))
            })?
            .clone();
        let candidate = surface.by_key(&key)?;
        let tick = self.fill_tick;
        self.fill_tick += 1;
        let region = tick % candidate.regions.len().max(1);
        let frac = Vec2::new(
            (tick % 3) as f32 / 4.0 + 0.25,
            ((tick + 1) % 3) as f32 / 4.0 + 0.25,
        );
        let aimed = Arc::new(candidate.clone());
        self.tried.insert(key.clone());
        self.emitted
            .push_back((Some(Arc::from(key.as_str())), Probe::Refill, Some(aimed)));
        Some(Work::tagged(
            candidate.action(region, frac, surface.window),
            Probe::Refill,
            key,
        ))
    }

    /// Forget the candidates absent from the surface the longest once
    /// more than [`MAX_REMEMBERED`] are remembered, with their queued
    /// work and first-try marks. Candidates on the current surface are
    /// never forgotten.
    fn prune(&mut self) {
        let excess = self.cands.len().saturating_sub(MAX_REMEMBERED);
        if excess == 0 {
            return;
        }
        let mut absent: Vec<(u64, String)> = self
            .cands
            .iter()
            .filter(|(_, s)| s.last_seen < self.plans)
            .map(|(k, s)| (s.last_seen, k.clone()))
            .collect();
        absent.sort();
        for (_, key) in absent.into_iter().take(excess) {
            self.cands.remove(&key);
            self.queued.remove(&key);
            self.firsts_done.remove(&key);
            self.firsts_tried.remove(&key);
            self.reacted.retain(|k| *k != key);
        }
    }

    /// Drop the work queued for a candidate that is not on the current
    /// surface, without stranding it: its first try is no longer
    /// marked done (a later plan that sees it again queues a fresh
    /// one), and a dropped search never ran, so the candidate may
    /// search again instead of staying un-searchable and un-demotable —
    /// the rule [`Scheduler::plan`] applies on a screen change.
    /// Revisits stay for candidates without an entity (owed to a
    /// reaction, like on a screen change); an entity-backed candidate
    /// off the surface means its entity is gone, so its revisit would
    /// aim at nothing and is dropped too.
    fn drop_vanished(&mut self, key: &str) {
        let entity = self.cands.get(key).is_some_and(|s| s.entity);
        let Some(queue) = self.queued.get_mut(key) else {
            return;
        };
        let dropped_search = queue.iter().any(|w| matches!(w.probe, Probe::Search(_)));
        queue.retain(|w| !entity && !matches!(w.probe, Probe::First | Probe::Search(_)));
        if queue.is_empty() {
            self.queued.remove(key);
        }
        self.firsts_done.remove(key);
        self.firsts_tried.remove(key);
        if dropped_search {
            if let Some(state) = self.cands.get_mut(key) {
                state.searched = false;
            }
        }
    }

    /// The idle fallback: one work item synthesized from the
    /// candidate roster — mostly re-sweeps of reacted candidates (with
    /// rotating region and aim so each visit differs), every third
    /// tick a retry of a cold one. Returns `None` only for an empty
    /// surface with no memory.
    fn refill(&mut self, surface: &ActionSurface) -> Option<Work> {
        // Only keys ON the current surface may be picked: picking from
        // every candidate ever seen and then
        // `by_key`-failing silenced the bot for the rest of the run.
        let present: Vec<String> = surface.keyed().map(|(k, _)| k).collect();
        let reacted: Vec<String> = present
            .iter()
            .filter(|k| self.cands.get(k.as_str()).is_some_and(|s| s.reacted))
            .cloned()
            .collect();
        let cold: Vec<String> = present
            .iter()
            .filter(|k| self.cands.get(k.as_str()).is_some_and(|s| s.cold))
            .cloned()
            .collect();
        if reacted.is_empty() && cold.is_empty() {
            // Nobody reacted and nobody is cold: sweep the whole
            // surface in order — better than silence.
            let roster: Vec<(String, &Candidate)> = surface.keyed().collect();
            let n = roster.len();
            if n == 0 {
                return None;
            }
            let i = self.fill_tick % n;
            self.fill_tick += 1;
            let (key, candidate) = &roster[i];
            self.tried.insert(key.clone());
            let key_arc = Arc::from(key.as_str());
            let aimed = Arc::new((*candidate).clone());
            self.emitted
                .push_back((Some(key_arc), Probe::Refill, Some(aimed)));
            return Some(Work::tagged(
                candidate.action(
                    i % candidate.regions.len().max(1),
                    Vec2::splat(0.5),
                    surface.window,
                ),
                Probe::Refill,
                key.clone(),
            ));
        }
        // Every COLD_RETRY-th tick goes to a cold candidate; each
        // roster has its OWN rotating counter so no member is skipped
        // by the shared tick arithmetic.
        const COLD_RETRY: usize = 3;
        self.fill_tick += 1;
        let pick_cold = !cold.is_empty() && self.fill_tick.is_multiple_of(COLD_RETRY);
        let (key, candidate_idx_tick) = if pick_cold || reacted.is_empty() {
            let n = cold.len();
            let k = cold[self.fill_cold % n].clone();
            self.fill_cold += 1;
            (k, self.fill_cold)
        } else {
            let n = reacted.len();
            let k = reacted[self.fill_reacted % n].clone();
            self.fill_reacted += 1;
            (k, self.fill_reacted)
        };
        let candidate = surface.by_key(&key)?;
        let tick = candidate_idx_tick;
        let region = tick % candidate.regions.len().max(1);
        let frac = Vec2::new(
            (tick % 3) as f32 / 4.0 + 0.25,
            ((tick + 1) % 3) as f32 / 4.0 + 0.25,
        );
        let aimed = Arc::new(candidate.clone());
        self.tried.insert(key.clone());
        self.emitted
            .push_back((Some(Arc::from(key.as_str())), Probe::Refill, Some(aimed)));
        Some(Work::tagged(
            candidate.action(region, frac, surface.window),
            Probe::Refill,
            key,
        ))
    }
    /// Candidate keys on `surface` whose fresh first-pass try for this
    /// screen has not yet been emitted (still queued, or not yet
    /// planned). Spatial candidates get a fresh First per screen, so
    /// the run-long `tried` set alone would count a new screen's fresh
    /// candidates as already tried.
    pub(crate) fn untried_on(&self, surface: &ActionSurface) -> u64 {
        surface
            .keyed()
            .filter(|(key, _)| {
                let key = key.as_str();
                let done_on_this_screen = self.firsts_done.get(key) == Some(&surface.screen);
                if done_on_this_screen {
                    // A first try was planned on this screen: untried
                    // until it is emitted (still queued).
                    self.queued
                        .get(key)
                        .is_some_and(|q| q.iter().any(|w| w.probe == Probe::First))
                } else {
                    // Not planned on this screen yet: spatial candidates
                    // get a fresh first pass per screen, keys only count
                    // as untried when never tried at all.
                    let spatial = self.cands.get(key).is_some_and(|s| s.spatial);
                    spatial || !self.tried.contains(key)
                }
            })
            .count() as u64
    }

    /// Candidate keys ever emitted (coverage read-only snapshot).
    pub(crate) fn tried_keys(&self) -> &BTreeSet<String> {
        &self.tried
    }

    /// Candidate keys whose action ever reacted (coverage snapshot).
    pub(crate) fn reacted_keys(&self) -> &BTreeSet<String> {
        &self.reacted_coverage
    }

    /// Input kinds ever emitted (coverage read-only snapshot).
    pub(crate) fn tried_kinds(&self) -> &BTreeSet<&'static str> {
        &self.tried_kinds
    }
}

/// The same key press, held longer.
fn long_hold(action: Action) -> Action {
    match action {
        Action::Keys { keys, .. } => Action::Keys {
            keys,
            hold: LONG_HOLD,
        },
        Action::Click {
            button, at, count, ..
        } => Action::Click {
            button,
            at,
            count,
            hold: LONG_HOLD,
        },
        Action::ShiftClick {
            button, at, count, ..
        } => Action::ShiftClick {
            button,
            at,
            count,
            hold: LONG_HOLD,
        },
        Action::PadButton { button, .. } => Action::PadButton {
            button,
            hold: LONG_HOLD,
        },
        Action::PadAxis { axis, value, .. } => Action::PadAxis {
            axis,
            value,
            hold: LONG_HOLD,
        },
        other => other,
    }
}

/// The chord's key names: strongest evidence first.
fn chord_keys(a: &Candidate, b: &Candidate) -> Vec<String> {
    let (Gesture::Key(x), Gesture::Key(y)) = (&a.gesture, &b.gesture) else {
        return Vec::new();
    };
    if a.evidence >= b.evidence {
        vec![x.clone(), y.clone()]
    } else {
        vec![y.clone(), x.clone()]
    }
}
/// The same click, twice (count carries the double in one action).
fn double_click(action: Action) -> Action {
    match action {
        Action::Click {
            button, at, hold, ..
        } => Action::Click {
            button,
            at,
            count: 2,
            hold,
        },
        Action::ShiftClick {
            button, at, hold, ..
        } => Action::ShiftClick {
            button,
            at,
            count: 2,
            hold,
        },
        other => other,
    }
}

// NOTE: click/drag sequences are gone: the action language
// has no compound action, so two transient items a window apart do not
// act as a sequence. Replaying sequences belongs to the Go-Explore
// archive (a later step); key chords stay because they compile to one
// `Action::Keys`.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::reaction::{ReactionBits, ReactionRecord};

    fn surface(candidates: Vec<Candidate>, screen: u64) -> ActionSurface {
        ActionSurface {
            candidates,
            screen,
            window: Vec2::new(1280.0, 720.0),
            pads: Default::default(),
        }
    }

    fn key(name: &str, evidence: Evidence) -> Candidate {
        Candidate {
            gesture: Gesture::Key(name.to_string()),
            evidence,
            label: format!("key:{name}"),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        }
    }

    fn click(label: &str, evidence: Evidence, at: (f32, f32)) -> Candidate {
        Candidate {
            gesture: Gesture::Click {
                button: "Left".to_string(),
            },
            evidence,
            label: label.to_string(),
            archetype: None,
            entity: None,
            regions: vec![bevy_math::Rect::new(at.0, at.1, at.0 + 40.0, at.1 + 20.0)],
        }
    }

    /// A finished record for an emitted action.
    fn record(reacted: bool) -> ReactionRecord {
        ReactionRecord {
            frame: 0,
            end_frame: 10,
            action: Action::Keys {
                keys: vec!["KeyX".into()],
                hold: 1,
            },
            error: None,
            changed: ReactionBits::default(),
            novel: if reacted {
                ReactionBits::STATES
            } else {
                ReactionBits::default()
            },
            baseline: ReactionBits::default(),
        }
    }

    /// Bounded drain: plan, then emit and ingest at most `max` work items
    /// under `reacted`. `emit` falls back to `refill` when the plan is
    /// drained, so it never returns None: always bound it.
    fn drain_n(
        sched: &mut Scheduler,
        surface: &ActionSurface,
        reacted: bool,
        max: usize,
    ) -> Vec<Work> {
        let mut out = Vec::new();
        sched.plan(surface);
        while out.len() < max {
            let Some(work) = sched.emit(surface) else {
                break;
            };
            out.push(work.clone());
            sched.ingest(&record(reacted), surface);
        }
        out
    }

    /// The whole one-shot plan: bounded by the surface size plus the
    /// search, chord and revisit follow-ups it can grow.
    fn drain(sched: &mut Scheduler, surface: &ActionSurface, reacted: bool) -> Vec<Work> {
        drain_n(sched, surface, reacted, 64)
    }

    #[test]
    fn screen_change_drops_stale_firsts_and_searches_but_keeps_revisit() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                click("btn", Evidence::Declared, (10.0, 10.0)),
                click("btn-b", Evidence::Declared, (100.0, 10.0)),
            ],
            1,
        );
        s.plan(&sf);
        // React btn (queues a revisit), fail btn-b (grows its search),
        // leave remaining queued first/search items unsent.
        let _ = s.emit(&sf); // click first -> reacts
        s.ingest(&record(true), &sf);
        let _ = s.emit(&sf); // next first -> fails, search grows
        s.ingest(&record(false), &sf);
        let queued_before: usize = s.queued.values().map(|q| q.len()).sum();
        assert!(queued_before > 0);
        let sf2 = surface(
            vec![
                click("btn", Evidence::Declared, (10.0, 10.0)),
                click("btn-b", Evidence::Declared, (100.0, 10.0)),
            ],
            2,
        );
        s.plan(&sf2);
        for q in s.queued.values() {
            assert!(
                q.iter()
                    .all(|w| matches!(w.probe, Probe::Revisit | Probe::First)),
                "stale Search work dropped: {q:?}"
            );
        }
        assert!(
            s.queued.contains_key("click:Left|btn|"),
            "the revisit stays queued: {:?}",
            s.queued.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn only_one_bounded_search_ever_grows() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyB", Evidence::Declared)], 1);
        // Feed failing results repeatedly on successive screens: the
        // search must never re-grow.
        let mut searches = 0;
        for screen in 1..=4 {
            let sf_screen = surface(vec![key("KeyB", Evidence::Declared)], screen);
            for _ in 0..3 {
                if let Some(w) = s.emit(&sf_screen) {
                    if matches!(w.probe, Probe::Search(_)) {
                        searches += 1;
                    }
                    s.ingest(&record(false), &sf_screen);
                }
                s.plan(&sf_screen);
            }
        }
        assert!(
            searches <= usize::from(SEARCH_TRIES),
            "one bounded search per candidate, ever: {searches}"
        );
        let _ = &sf;
    }

    #[test]
    fn refill_rotation_visits_every_reacted_member() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
                key("KeyC", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        for _ in 0..3 {
            let _ = s.emit(&sf);
            s.ingest(&record(true), &sf);
        }
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..6 {
            if let Some(w) = s.emit(&sf) {
                if let Action::Keys { keys, .. } = &w.action {
                    seen.insert(keys[0].clone());
                }
            }
        }
        assert_eq!(
            seen.len(),
            3,
            "every reacted candidate is visited: {seen:?}"
        );
    }

    #[test]
    fn refill_skips_vanished_candidates_and_sweeps_the_surface() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyA", Evidence::Declared)], 1);
        s.plan(&sf);
        s.emit(&sf);
        s.ingest(&record(true), &sf);
        // A completely different screen: the only reacted candidate
        // (KeyA) is gone.
        let sf2 = surface(vec![key("KeyZ", Evidence::Blind)], 2);
        s.plan(&sf2);
        let _ = s.emit(&sf2);
        s.ingest(&record(false), &sf2);
        // Drain the plan (first + search), then refill must still
        // produce work targeting the live surface.
        for _ in 0..5 {
            let _ = s.emit(&sf2);
            s.ingest(&record(false), &sf2);
        }
        let w = s
            .emit(&sf2)
            .expect("refill never silences the bot on a live surface");
        assert_eq!(w.probe, Probe::Refill);
        match &w.action {
            Action::Keys { keys, .. } => assert_eq!(keys, &vec!["KeyZ".to_string()]),
            other => panic!("expected a sweep of the current surface, got {other:?}"),
        }
    }

    fn on_entity(mut c: Candidate, index: u32) -> Candidate {
        c.entity = Some(bevy_ecs::entity::Entity::from_raw_u32(index).expect("a valid index"));
        c
    }

    #[test]
    fn search_points_are_strictly_inside_and_distinct() {
        let mut s = Scheduler::default();
        let sf = surface(vec![click("btn", Evidence::Declared, (10.0, 10.0))], 1);
        s.plan(&sf);
        let _ = s.emit(&sf);
        s.ingest(&record(false), &sf); // the search is queued
        let fracs: Vec<Vec2> = s.queued["click:Left|btn|"]
            .iter()
            .filter(|q| matches!(q.probe, Probe::Search(_)))
            .map(|q| q.frac)
            .collect();
        assert_eq!(fracs.len(), usize::from(SEARCH_TRIES));
        for f in &fracs {
            assert!(
                f.x > 0.0 && f.x < 1.0 && f.y > 0.0 && f.y < 1.0,
                "strictly inside: {fracs:?}"
            );
        }
        for (i, a) in fracs.iter().enumerate() {
            for b in &fracs[i + 1..] {
                assert_ne!(a, b, "distinct: {fracs:?}");
            }
        }
    }

    #[test]
    fn a_tile_that_reacts_and_becomes_learned_keeps_its_key_and_stays_reacted() {
        let mut s = Scheduler::default();
        let mut tile = click("node", Evidence::Hittable, (10.0, 10.0));
        tile.archetype = Some(vec![3, 4]);
        let sf = surface(vec![tile.clone()], 1);
        s.plan(&sf);
        assert_eq!(s.emit(&sf).expect("first try").probe, Probe::First);
        s.ingest(&record(true), &sf);
        // Learned: the provider relabels the group.
        let mut learned = tile;
        learned.label = "learned".to_string();
        learned.evidence = Evidence::Learned;
        let sf2 = surface(vec![learned], 1);
        let (key1, _) = sf.keyed().next().expect("one candidate");
        let (key2, _) = sf2.keyed().next().expect("one candidate");
        assert_eq!(key1, key2);
        assert!(s.cands[&key2].reacted, "the reaction is remembered");
    }

    #[test]
    fn a_widget_that_changes_when_clicked_keeps_its_key_and_stays_reacted() {
        let mut s = Scheduler::default();
        let mut play = on_entity(click("Play", Evidence::Declared, (10.0, 10.0)), 12);
        play.archetype = Some(vec![1, 2]);
        let sf = surface(vec![play.clone()], 1);
        s.plan(&sf);
        assert_eq!(s.emit(&sf).expect("first try").probe, Probe::First);
        // The click reacts: the widget gains a component and its label
        // flips.
        let mut pause = play.clone();
        pause.label = "Pause".to_string();
        pause.archetype = Some(vec![1, 2, 7]);
        let sf2 = surface(vec![pause], 2);
        s.ingest(&record(true), &sf2);
        let (key1, _) = sf.keyed().next().expect("one candidate");
        let (key2, _) = sf2.keyed().next().expect("one candidate");
        assert_eq!(key1, key2);
        assert!(s.cands[&key2].reacted, "the reaction is remembered");
        let seen = drain_n(&mut s, &sf2, false, 4);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Revisit),
            "its revisit goes out: {seen:?}"
        );
    }

    #[test]
    fn a_search_lands_on_a_moved_sprites_new_position() {
        let mut s = Scheduler::default();
        let sprite = |x: f32| on_entity(click("sprite", Evidence::Hittable, (x, 100.0)), 8);
        let sf = surface(vec![sprite(10.0)], 1);
        s.plan(&sf);
        assert_eq!(s.emit(&sf).expect("first try").probe, Probe::First);
        s.ingest(&record(false), &sf); // the search is queued
                                       // The sprite moves 200 px before its search goes out; same
                                       // entity, same key, same screen.
        let moved = surface(vec![sprite(210.0)], 1);
        s.plan(&moved);
        let work = s.emit(&moved).expect("the search");
        assert!(matches!(work.probe, Probe::Search(_)), "{work:?}");
        let Action::Click { at, .. } = work.action else {
            panic!("a click: {work:?}");
        };
        assert!(
            (210.0..=250.0).contains(&at[0]),
            "the search aims at the sprite's new position: {at:?}"
        );
    }

    #[test]
    fn a_revisit_for_a_despawned_entity_is_dropped() {
        let mut s = Scheduler::default();
        let btn = on_entity(click("btn", Evidence::Declared, (10.0, 10.0)), 3);
        let sf = surface(vec![btn], 1);
        s.plan(&sf);
        let _ = s.emit(&sf);
        // The click despawned its button and changed the screen.
        let sf2 = surface(vec![key("KeyA", Evidence::Blind)], 2);
        s.ingest(&record(true), &sf2);
        let seen = drain_n(&mut s, &sf2, false, 8);
        assert!(
            !seen.iter().any(|w| w.probe == Probe::Revisit),
            "no revisit at a despawned entity's old position: {seen:?}"
        );
    }

    #[test]
    fn a_revisit_for_a_surviving_entity_goes_out_after_a_screen_change() {
        let mut s = Scheduler::default();
        let btn = on_entity(click("btn", Evidence::Declared, (10.0, 10.0)), 3);
        let sf = surface(vec![btn.clone()], 1);
        s.plan(&sf);
        let _ = s.emit(&sf);
        let sf2 = surface(
            vec![btn, click("new", Evidence::Declared, (300.0, 10.0))],
            2,
        );
        s.ingest(&record(true), &sf2);
        let seen = drain_n(&mut s, &sf2, false, 8);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Revisit),
            "the entity is still there: {seen:?}"
        );
    }

    #[test]
    fn memories_of_long_absent_candidates_are_capped() {
        let mut s = Scheduler::default();
        let present = click("stay", Evidence::Declared, (10.0, 10.0));
        for i in 0..(MAX_REMEMBERED as u32 + 10) {
            let popup = on_entity(click("popup", Evidence::Hittable, (500.0, 10.0)), i + 1);
            s.plan(&surface(vec![present.clone(), popup], 1));
        }
        assert!(s.cands.len() <= MAX_REMEMBERED, "{}", s.cands.len());
        assert!(s.firsts_done.len() <= MAX_REMEMBERED);
        assert!(s.cands.contains_key("click:Left|stay|"), "present kept");
    }

    #[test]
    fn a_click_reacting_across_a_screen_change_still_gets_its_revisit() {
        let mut s = Scheduler::default();
        let sf = surface(vec![click("btn", Evidence::Declared, (10.0, 10.0))], 1);
        s.plan(&sf);
        let _ = s.emit(&sf);
        // The window closes with a NEW surface (the click changed the
        // screen): btn is not on it.
        let sf2 = surface(vec![key("KeyA", Evidence::Blind)], 2);
        s.ingest(&record(true), &sf2);
        let seen = drain_n(&mut s, &sf2, false, 8);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Revisit),
            "revisit from the surface the action was emitted on: {seen:?}"
        );
    }

    #[test]
    fn a_pair_with_a_missing_partner_stays_combinable_later() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        s.emit(&sf);
        s.ingest(&record(true), &sf); // KeyA reacted (alone)
        s.emit(&sf);
        // A screen where KeyB is gone: KeyB reacted on... simulate
        // reacting a KeyB while KeyA is missing from a weird surface.
        let sf_no_partner = surface(vec![key("KeyB", Evidence::Declared)], 2);
        s.ingest(&record(true), &sf_no_partner);
        // Back with both present: KeyA+KeyB become a chord.
        let sf_both = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
            ],
            3,
        );
        let seen = drain_n(&mut s, &sf_both, false, 12);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Combine),
            "partner-less pairing is retried: {seen:?}"
        );
    }

    #[test]
    fn chord_repair_does_not_requeue_when_earlier_key_sorts_after() {
        // KeyW reacts, then KeyA; combined stores
        // sorted pairs, so the sorted lookup must find (KeyA, KeyW) on
        // every plan — at most one chord queued.
        // KeyW (declared) is tried before KeyA (code), so KeyW reacts
        // first even though it sorts after KeyA.
        let sf_order = surface(
            vec![key("KeyW", Evidence::Declared), key("KeyA", Evidence::Code)],
            1,
        );
        let mut s = Scheduler::default();
        s.plan(&sf_order);
        let first = s.emit(&sf_order).expect("first try");
        match &first.action {
            Action::Keys { keys, .. } => assert_eq!(keys, &vec!["KeyW".to_string()]),
            other => panic!("expected KeyW first, got {other:?}"),
        }
        s.ingest(&record(true), &sf_order); // KeyW reacted first
        let second = s.emit(&sf_order).expect("second first try");
        match &second.action {
            Action::Keys { keys, .. } => assert_eq!(keys, &vec!["KeyA".to_string()]),
            other => panic!("expected KeyA second, got {other:?}"),
        }
        s.ingest(&record(true), &sf_order); // KeyA reacted second
        for _ in 0..10 {
            s.plan(&sf_order);
        }
        let chords = s
            .transient
            .iter()
            .filter(|w| w.probe == Probe::Combine)
            .count();
        assert!(
            chords <= 1,
            "chord repair must not requeue the same chord: {chords} queued"
        );
    }

    #[test]
    fn a_search_dropped_on_a_screen_change_may_be_retried_later() {
        // X's first try fails and its search is
        // queued; Y changes the screen (the queued Search is dropped) —
        // the `searched` mark resets so X can be searched again (or
        // demoted after failing again).
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                click("btn-x", Evidence::Declared, (10.0, 10.0)),
                key("KeyY", Evidence::Code),
            ],
            1,
        );
        s.plan(&sf);
        let first = s.emit(&sf).expect("first try");
        assert!(
            matches!(first.action, Action::Click { .. }),
            "expected btn-x first, got {first:?}"
        );
        s.ingest(&record(false), &sf); // X failed: its search is queued
        assert!(
            s.cands.values().any(|c| c.searched),
            "X's search is queued and marked searched"
        );
        // The screen changes: plan drops X's (a click's) Search.
        let sf2 = surface(
            vec![
                click("btn-x", Evidence::Declared, (10.0, 10.0)),
                key("KeyY", Evidence::Code),
            ],
            2,
        );
        s.plan(&sf2);
        assert!(
            !s.cands.values().any(|c| c.searched),
            "a dropped Search resets the searched mark"
        );
        // Searching X again on screen 2: first try fails, then the
        // search re-grows one item.
        let seen = drain_n(&mut s, &sf2, false, 12);
        assert!(
            seen.iter().any(|w| matches!(w.probe, Probe::Search(_))
                && matches!(&w.action, Action::Click { .. })),
            "X is searched again after the drop: {seen:?}"
        );
    }

    #[test]
    fn untried_on_counts_fresh_firsts_on_a_new_screen_and_decrements() {
        let mut s = Scheduler::default();
        let btn = click("btn", Evidence::Declared, (10.0, 10.0));
        let sf = surface(vec![btn.clone()], 1);
        s.plan(&sf);
        assert_eq!(s.untried_on(&sf), 1);
        let _ = s.emit(&sf).expect("first try");
        assert_eq!(s.untried_on(&sf), 0, "emitted first is no longer untried");
        s.ingest(&record(true), &sf);
        // New screen with only the spatially-reused candidate: it gets a
        // fresh first pass, so it is untried again before emission.
        let sf2 = surface(vec![btn], 2);
        s.plan(&sf2);
        assert!(
            s.untried_on(&sf2) > 0,
            "fresh first on new screen is untried"
        );
        assert_eq!(s.untried_on(&sf2), 1);
        // A queued revisit (owed to the previous reaction) may go out
        // first; the fresh first try still drains next.
        let mut saw_first = false;
        for _ in 0..4 {
            let work = s.emit(&sf2).expect("work continues");
            if work.probe == Probe::First {
                saw_first = true;
                s.ingest(&record(false), &sf2);
                break;
            }
            s.ingest(&record(false), &sf2);
        }
        assert!(saw_first, "the fresh first try on the new screen goes out");
        assert_eq!(
            s.untried_on(&sf2),
            0,
            "count decrements after this screen's emission"
        );
    }

    #[test]
    fn first_pass_tries_every_candidate_once() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyB", Evidence::Declared),
                key("KeyZ", Evidence::Blind),
            ],
            1,
        );
        s.plan(&sf);
        let work: Vec<Work> = (0..2)
            .map(|_| s.emit(&sf).expect("first pass has two items"))
            .collect();
        assert_eq!(work.len(), 2, "every candidate gets exactly one try");
        assert!(work.iter().all(|w| w.probe == Probe::First));
        // Consumed: a re-plan of the same screen emits no new firsts
        // (only the idle-fill fallback remains).
        s.plan(&sf);
        let more = s.emit(&sf).expect("fill continues");
        assert_eq!(more.probe, Probe::Refill, "first pass is spent");
    }

    #[test]
    fn a_queued_first_whose_candidate_vanished_is_not_emitted() {
        let mut s = Scheduler::default();
        let a = click("A", Evidence::Declared, (10.0, 10.0));
        let b = click("B", Evidence::Code, (100.0, 10.0));
        let both = surface(vec![a.clone(), b.clone()], 1);
        s.plan(&both);
        // Same screen, but A is gone before its first try is emitted.
        let only_b = surface(vec![b.clone()], 1);
        let work = s.emit(&only_b).expect("B's first try");
        assert_eq!(work.probe, Probe::First);
        let Action::Click { at, .. } = work.action else {
            panic!("a click");
        };
        assert!(at[0] >= 100.0, "B's position, not A's stale one: {at:?}");
        assert!(
            !s.queued.contains_key("click:Left|A|"),
            "A's stale first try is dropped: {:?}",
            s.queued
        );
        s.ingest(&record(false), &only_b);
        // A is back: not stranded, it still gets its first try.
        s.plan(&both);
        let work = s.emit(&both).expect("A's first try");
        assert_eq!(work.probe, Probe::First);
        let Action::Click { at, .. } = work.action else {
            panic!("a click");
        };
        assert!(at[0] < 100.0, "A's first try: {at:?}");
    }

    #[test]
    fn a_queued_first_for_a_despawned_entity_copy_is_not_emitted() {
        // Three identical entity-backed buttons; the middle one
        // despawns before its first try. The screen key is a set, so
        // the screen does not change: emission must drop its work.
        let mut s = Scheduler::default();
        let button = |i: u32| {
            on_entity(
                click("button", Evidence::Declared, (100.0 * i as f32, 10.0)),
                i,
            )
        };
        let three = surface(vec![button(1), button(2), button(3)], 1);
        s.plan(&three);
        assert_eq!(s.emit(&three).expect("first copy").probe, Probe::First);
        s.ingest(&record(true), &three);
        let two = surface(vec![button(1), button(3)], 1);
        s.plan(&two);
        let mut firsts = Vec::new();
        for _ in 0..6 {
            let work = s.emit(&two).expect("work continues");
            if work.probe == Probe::First {
                let Action::Click { at, .. } = work.action else {
                    panic!("a click");
                };
                firsts.push(at[0]);
            }
            s.ingest(&record(false), &two);
        }
        assert_eq!(
            firsts.len(),
            1,
            "only the third copy's first try: {firsts:?}"
        );
        assert!(firsts[0] >= 300.0, "not at the despawned copy: {firsts:?}");
    }

    #[test]
    fn a_search_dropped_for_a_vanished_candidate_may_run_later() {
        let mut s = Scheduler::default();
        let a = click("A", Evidence::Declared, (10.0, 10.0));
        let k = key("KeyK", Evidence::Code);
        let both = surface(vec![a.clone(), k.clone()], 1);
        s.plan(&both);
        // A's first try fails: its search is queued.
        assert_eq!(s.emit(&both).expect("A first").probe, Probe::First);
        s.ingest(&record(false), &both);
        assert!(s.cands["click:Left|A|"].searched);
        assert_eq!(s.emit(&both).expect("KeyK first").probe, Probe::First);
        s.ingest(&record(true), &both);
        // A vanishes on the same screen: its search is dropped, not
        // emitted at A's old position, and A stays searchable.
        let only_k = surface(vec![k.clone()], 1);
        s.plan(&only_k);
        let work = s.emit(&only_k).expect("the refill continues");
        assert_eq!(work.probe, Probe::Refill, "no stale search: {work:?}");
        assert!(!s.queued.contains_key("click:Left|A|"));
        assert!(!s.cands["click:Left|A|"].searched, "A may search again");
        assert!(!s.cands["click:Left|A|"].cold);
    }

    #[test]
    fn ties_within_a_tier_follow_the_surface_order() {
        // The code tier arrives most-referenced first: Space before
        // KeyA, even though "KeyA" sorts before "Space".
        let mut s = Scheduler::default();
        let sf = surface(
            vec![key("Space", Evidence::Code), key("KeyA", Evidence::Code)],
            1,
        );
        let keys: Vec<String> = drain_n(&mut s, &sf, false, 2)
            .iter()
            .filter_map(|w| match &w.action {
                Action::Keys { keys, .. } => keys.first().cloned(),
                _ => None,
            })
            .collect();
        assert_eq!(keys, vec!["Space", "KeyA"], "surface order wins ties");
    }

    #[test]
    fn stronger_evidence_goes_first() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("BlindKey", Evidence::Blind),
                key("CodeKey", Evidence::Code),
                key("DeclaredKey", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        let keys: Vec<String> = drain_n(&mut s, &sf, false, 3)
            .iter()
            .filter_map(|w| match &w.action {
                Action::Keys { keys, .. } => keys.first().cloned(),
                _ => None,
            })
            .collect();
        assert_eq!(
            keys,
            vec!["DeclaredKey", "CodeKey", "BlindKey"],
            "declared beats code beats blind"
        );
    }

    #[test]
    fn non_reacting_candidates_get_a_bounded_search_then_go_cold() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyB", Evidence::Declared)], 1);
        let work = drain(&mut s, &sf, false);
        // The plan: 1 first try + the bounded search. A KEY earns
        // exactly one search item (the long hold); clicks earn
        // SEARCH_TRIES. Everything after the plan is the idle-fill
        // fallback, which never stops.
        let planned: Vec<&Work> = work
            .iter()
            .filter(|w| matches!(w.probe, Probe::First | Probe::Search(_)))
            .collect();
        assert_eq!(planned.len(), 2, "first try plus one long-hold search");
        assert_eq!(
            work.iter()
                .filter(|w| matches!(w.probe, Probe::Search(_)))
                .count(),
            1,
            "one bounded search only (a key: one long hold)"
        );
        assert!(
            work.iter().any(|w| w.probe == Probe::Refill),
            "once the plan is drained the fallback keeps input flowing"
        );
        // Cold: on a new screen it plans again (every screen gets its
        // own first pass) but emits after the blind tier.
        let sf2 = surface(
            vec![
                key("KeyB", Evidence::Declared),
                key("FreshKey", Evidence::Blind),
            ],
            2,
        );
        s.plan(&sf2);
        let keys: Vec<String> = drain_n(&mut s, &sf2, false, 2)
            .iter()
            .filter_map(|w| match &w.action {
                Action::Keys { keys, .. } => keys.first().cloned(),
                _ => None,
            })
            .collect();
        assert_eq!(
            keys.first(),
            Some(&"FreshKey".to_string()),
            "the cold declared key sits below the blind tier: {keys:?}"
        );
    }

    #[test]
    fn reacted_clicks_get_a_fresh_first_on_new_screens() {
        let mut s = Scheduler::default();
        let btn = click("btn", Evidence::Declared, (10.0, 10.0));
        let sf = surface(vec![btn.clone()], 1);
        s.plan(&sf);
        let first = s.emit(&sf).expect("first try");
        s.ingest(&record(true), &sf);
        assert_eq!(first.probe, Probe::First);
        // A new screen: the reacted click gets a fresh first try (the
        // widget may well react on the next screen too).
        let sf2 = surface(vec![btn], 2);
        let seen = drain_n(&mut s, &sf2, false, 4);
        assert!(
            seen.iter().any(|w| w.probe == Probe::First),
            "a reacted click is tried again on the next screen: {seen:?}"
        );
    }

    fn pad_button(name: &str, evidence: Evidence) -> Candidate {
        Candidate {
            gesture: Gesture::PadButton(name.to_string()),
            evidence,
            label: format!("pad_button:{name}"),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        }
    }

    fn pad_axis(name: &str, evidence: Evidence) -> Candidate {
        pad_axis_signed(name, 1.0, evidence)
    }

    fn pad_axis_signed(name: &str, value: f32, evidence: Evidence) -> Candidate {
        let suffix = if value < 0.0 { "-" } else { "+" };
        Candidate {
            gesture: Gesture::PadAxis {
                axis: name.to_string(),
                value,
            },
            evidence,
            label: format!("pad_axis:{name}{suffix}"),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        }
    }

    #[test]
    fn pad_candidate_is_non_spatial_with_long_hold_search_and_no_chord() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                pad_button("south", Evidence::Declared),
                key("KeyA", Evidence::Declared),
                pad_axis("left_stick_x", Evidence::Code),
            ],
            1,
        );
        let seen = drain_n(&mut s, &sf, false, 12);
        assert!(
            !seen.iter().any(|w| w.probe == Probe::Combine),
            "pads never combine into chords: {seen:?}"
        );
        assert!(
            seen.iter().any(|w| w.action
                == Action::PadAxis {
                    axis: "left_stick_x".into(),
                    value: 1.0,
                    hold: LONG_HOLD,
                }),
            // (the sign-flip search follows naturally from the
            // negative candidate's own long hold).
            "a pad axis gets a long-hold search: {seen:?}"
        );
        assert!(
            seen.iter().any(|w| w.action
                == Action::PadButton {
                    button: "south".into(),
                    hold: LONG_HOLD,
                }),
            "a pad button gets a long-hold search: {seen:?}"
        );
        let key = "pad_button:south|pad_button:south|";
        assert!(!s.cands[key].spatial, "pads keep progress across screens");
    }

    #[test]
    fn pad_candidates_are_prioritized_when_non_pad_candidates_never_react() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Code),
                pad_button("south", Evidence::Code),
            ],
            1,
        );
        s.plan(&sf);
        // First pass in evidence order: non-pad first (KeyA, KeyB); then
        // the standalone PadConnect action (its own reaction window),
        // then the first pad candidate. All fail.
        let mut keys = Vec::new();
        for _ in 0..2 {
            let w = s.emit(&sf).expect("first pass");
            keys.push(w.action.clone());
            s.ingest(&record(false), &sf);
        }
        assert_eq!(
            keys[0],
            Action::Keys {
                keys: vec!["KeyA".into()],
                hold: 1
            }
        );
        assert_eq!(
            keys[1],
            Action::Keys {
                keys: vec!["KeyB".into()],
                hold: 1
            }
        );
        let connect = s.emit(&sf).expect("connect before first pad");
        assert_eq!(connect.action, Action::PadConnect);
        assert_eq!(connect.probe, Probe::Connect);
        s.ingest(&record(false), &sf);
        let pad = s.emit(&sf).expect("first pad");
        assert!(matches!(pad.action, Action::PadButton { .. }));
        s.ingest(&record(false), &sf);
        // All non-pad candidates on this screen had their first try and
        // none ever reacted: on the next plan the code-tier pad is
        // promoted to the top tier.
        s.plan(&sf);
        assert_eq!(
            s.ranks["pad_button:south|pad_button:south|"].0, 0,
            "pad promoted to the top tier: {:?}",
            s.ranks
        );
    }

    #[test]
    fn key_and_pad_never_combine() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                pad_button("south", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        s.emit(&sf).expect("key first");
        s.ingest(&record(true), &sf);
        // The pad's standalone connect precedes the pad candidate.
        assert_eq!(s.emit(&sf).expect("connect").action, Action::PadConnect);
        s.ingest(&record(false), &sf);
        s.emit(&sf).expect("pad second");
        s.ingest(&record(true), &sf);
        assert!(
            s.transient.is_empty(),
            "no chord between key and pad: {:?}",
            s.transient
        );
    }

    #[test]
    fn pad_urgency_waits_for_all_non_pad_first_tries_to_be_emitted() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Code),
                pad_button("south", Evidence::Code),
            ],
            1,
        );
        s.plan(&sf);
        // KeyA emits and ingests without reaction. KeyB is still untried.
        let first = s.emit(&sf).expect("KeyA");
        assert_eq!(
            first.action,
            Action::Keys {
                keys: vec!["KeyA".into()],
                hold: 1
            }
        );
        s.ingest(&record(false), &sf);
        // Re-planning before KeyB is emitted must not promote the pad
        // ahead of KeyB: firsts_done holds planned items, firsts_tried
        // holds actually emitted ones.
        s.plan(&sf);
        assert_ne!(
            s.ranks["pad_button:south|pad_button:south|"].0, 0,
            "pad must not be promoted while KeyB is untried: {:?}",
            s.ranks
        );
        let second = s.emit(&sf).expect("KeyB");
        assert_eq!(
            second.action,
            Action::Keys {
                keys: vec!["KeyB".into()],
                hold: 1
            }
        );
        s.ingest(&record(false), &sf);
        s.plan(&sf);
        assert_eq!(
            s.ranks["pad_button:south|pad_button:south|"].0, 0,
            "after every non-pad first try, the pad is promoted"
        );
    }

    #[test]
    fn a_connect_reaction_is_not_credited_to_the_first_pad_candidate() {
        let mut s = Scheduler::default();
        let sf = surface(vec![pad_button("south", Evidence::Declared)], 1);
        s.plan(&sf);
        let connect = s.emit(&sf).expect("connect");
        assert_eq!(connect.probe, Probe::Connect);
        // A game that reacts to connection: the connect's standalone
        // window reacts, but the pad candidate's own first try is not
        // marked reacted and still emits its own action.
        s.ingest(&record(true), &sf);
        let pad_key = "pad_button:south|pad_button:south|";
        assert!(
            !s.cands[pad_key].reacted,
            "the connect reaction belongs to no candidate"
        );
        let first = s.emit(&sf).expect("first pad candidate after connect");
        assert!(matches!(first.action, Action::PadButton { .. }));
        assert_eq!(first.probe, Probe::First);
        s.ingest(&record(false), &sf);
        assert!(!s.cands[pad_key].reacted);
    }

    #[test]
    fn pad_axis_negative_candidate_is_explored() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                pad_axis_signed("left_stick_x", 1.0, Evidence::Declared),
                pad_axis_signed("left_stick_x", -1.0, Evidence::Declared),
            ],
            1,
        );
        let seen = drain_n(&mut s, &sf, false, 10);
        assert!(
            seen.iter().any(|w| w.action
                == Action::PadAxis {
                    axis: "left_stick_x".into(),
                    value: 1.0,
                    hold: 1,
                }),
            "positive axis tried: {seen:?}"
        );
        assert!(
            seen.iter().any(|w| w.action
                == Action::PadAxis {
                    axis: "left_stick_x".into(),
                    value: -1.0,
                    hold: 1,
                }),
            "negative axis tried: {seen:?}"
        );
    }

    fn chord(members: &[&str], evidence: Evidence) -> Candidate {
        Candidate {
            gesture: Gesture::Keys(members.iter().map(|m| m.to_string()).collect()),
            evidence,
            label: format!("keys:{}", members.join("+")),
            archetype: None,
            entity: None,
            regions: Vec::new(),
        }
    }

    #[test]
    fn a_declared_chord_is_emitted_as_one_keys_action() {
        let mut s = Scheduler::default();
        let sf = surface(vec![chord(&["ControlLeft", "KeyS"], Evidence::Declared)], 1);
        s.plan(&sf);
        let work = s.emit(&sf).expect("the chord's first try");
        assert_eq!(work.probe, Probe::First);
        assert_eq!(
            work.action,
            Action::Keys {
                keys: vec!["ControlLeft".into(), "KeyS".into()],
                hold: 1,
            }
        );
        assert!(
            !s.cands["keys:ControlLeft+KeyS|keys:ControlLeft+KeyS|"].spatial,
            "a chord keeps its progress across screens like a key"
        );
    }

    #[test]
    fn a_failed_chord_gets_exactly_one_long_hold_search() {
        let mut s = Scheduler::default();
        let sf = surface(vec![chord(&["ControlLeft", "KeyS"], Evidence::Declared)], 1);
        let seen = drain_n(&mut s, &sf, false, 8);
        let searches: Vec<&Work> = seen
            .iter()
            .filter(|w| matches!(w.probe, Probe::Search(_)))
            .collect();
        assert_eq!(searches.len(), 1, "{seen:?}");
        assert_eq!(
            searches[0].action,
            Action::Keys {
                keys: vec!["ControlLeft".into(), "KeyS".into()],
                hold: LONG_HOLD,
            }
        );
        assert!(
            !seen.iter().any(|w| w.probe == Probe::Combine),
            "a declared chord is never combined: {seen:?}"
        );
        assert!(s.cands["keys:ControlLeft+KeyS|keys:ControlLeft+KeyS|"].cold);
    }

    #[test]
    fn a_keys_first_try_is_not_repeated_after_a_screen_change() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyA", Evidence::Declared)], 1);
        s.plan(&sf);
        assert_eq!(s.emit(&sf).expect("first try").probe, Probe::First);
        s.ingest(&record(true), &sf);
        // HUD churn: a new screen key, the same key pool.
        let sf2 = surface(vec![key("KeyA", Evidence::Declared)], 2);
        let seen = drain_n(&mut s, &sf2, false, 4);
        assert!(
            !seen.iter().any(|w| w.probe == Probe::First),
            "keys do not depend on the screen: {seen:?}"
        );
    }

    #[test]
    fn a_keys_queued_search_survives_a_screen_change() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyA", Evidence::Declared)], 1);
        s.plan(&sf);
        assert_eq!(s.emit(&sf).expect("first try").probe, Probe::First);
        s.ingest(&record(false), &sf);
        // The long-hold search is queued; the screen changes before it
        // is emitted.
        let sf2 = surface(vec![key("KeyA", Evidence::Declared)], 2);
        s.plan(&sf2);
        let work = s.emit(&sf2).expect("the search");
        assert_eq!(work.probe, Probe::Search(0), "{work:?}");
        assert!(
            matches!(work.action, Action::Keys { hold, .. } if hold == LONG_HOLD),
            "{work:?}"
        );
        // Its failure demotes the key: the search finished.
        s.ingest(&record(false), &sf2);
        assert!(s.cands["key:KeyA|key:KeyA|"].cold);
    }

    #[test]
    fn revisits_and_chords_survive_the_screen_change_they_caused() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                click("btn", Evidence::Declared, (10.0, 10.0)),
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        // First reaction (the click): queues a revisit.
        s.emit(&sf).expect("a first try");
        s.ingest(&record(true), &sf);
        // Second reaction (KeyA): queues a revisit and, paired with the
        // earlier reacted click, NO chord (mixed pairs have no compound
        // action).
        s.emit(&sf).expect("a first try");
        s.ingest(&record(true), &sf);
        // New screen: the revisit work queued for btn survives, plan
        // keeps it and adds fresh firsts.
        let sf2 = surface(
            vec![
                click("btn", Evidence::Declared, (10.0, 10.0)),
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
            ],
            2,
        );
        let seen = drain_n(&mut s, &sf2, false, 12);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Revisit),
            "revisit survives the screen change: {seen:?}"
        );
        assert!(
            seen.iter().any(|w| w.probe == Probe::First),
            "the click gets a fresh first on the new screen: {seen:?}"
        );
    }

    #[test]
    fn a_cold_candidate_never_gets_a_second_search() {
        let mut s = Scheduler::default();
        let sf = surface(vec![click("btn", Evidence::Declared, (10.0, 10.0))], 1);
        let work = drain(&mut s, &sf, false);
        assert_eq!(
            work.iter()
                .filter(|w| matches!(w.probe, Probe::Search(_)))
                .count(),
            usize::from(SEARCH_TRIES),
            "one bounded search on screen 1"
        );
        // Back to the same screen key: a single first try, no new search.
        let sf_back = surface(vec![click("btn", Evidence::Declared, (10.0, 10.0))], 2);
        let work_back = drain_n(&mut s, &sf_back, false, 16);
        let searches = work_back
            .iter()
            .filter(|w| matches!(w.probe, Probe::Search(_)))
            .count();
        assert_eq!(searches, 0, "no search grows for a cold candidate");
        assert!(
            work_back.iter().any(|w| w.probe == Probe::First),
            "a single first try on the new screen is still planned"
        );
    }

    #[test]
    fn drained_plan_keeps_emitting_via_refill() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyB", Evidence::Declared)], 1);
        drain(&mut s, &sf, false);
        // The plan is spent; emit still yields work (bounded).
        let mut refills = 0;
        for _ in 0..8 {
            let w = s
                .emit(&sf)
                .expect("refill never gives up on a nonempty surface");
            if w.probe == Probe::Refill {
                refills += 1;
            }
        }
        assert!(refills > 0, "the fallback fills the idle budget");
    }

    #[test]
    fn reacting_keys_combine_into_a_chord() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                key("KeyA", Evidence::Declared),
                key("KeyB", Evidence::Declared),
            ],
            1,
        );
        s.plan(&sf);
        let seen = drain_n(&mut s, &sf, true, 16);
        let combines: Vec<&Work> = seen.iter().filter(|w| w.probe == Probe::Combine).collect();
        assert_eq!(combines.len(), 1, "one chord for two keys");
        match &combines[0].action {
            Action::Keys { keys, .. } => {
                assert_eq!(keys, &vec!["KeyA".to_string(), "KeyB".to_string()])
            }
            other => panic!("expected a chord, got {other:?}"),
        }
    }

    #[test]
    fn clicking_candidates_get_revisits_and_no_sequences() {
        let mut s = Scheduler::default();
        let sf = surface(
            vec![
                click("btn-a", Evidence::Declared, (10.0, 10.0)),
                click("btn-b", Evidence::Declared, (100.0, 10.0)),
            ],
            1,
        );
        s.plan(&sf);
        let seen = drain_n(&mut s, &sf, true, 16);
        assert!(
            seen.iter().any(|w| w.probe == Probe::Revisit),
            "a reacting spatial candidate earns a revisit"
        );
        let combines = seen.iter().filter(|w| w.probe == Probe::Combine).count();
        assert_eq!(
            combines, 0,
            "click sequences are not supported yet (no compound action)"
        );
    }

    #[test]
    fn search_variants_vary_the_point_hold_and_count() {
        let mut s = Scheduler::default();
        let sf = surface(vec![click("btn", Evidence::Hittable, (0.0, 0.0))], 1);
        let work = drain(&mut s, &sf, false);
        let searches: Vec<&Work> = work
            .iter()
            .filter(|w| matches!(w.probe, Probe::Search(_)))
            .collect();
        assert_eq!(searches.len(), usize::from(SEARCH_TRIES));
        assert!(
            searches
                .iter()
                .any(|w| matches!(&w.action, Action::Click { count, .. } if *count == 2)),
            "one search variant is a double click"
        );
        let points: Vec<[f32; 2]> = searches
            .iter()
            .filter_map(|w| match &w.action {
                Action::Click { at, .. } => Some(*at),
                _ => None,
            })
            .collect();
        let mut distinct = points.clone();
        distinct.dedup();
        assert_eq!(points.len(), distinct.len(), "search points spread");
    }

    #[test]
    fn key_search_holds_longer_but_has_no_double_press() {
        let mut s = Scheduler::default();
        let sf = surface(vec![key("KeyE", Evidence::Code)], 1);
        let work = drain(&mut s, &sf, false);
        let searches: Vec<&Work> = work
            .iter()
            .filter(|w| matches!(w.probe, Probe::Search(_)))
            .collect();
        // A KEY earns exactly ONE search item, the long
        // hold — repeating `base` (a 1-frame press that just failed)
        // twice more was waste.
        assert_eq!(
            searches.len(),
            1,
            "a failed key yields exactly one Search item: {searches:?}"
        );
        let holds: Vec<u32> = searches
            .iter()
            .filter_map(|w| match &w.action {
                Action::Keys { hold, .. } => Some(*hold),
                _ => None,
            })
            .collect();
        assert_eq!(
            holds,
            vec![LONG_HOLD],
            "the one key search variant is the long hold"
        );
    }

    #[test]
    fn a_failing_search_record_does_not_demote_while_tries_remain() {
        // Cold must be set only once no Search work is
        // left — the half-button pattern: Search(0) misses, Search(1)
        // hits.
        let mut s = Scheduler::default();
        let sf = surface(vec![click("btn", Evidence::Declared, (10.0, 10.0))], 1);
        s.plan(&sf);
        let _ = s.emit(&sf);
        s.ingest(&record(false), &sf); // first try failed -> 3 searches queued
        let _ = s.emit(&sf);
        s.ingest(&record(false), &sf); // Search(0) missed
        assert!(
            !s.cands.values().any(|c| c.cold),
            "Search(1)/(2) are still queued: not cold yet"
        );
        let _ = s.emit(&sf);
        s.ingest(&record(true), &sf); // Search(1) hit!
        let state = s.cands.values().next().expect("candidate state");
        assert!(state.reacted, "Search(1) reacted");
        assert!(!state.cold, "a reaction clears/prevents the demotion");
    }
}
