# Report

`bevy_playtest::state::PlaytestReport` — written as JSON to
`BEVY_PLAYTEST_REPORT` (default: `<scenario>.report.json`).

- `status`: `Pass | Fail | Crash`
- `violations`: `[{ rule, target, first_frame, last_frame, count, detail,
  last_detail }]` — generally aggregated by `(rule, target)`; `target`
  semantics vary by rule: the invariant's `name` for scenario bounds
  checks, the entity id for the global bounds oracle, the literal `"world"`
  for `frozen_world`, and the Bevy system name for the gating
  `system_error` rule (a `BevyError` with `ErrorContext::System` recorded
  by the wrapped error handler; the original game handler still executes
  unchanged). Sink-backed rules (`log_error`, `log_warn`, `panic`,
  `system_error`) group by `(rule, target, digit-normalized message)`, so
  one target may carry multiple entries (for `system_error`, distinct
  error templates from the same system become separate findings, each
  aggregating its own frames/count). Informational entries ride the same list: a
  WARN-ONLY rule (`occupancy_cap` today — see the proposal §1/§8
  ship-gate honesty) renders its findings as ordinary entries here
  on a status `"Pass"` report; there is no separate
  informational section, and `_meta.unpromoted_rule` plus the
  detail's warn-only sentence mark the posture. The
  `unconsumed_messages` audit (always-on, informational) rides the
  same list: one entry per game-owned `Message` channel the game
  WRITES (a system holds the access write bit on the
  `Messages<T>` wrapper) but nothing READS (no system holds
  read-without-write on it — `MessageWriter<T>`'s own implied
  read never acquits), `target` the message type path; when a
  blindness is present (a non-engine observer — engine observers
  like `TransformPlugin`'s parent-validator are exempt by system
  name; a non-driver exclusive system; a read-all system; an
  uninitialized non-driver schedule; masked names in the build)
  the per-channel entries are WITHHELD behind exactly one
  `unconsumed_messages_blind` memo entry (`target`
  `message_channels`) whose `detail` names the blindness and the
  candidate channels — a disclosed gap, never a silent one, and
  never a verdict: both rules are informational, they never
  gate. The `cursor_teleport` disclosure (a scripted click in the legacy
  x/y teleport form synthesized a frame delta; see the scenario
  schema's scripted-input notes) rides it too — informational,
  never gating, one entry per jump. Notes ride it
  too: `derived_transform_consistency`'s `hierarchy_absent`
  (truly flat world) and `unjudgeable_parent` (hierarchy in
  scope, parent never readable — full or partial blindness,
  disclosed) are informational `(rule, target)` entries on a
  passing report. Two consistency oracles also start
  informational (they never gate by default, are never escalated by
  `strict_warnings`, and are excluded from benchmark recall/false
  alarms): `resource_world_mismatch` is always-on and observes
  generic game-only resource changes (reflected canonical hashes or
  ECS change ticks for plain unreflected resources) and component-kind
  lifecycle deltas (ECS archetype counts); it learns
  resource→lifecycle and lifecycle→resource associations independently
  (>=4 events and >=90% coincidence within ±1 frame per direction) and
  reports drift only in established directions with `target`
  `"<resource> <-> <component>"`. `radio_group_selection` is
  **`takeover`-only** (no-op in in-process-only builds without the
  bevy_ui/bevy_ui_widgets linkage); it reports a
  `RadioGroup`/sibling radio group with more than one `Checked`
  `RadioButton` after the frame settles, `target` `"radio_group"`.
  `order_fragility` (opt-in) is also informational initially: one finding
  per diverging shuffle seed, target `seed:<n>`, detail naming the first
  differing state-digest frame and canonical-vs-shuffled hashes. It compares
  single-threaded, seeded-bot, simulated-time runs, but game-owned randomness
  and direct wall-clock/SystemTime reads are not universally intercepted; a
  same-order canonical control pass is the false-accusation guard. If that
  control itself diverges, `order_fragility_inconclusive` (target `run`) is
  disclosed and per-seed findings are withheld. Promotion requires validation
  on clean fixtures and planted bugs.
  Both require benchmark validation on clean fixtures and planted bugs
  before any promotion to gating.
  `replay_divergence` is the two-pass determinism verdict (GATING:
  `verify_replay: true` compares per-frame fingerprints and the opt-in
  state-digest series; see `replay_verified` below). The settle prelude
  (`settle_assets: true`, issue #299) adds two GATING rules of its own:
  `settle_deadline` (the game never marked `PlaytestSettleReady` ready
  within `settle_deadline_s`; the deadline is a cooperative wall-clock
  guard checked between settle updates) and `settle_failed` (the game
  itself called `PlaytestSettleReady::fail(reason)`). Both end the run
  before recorded frame 0; the outcome also lands in the report's
  `settle` block. Settle-era `quiet` never gates.
- `finding_summary`: top-level skim-guard block (absent on crash
  stubs and pre-field reports; additive). `gating` /
  `warn_only` split the `violations` rows by verdict class under
  the SAME escalation context the verdict used:
  `strict_warnings` escalates `log_warn` /
  `progress_surface_empty` / `stalled_progress_advisory` to gating and
  `liveness.progress.require_surface` escalates
  `progress_surface_empty`; an undeclared scenario without
  `strict_warnings` reports an empty progress surface as
  `stalled_progress_advisory` rather than `progress_surface_empty` —
  the summary can never disagree with
  the status line. `warn_only` covers informational notes and
  warn-only rules' findings (`occupancy_cap` today), plus
  `log_warn`/`progress_surface_empty`/`stalled_progress_advisory` on
  runs that did not
  escalate them. `near_misses` rows
  carry the pass-side near-miss story for passing episode-tier
  invariants that discarded at least one sub-soak episode:
  `invariant`, `rule`, `discarded_subsoak_episodes`, the worst
  discarded episode's `worst_span` / `worst_span_frame` against
  its authored `soak` (`window_s`, same driver units), and
  `span_vs_soak` — how close this pass came to failing (instant-form
  `forbidden_region` and `entity_containment` invariants never appear
  here: window_s omitted means every closed episode fired, so a
  passing run discarded nothing — the same holds for instant-form
  `tracks`). Worst
  first, capped at 8 rows; the per-invariant detail stays in
  `held_invariants`. Guidance: pair any soak-family finding on a
  failing run with the passing side's `discarded_subsoak_episodes`
  check — episodes that ALMOST soaked are the calibration signal,
  never noise
- `metrics`: `{ input_count, frame_count, worst_frame_ms, crash_detected }`
- `escalation_context`: `{ strict_warnings, require_surface }` (additive;
  absent on pre-field reports, parsing as non-escalated — those runs'
  verdicts were computed without escalation). The flags the child's
  verdict actually used, stamped at the finding-summary choke point:
  downstream consumers (e.g. golden-verdict expectations) classify
  entries under EXACTLY the context the child's verdict used, never
  a drifted approximation
- `scenario_name`: the scenario's `name` as the run loaded it, after
  parameter substitution (absent for an unnamed scenario). It is the
  scenario key of the issue fingerprints; the seed sweep reads it to
  key findings exactly as the child would
- `schema_version`, `frame_count`, `tps`, `simulated_duration_s`,
  `wall_time_s` (the recorded run's wall-clock time; on a
  `settle_assets: true` scenario it measures RECORDED-run time only —
  the settle prelude is excluded, so a settle timeout may consume up to
  the authored deadline without appearing in `wall_time_s`), `error`
- `effective_seeds` (battery runs only, omitted when empty): the
  effective bot seed(s) after precedence (`seed_override` >
  external `bot_overrides.seed` > scenario/builtin seed), matching the
  summary verdict line and failure-message summary
- `battery_report_path` (battery runs only, omitted when summary output
  is opted out or the stable report write failed): the exact
  `target/bevy_playtest/run-<pid>-<nanos>-<seq>/report.json` path this
  run wrote; the summary in the same directory points at it
- `action_log`: `[{ frame, source, action, details }]` — audited bot
  inputs; `details` on a `key_press` entry names the canonical key the
  draw resolved to (the `action` value indexes the draw-time unheld-
  candidate list, which the report does not contain)
- `input_trace`: `[{ frame, kind, code, status, detail? }]` — the
  input-delivery trace (B1): one entry per injected PRESS (keys and
  mouse buttons), checked against the engine channel
  (`ButtonInput<KeyCode>` / `ButtonInput<MouseButton>`) the frame AFTER
  injection. `kind` is `key` or `mouse_button`; `code` is the
  `KeyCode` debug spelling (`KeyW`, `Space`) or the canonical
  lowercase mouse name (`left`); `status` is one of
  - `delivered` — `just_pressed` observed at the check frame; the
    press reached ButtonInput-reading game code
  - `undelivered` — no fresh-press state the frame after: the press
    went blind between the harness and the game (missing or doubled
    `InputPlugin`, or game code clearing the channel mid-frame).
    `detail` names the shape: a surviving `pressed` bit means a
    wipe-between-translation-and-check; a fully cold channel means
    the press never translated. Aggregated as one INFORMATIONAL
    `input_undelivered` violation per undelivered `code` — it never
    gates (a game reading only raw messages legitimately ignores the
    channel; the trace reports the channel fact, not game intent)
  - `unresolved` — the run ended before the check frame elapsed
    (last-frame presses); delivery unknown, honestly
  Scope: the trace resolves against the engine channel the harness
  seeds, never against game message readers. A game whose reader is
  disabled by its own logic (a console swallowing a frame's clicks)
  still shows `delivered` on the channel — per-reader attribution is
  deliberately not built
- **Breaking schema history**: the legacy `choices` field (and its
  `ChoiceStream`/`Choice`/`ChoiceKind`/`Continuation` types) has been
  removed. Scripted runs are authored timelines and explorer runs are
  deterministic schedulers, with no random draw stream to record; the
  bot's record is `action_log`, which the failure minimizer encodes (see
  the [minimizer reference](minimize.md#input-encoding-recovery-from-the-recording)).
  New reports omit `choices`; older reports carrying it still
  deserialize (unknown fields are ignored).
- `state_digest`: `[{ frame, hash }]` — per-frame broadened state digests,
  present only when the scenario sets `record_digest: true`; omitted
  (empty) otherwise
- `progress_samples`: `[{ frame, surface_hash, churn, channels }]` —
  the progress-oracle evidence series (frame-indexed, deterministic;
  `surface_hash` is the canonical hash of the whole observable
  surface, `churn` says the frame loop was alive, `channels` counts the
  channels in scope). Non-empty whenever
  `liveness.progress.mode` is not `"off"`.
- `held_invariants` (absent when no invariant passed):
  the pass-side evidence trace — one compact object per PASSING
  `resource_check` / `stagnant_resource` / `component_check` /
  `nodes_in_bounds` / `pairwise_separation` /
  `derived_transform_consistency` / `spawn_safety` / `forbidden_region` /
  `entity_containment` / `entity_stagnation` / `occupancy_cap` /
  `growing_since` / `response` / `stays` / `declared_reset` / `tracks` /
  `action_effect` / `dangling_entity_ref`
  invariant,
  the mirror of the
  violations list for invariants that held. A passing run previously
  carried zero per-invariant evidence (a deadline met at frame 299 of
  300 was indistinguishable from one met at frame 3):
  - `name`, `rule`, `target` — the invariant's identity, the rule
    kind, and the reflect target (`Resource.leaf` for the resource
    tier; `Component.leaf` for `component_check`, the selector
    component for `nodes_in_bounds`, `all` for the all-selector;
    for the episode rules the selector component, or `all` for
    DTC's whole-hierarchy scope; `forbidden_region` names its
    selector component; for `entity_containment` the target
    selector component; for `spawn_safety` the selector
    component; for `entity_stagnation` the selector component; for
    `occupancy_cap` the selector component; for the four temporal
    leaf operators `Resource.leaf` — the resource tier's
    `watched leaf`; for `tracks` the FOLLOWER selector component
    (the judged side), or `all` when the follower selector went
    wide; for `action_effect` the `scoped_to` component — the
    obligated WHO; for `dangling_entity_ref` `all registered
    reflected components` — the registry is the selection,
    there is no authored selector to render). A `with_component_any` union selector
    renders everywhere as `Name1|Name2` — pipe-joined in
    authored order — so a narrowed or widened union is
    visible in every selector surface it reaches
  - `frames_matched` — frames on which the check resolved and
    judged something (existence evidence; `frames_matched: 0` plus a
    `vacuous_invariant` finding is the wrong-path signal, since
    vacuous invariants get no entry; for the component tier, the
    frames the selector matched ≥1 entity; for the episode rules,
    the frames the rule had something to judge — pairwise: ≥2
    checkable entities co-existed, DTC: ≥1 checkable parented
    entity past the grace window, forbidden_region: ≥1 checkable
    selected entity, entity_stagnation: ≥1 sampled frame the
    selector enumerated entities, digests or not;
    entity_containment: ≥1 frame judged a NON-SELF
    target-anchor pair (self-pairs are skipped, so presence
    alone earns nothing); `tracks`: ≥1 frame BOTH sides resolved
    (≥1 checkable follower AND ≥1 live leader — the pair had
    something to compare); `occupancy_cap`:
    ≥1 checkable entity offered — a density read runs every
    frame; for `spawn_safety`, the frames
    with ≥1 resolvable anchor — the frames an incoming entry
    would have been judged on had one arrived; for the four
    temporal leaf operators
    (`growing_since`/`response`/`stays`/`declared_reset`),
    the frames the recorder resolved BOTH leaves (watched +
    driver — the sample the machine folded), so the count is
    existence evidence for the machine's workload, never a
    verdict claim; for `dangling_entity_ref`, the frames the
    sweep judged ≥1 reflected component instance — the
    registry population is stable, so the figure doubles as
    the scope witness)
  - `predicate` (`resource_check` and `component_check`: the
    authored predicate in wire syntax, e.g. `ge 0`; episode rules:
    the rule's threshold rendered the same way — `ge <min_distance>`
    for pairwise, `ge pair-sum of margins` for structure_clearance
    (a RELATION, not a number: the predicate is per-entity,
    `distance ≥ margin(a) + margin(b)` against live margins, so the
    authored halves ride the record's `leaf_target` and the
    threshold slot states the relation shape),
    `le <tolerance>` for DTC with the documented
    default when the author omitted it, `inside at most <window_s>
    driver units` for forbidden_region (`never inside` in the
    instant-fire form — window_s omitted), `window <window_s>` for
    entity_stagnation (the soak threshold the episode judge
    compares against); `entity_containment` renders
    `inside at most <window_s> driver units` or
    `outside at most <window_s> driver units` (by `must_stay`,
    the soak threshold; `never escaped` / `never penetrated` in
    the instant-fire form — window_s omitted);
    the four temporal leaf operators render
    their authored thresholds in wire syntax — see the
    `episodes_fired` / `driver_advanced` / `driver` bullet for
    the exact renderings;
    `occupancy_cap` renders
    `count le <cap>` (the neighborhood bound, self-inclusive);
    `spawn_safety` renders
    `ge <min_distance>`, pairwise-shaped; `tracks` renders
    `le <tolerance>` (the agreement band — required, no default);
    `dangling_entity_ref` renders `references resolve` (the
    fixed lifecycle predicate — name-only authoring, no
    threshold to echo)
  - `observed_min` / `observed_max` (`resource_check`, and
    `component_check` — the component tier's extrema span every
    (frame × entity) sample: min/max across the selector population
    over all matched frames, the walk's numeric arc; folded on
    every judged frame regardless of hold-state, so a passing
    `eventually_s` run can disclose a pre-crossing dip below the
    threshold) — extrema of the sampled leaf across matched frames
  - `worst_frame` (`resource_check` and `component_check`, ordered
    predicates only) — the
    frame of the extremum closest to violating (`lt`/`le` → the max,
    `gt`/`ge` → the min; earliest frame wins ties); omitted for
    `equals`/`ne`, where "closest to violating" is not well-ordered
  - `met_at_frame` / `deadline_frame` (eventually-mode only) — the
    first frame the predicate held and the audited deadline
    (`eventually_s × tps`, ceiled)
  - `episodes_fired` / `driver_advanced` / `driver`
    (`stagnant_resource` only — `entity_stagnation` keeps
    `episodes_fired` at zero on passing runs too, its findings
    arriving as soaked episodes instead; the per-run episode
    story lives in `episodes_observed`) — stagnation episodes that fired (0 on
    a passing run) and the run-total driver-leaf advance (sum of
    positive deltas across fully-observed frames; gaps and rewinds
    are never credited), plus the driver reflect path. The four
    temporal leaf operators
    (`growing_since`/`response`/`stays`/`declared_reset`) reuse
    `driver_advanced`/`driver` for the same evidence (their
    `episodes_fired` stays 0 on passing runs — an episode that
    fired IS the violation), and their `predicate` echoes the
    authored thresholds in wire syntax:
    `elevated +<tolerance> or more for at least <window_s>
    driver units` (growing_since, tolerance-omitted form drops
    the `+`),
    `fall ge <drop> within <window_s> driver units of arming`
    (response),
    `<check> <value> for at least <window_s> driver units`
    (stays — with `sustained` in the windowless rendering),
    `restores to <restore_to> ±<tolerance> within <window_s>
    driver units` (declared_reset; tolerance-omitted form drops
    the `±`)
  - `eventually_s` / `window_s` — the authored parameters, when
    present; `window_s` rides the episode rules' entries too (the
    soak the worst-span witness is compared against)
  - `entity_judgments` (component tier: `component_check` /
    `nodes_in_bounds`; also `derived_transform_consistency`;
    `spawn_safety` reuses the field for run-total ENTRIES judged —
    once per entry, not per frame, the transition-frame doctrine;
    `forbidden_region` sums the selected entities per judged frame;
    `occupancy_cap` sums the checkable entities per judged frame —
    a density rule judges entities, never pairs, so it rides this
    slot, never `pair_judgments`; `dangling_entity_ref` reuses
    the field as its sweep-scope witness: PEAK reflected
    component instances judged in a frame — the registry
    population is stable, so the max is the scope story)
    —
    run-total entity-judgments: the sum of
    per-frame matched-entity counts over observed frames. A
    workload figure ("N entity-judgments were made"), not a census —
    an entity surviving many frames is counted once per observed
    frame
  - `peak_entities` / `peak_entities_frame` (component tier) — the
    largest scope any single frame presented and the frame it was
    first seen at (earliest frame wins ties)
  - `nearest_margin` / `nearest_margin_frame` (`component_check`
    only) — the smallest margin by which any judged entity's value
    cleared the threshold on a frame where every judged entity held,
    and the frame of that sample: the component tier's "how close did
    it get" evidence. Bounds judge containment, not a thresholded
    leaf, so `nodes_in_bounds` carries workload fields only
  - `episodes_observed` (episode rules: `pairwise_separation`,
    `derived_transform_consistency`, `forbidden_region`,
    `entity_stagnation`, `occupancy_cap`, `entity_containment`,
    `tracks`) — total
    episodes observed this
    run INCLUDING the sub-soak ones the soak judgment discarded as
    transients: a passing run's episodes are precisely its
    near-misses, so this is the rule's exercise story
  - `worst_episode_span` / `worst_episode_frame` (episode rules) —
    the worst sub-soak episode's driver span (the largest over every
    episode this run) and the frame it started at: the "how close did
    it get to soaking" witness. Compare against the entry's
    `window_s`. The span is in the driver leaf's own unit — seconds
    only for the frame-clock default (a declared game clock's unit,
    never converted through tps). The soak judgment discards
    strictly-sub-window spans only, so a held record's span is
    always strictly below `window_s`; an at-window episode fails
    the run and earns no entry (warn-only rules excepted: a
    soaked occupancy crowd WARNs — the run still passes, the
    fired rule earning no held entry either way)
  - `pair_judgments` (`pairwise_separation` and
    `structure_clearance`) — run-total
    pair-judgments: `n·(n−1)/2` per frame where the selector
    resolved and ≥2 checkable entities co-existed, summed over the
    run. A workload figure, not a census (pairs re-enumerated each
    frame are re-counted) — the component tier's
    `entity_judgments` doctrine, which `derived_transform_consistency`
    reuses directly: its `entity_judgments` sums the checkable
    parented entities per judged frame; `forbidden_region` the
    same way — its `entity_judgments` sums the selected entities
    per judged frame (a workload figure, not a census);
    `entity_containment` the same way — its `entity_judgments`
    sums the checkable targets per frame that judged at least
    one non-self pair;
    `entity_stagnation` per SAMPLED frame — one digest read per
    selected entity at every cadence tick the selector enumerated,
    so a watch that judged at every sample reports its per-sample
    workload even on a clean run (a lull, judged, is still
    evidence the watch was live)
  - `entries_clean` (`spawn_safety` only) — run-total entries judged
    CLEAN (entered at least `min_distance` from every same-frame
    anchor): together with its `entity_judgments` (ALL entries
    judged — once per entry, not per frame, the transition-frame
    doctrine) it separates the rule that exercised N entries from
    the never-exercised twin; a zero-entries run earns no held
    entry at all (an archetype that never gained a member proved
    nothing about entry safety)
  - `ee_entry_frame` / `ee_entry_position` /
    `ee_entry_span_frames` (`eventually_enters` only) — the
    pass-side proof anchor: under an `order_selector`, the frame
    of the earliest entering OBLIGATED entity's first in-window
    region entry (the anchor names the entity the obligation
    was actually about — never an untasked bystander's earlier
    drift-in); on the no-order form, the earliest entering
    selected entity. Plus the entering entity's position at
    that entry, and the first-entry span in FRAMES (from the
    first inside observation to the last), so a grazing
    one-frame clip (span 0) is distinguishable from a committed
    crossing on the wire. Absent when no entry was observed —
    the miss side's story lives in `violations[]` instead, and
    an invariant that never judged an in-window frame earns no
    held entry at all (a window that never opened proves
    nothing)
  - `ae_action_frame` / `ae_entity_judgments` /
    `ae_frames_judged` / `ae_obligated_count` /
    `ae_ambient_count` / `ae_satisfied_at_frame` /
    `ae_best_delta` / `ae_best_delta_frame`
    (`action_effect` only) — the pass-side CAUSAL story:
    the authored frame the obligation window opened at (the
    cause the record is dated from), the run-total workload
    figures (`ae_entity_judgments`: Σ samples folded over
    BOTH populations — obligated and ambient — the workload
    doctrine verbatim; `ae_frames_judged`: in-window frames
    where ≥1 population member produced a sample), the
    once-bound scope sizes (`ae_obligated_count`:
    `scoped_to`'s match at the action frame;
    `ae_ambient_count`: the reference population's size,
    zero when no subtraction is declared), and the
    discharge evidence (`ae_satisfied_at_frame`: the
    EARLIEST frame any obligated entity satisfied — the run
    PROVED the action took effect there; a miss carries a
    violations[] roster instead, never these fields;
    `ae_best_delta` / `ae_best_delta_frame`: the best
    drift-corrected directed delta any obligated entity
    achieved in-window and its earliest frame on ties — the
    pass-side headroom, the roster's worst-first twin). A
    vacuous or never-opened window earns no held entry at
    all — the vacuity finding already failed the run, and a
    held record may not claim evidence an obligation never
    earned
  - `closest_approach` / `closest_approach_frame`
    (`pairwise_separation` and `structure_clearance`) — the
    smallest pair distance seen
    over the whole run and the frame of that sample: the
    HEADROOM story, predicate-independent. How close the closest
    pair came — including distances BELOW `min_distance` (a
    transient the episode fold handled as a sub-soak near-miss
    while the run still passed). Compare against the entry's
    predicate; a passing run can legally carry a value below it,
    and that is precisely the disclosed near-miss. Only frames
    where the selector resolved and ≥2 checkable entities
    co-existed contribute, and finite distances only — a judged
    frame whose every pair distance came back non-finite
    contributes nothing, so an entry can carry
    `frames_matched > 0` with both fields absent. The earliest
    frame wins ties.
    POLARITY CAVEAT for `structure_clearance`: the slot carries
    the smallest pair CLEARANCE — `distance − margin_a −
    margin_b`, the clearance of the tightest graze — so POSITIVE
    means clear and NEGATIVE means interpenetrating, deliberately
    the opposite sign convention of pairwise's raw-distance
    slot (a clearance is a shortfall story: negative is the
    danger side). Consumers must never port pairwise's
    distance arithmetic onto a structure_clearance entry; the
    two rules ship the same field NAME with opposite SEMANTICS,
    because the depth convention is what makes `worst_depth`
    (its episode-tier twin) monotonic in badness
  - `peak_witness_count` / `peak_witness_frame` (`occupancy_cap`
    only) — the largest self-inclusive neighborhood count any
    entity presented over the run and the frame of that sample:
    the CROWD story, predicate-independent (the witness predicate
    is `count > cap`). How big the biggest neighborhood got —
    including legal counts a hair under the cap, and ABOVE-cap
    transients on a passing run whose discarded sub-soak episodes
    show alongside `episodes_observed`. Compare against the
    entry's `cap` authoring; a soaked above-cap crowd earns no
    held entry — the rule is warn-only, so the run itself still
    passes — and the warning shows in `violations[]` instead.
    Only populated frames contribute; the earliest frame wins
    ties
- the held-trace ADMISSION split for `entity_stagnation`: an entry
  appears when the selector RESOLVED checkable entities OR the
  watch was watchable (its component registered with a resolvable
  watch path — both markers exist in the bookkeeping for exactly
  this story). A live watch the world never offered a qualifying
  `leaf_where` state keeps its entry with ZERO judgments — a PASS
  WITH EVIDENCE, never vacuity; only a selector that never
  resolved at all is `vacuous_invariant` (the run already failed
  on it), and a zero-instance watch earns no held entry via the
  resolution marker alone. `occupancy_cap` partitions the same
  way a warn-only rule must: a run whose census judged crowds —
  including a run WARNED for a soaked one — keeps no held entry
  for the FIRED rule (the violations[] warning and the held
  trace partition by verdict even on a passing report), while a
  never-a-crowd selector (informational note emitted, no
  census workload) claims no held evidence either.
  `dangling_entity_ref` partitions the same way the
  loud-failure doctrine demands: a run whose sweep judged
  reflected component instances and found no dangling
  reference keeps its held entry (a PASS WITH EVIDENCE — the
  sweep's frames_matched and peak-instances workload attest
  the scope), while a sweep that never judged one instance
  (empty registry, nothing instantiated) gets the gating
  `vacuous_invariant` finding instead and never a held entry
- the violation-entry `_meta` block (wire key `_meta`): rule-owned
  structured evidence appended to findings. `pairwise_episode`
  (`sampled_pairs`, capped `roster` of per-pair worst-first
  frames + distances, `roster_truncated`), `structure_episode`
  for `structure_clearance` findings (`sampled_pairs`, capped
  `roster` of per-pair `low`/`high`, `first_frame`, `worst_depth`
  (the penetration depth, margin_sum − distance; deeper is
  worse), `worst_frame`, `violating_frames`, and
  `roster_truncated`) — `worst_depth`, NOT pairwise's
  `worst_distance`: the observation is a shortfall, not a
  distance, and reusing the distance name would silently invert
  the reader's arithmetic,
  `consistency_episode` (same shape for divergent entities), and
  `forbidden_region`'s `forbidden_episode`:
  `sampled_entities` (distinct incursive entities this episode),
  `roster` — per-entity `entity` (index), `first_frame`,
  `worst_depth` (penetration depth to the nearest face; deeper is
  worse), `worst_frame`, `violating_frames` — capped at 32 with
  `roster_truncated` disclosing the drop, so a crowd cannot hide
  behind the cap. `containment_episode` for
  `entity_containment` findings:
  `sampled_entities` (distinct excursive entities this
  episode), `must_stay` (the polarity echoed — the roster's
  numbers mean escape distance under `inside`, penetration
  depth under `outside`), `anchors` (the run-wide DISTINCT
  anchor count — the box center's provenance; the episode
  engine keys by target entity, so the tally accumulates over
  the whole run), `roster` — per-entity `entity` (index),
  `first_frame`, `worst_excursion` (distance from the required
  side: escape beyond the nearest violated face under
  `must_stay: "inside"`; penetration depth to the nearest face
  under `must_stay: "outside"` — one number, meaning flips with
  the polarity, LargerIsWorse either way), `worst_frame`,
  `violating_frames` — capped at 32 with `roster_truncated`
  disclosing the drop, so a crowd cannot hide behind the cap.
  `tracks_episode` for `tracks` findings: `sampled_entities`
  (distinct disagreeing FOLLOWERS this episode), `leaders` (the
  run-wide DISTINCT leader count — the closest-leader pool's
  provenance; the episode engine keys by follower entity, so
  the tally accumulates over the whole run), `follower_leaf`
  and `leader_leaf` (both sides' leaves echoed, selector-marker
  + reflect path, so the evidence is self-describing),
  `tolerance` (the agreement band, echoed), `roster` —
  per-entity `entity` (index), `first_frame`,
  `worst_disagreement` (the maximum distance beyond the band
  from the CLOSEST leader; larger is worse), `worst_frame`,
  `violating_frames` — capped at 32 with `roster_truncated`
  disclosing the drop.
  `stagnation_episode` for `entity_stagnation`
  findings: `sampled_entities` (distinct stuck entities this
  episode), `roster` — per-entity `entity` (index) AND
  `generation` (slot recycling must never weld a successor to
  its predecessor's stint), `first_frame`, `last_frame` (the
  stint's end: change, despawn, or run end), `stuck_span` (the
  entity's accrued stuck-span in driver-leaf units, frozen at
  stint end), `stuck_frames` (sampled frames stuck) — worst-first
  (longest span, then earliest frame), capped at 32 with
  `roster_truncated` disclosing the drop. `occupancy_episode` for
  `occupancy_cap` findings: `sampled_entities` (distinct
  WITNESSING entities this episode — each saw a self-inclusive
  neighborhood count over cap), `radius` and `cap` echoed (the
  evidence is self-describing), `roster` — per-entity `entity`
  (index) AND `generation` (slot recycling must never weld a
  successor to its predecessor's crowd), `first_frame`,
  `worst_frame`, `worst_count` (the highest self-inclusive
  crowd count the entity witnessed), `violating_frames` —
  worst-first (highest count, then earliest frame), capped at 32
  with `roster_truncated` disclosing the drop. The occupancy
  finding also carries `unpromoted_rule: true` in its `_meta`
  (see below). `eventually_enters_miss` for
  `eventually_enters` findings (the miss fires under the
  gating `eventually_enters` name, or the advisory
  `eventually_enters_advisory` name when the invariant
  declared `warn_only: true` — same evidence, the author's
  recorded choice): `after_s` and `before_s` (the EFFECTIVE
  window, defaults included — a miss judgment is meaningless
  without the window it judged), `obligated_entities` (the
  run-total distinct entities that ever matched the
  order_selector in-window — present on the order-scoped form
  only), and `roster` — per-entity `entity` (index),
  `nearest_distance` (the minimum outside-distance observed:
  how far the entity's closest approach fell short of the
  face; ABSENT when every in-window observation was NaN —
  `finite_transforms` owns that finding and the field refuses
  to invent a distance), `nearest_frame` (absent on the same
  story), `last_position`, `last_frame` — worst-first (nearest
  approach: the closest-to-having-satisfied triage order,
  ties broken on the entity key so the order is
  deterministic), capped at 32 with
  `roster_truncated` disclosing the drop. `action_effect_miss`
  for `action_effect` miss findings (the miss is ALWAYS
  gating — no advisory companion, no `warn_only`):
  `action_frame` (the authored injection frame that opened
  the obligation window, verbatim), `window_s` (the
  effective window width in driver-leaf units, verbatim
  from authoring), `obligated_entities` (the once-bound
  scope size), `observable` (the form's tag + direction
  posture in one sentence — "leaf '<path> increasing",
  "world displacement along [x, y, z] reaching
  min_advancement <m>", or "approach toward region
  centered [x, y, z]" / "receding away from region centered
  [...]"), `ambient_subtracted` (whether the drift
  correction was applied), and `roster` — the SCOPE-COMPLETE
  miss list (every never-satisfied obligated entity, never
  records-only) — per-entity
  `entity` (index), `generation` (slot recycling must never
  weld a successor to its predecessor's obligation),
  `best_value` (the best drift-corrected delta achieved in
  the declared direction over in-window frames; ABSENT
  when NO finite in-window observation existed — the field
  refuses to invent evidence), `best_frame` (absent on the
  same story), `last_frame` (ABSENT when the entity never
  folded one measurable sample — a never-sampled obligation
  appears in the roster with all three fields absent, never
  as a fabricated sighting) — worst-first (LARGEST
  best-achieved delta first: the entity that came closest
  to discharging leads; sample-less entities last), capped
  at 32 with `roster_truncated` disclosing the drop. A miss
  whose ENTIRE scope is sample-less never fires: that shape
  is the vacuity audit's clause 4 (`vacuous_invariant`),
  never a zero-evidence miss.
  `stepping` (step-capture
  runs) predates the
  episode blocks. All fields are wire-stable names
- `harness_mode`: `"in_process"` for a real run, `"lint"` for a
  lint-mode artifact (see below), or `"takeover_config"` for a
  load/config rejection skeleton — the exit-3 artifact preserving
  the report-always contract (see the battery reference's exit-codes
  section)
- `scenario_source`: `"file"`, `"builtin_smoke"`, or `"builtin_battery"`
- `effective_params` (absent when not applicable; present only when a
parameterization feature was actually involved — a preset named, document
`params` declared, or an external layer supplied): the merged effective
parameters of the run, so a parameterized run is reproducible from its own
report without the scenario file or the invocation. Carries `preset` (the
contributing bundle's name, when one did), `params` (the merged map — every
recorded key substituted at least one token; unused keys reject at load), and
`sources` (per-key provenance: `preset`, `scenario`, or `external`). Applied
`bot_overrides` ride along verbatim. Absence means "not parameterized", never
"empty parameters" (see [Parameterization](scenario-schema.md#parameterization-params-preset-external-layer))
- `log_capture_available` (absent when not applicable; `log_capture_available: false` also produces an
  informational `log_capture_lost` violation — see the
  [lost-log-capture how-to](../how-to/how-to-handle-lost-log-capture.md);
  when the capture subscriber wins but the log→tracing bridge cannot
  install, an informational `log_bridge_lost` violation is produced
  instead)
- `log_bridge_available` (absent when not applicable; `false` means
  another `log` crate logger owned the write-once slot, so
  `log`-crate events — bevy's B000x hierarchy validators, wgpu/naga —
  are invisible to `log_warn`/`log_error` even when
  `log_capture_available` is `true`; paired with the informational
  `log_bridge_lost` violation, which is emitted when the capture
  subscriber won and not silenced by the
  `BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE` escape hatch)
- `game_build_profile` (absent on stubs and old reports): the
  reporting game binary's own debug/release profile — dev-profile
  behavior differs from release (`#[cfg(debug_assertions)]` keys)
- `schedule_shuffle_seed` (absent when canonical order): the deterministic
  shuffle seed actually applied to every Bevy schedule on this single run.
- `order_fragility_checked` (absent when not requested): whether the
  scenario's `order_fragility` canonical-vs-shuffled comparison actually
  completed on the code path that wrote this report. `Some(false)` means
  requested but not completed: single-pass report path, canonical
  crash-exempt run (no seed children run, no seeds compared), or a divergent
  same-order canonical control (`order_fragility_inconclusive`); `Some(true)`
  attests a matching canonical control and every configured seed were
  compared (performance, not outcome — check `order_fragility` findings for
  the result).
- `replay_verified` (absent when not applicable): whether the
  scenario's `verify_replay: true` request was actually honored by
  the code path that wrote this report. `true` = the two-pass
  replay mechanism executed and the per-frame fingerprint series
  (plus the opt-in state-digest series) were compared — it attests
  PERFORMANCE, not a clean result: a `replay_divergence` finding in
  the report means verification ran and found the divergence; the
  outcome lives in `status`/`violations`. (When a pass crashed, the
  series comparison is skipped by the crash exemption — a Crash
  report is never a determinism certificate.) `false` = the scenario
  REQUESTED verification but the producing path performed only a
  single pass (an in-process `run_scenario` call outside the
  verify_replay mechanisms) — the determinism claim the author
  wanted was never checked, and the reader must not silently trust
  it away. Absent = verification was not requested, or the report
  is a stub that never ran one (including a lint-mode stub, which
  runs zero game passes, not one).
- `settle` (absent when the scenario did not set `settle_assets: true`, and
  absent on crash stubs): the settle prelude's outcome — `{ ran, outcome,
  updates, deadline_s, via_hook }`. `outcome` is `quiet` (the game marked
  `PlaytestSettleReady`; the run proceeded to recorded frame 0), `timeout`
  (the wall-clock deadline expired without readiness — GATING
  `settle_deadline` finding) or `failed` (the game called `fail(reason)` —
  GATING `settle_failed` finding naming the game's reason). `updates` counts
  ALL settle-phase `app.update()` calls including the first (Startup) one;
  they are unrecorded and consume no frame budget. `deadline_s` is the
  effective wall-clock deadline (authored value or the 30 s default).
  `via_hook` is true iff completion was signaled by the game's readiness
  hook. Additive field: older reports deserialize with `settle` absent.
- `lw_declared`, `lw_tap_stats` (`input-readers` builds): the game's
  declared Leafwing bindings as read from its `InputMap`s, and the
  per-run intent-tap press/fire statistics
- `state_trace` (absent on crash stubs): state schedules that ran
  (including `state_coverage` when `State<S>` is reflected: per-state
  `declared_variants` / `entered_variants` / `never_entered` — absent
  when no reflected state is enumerable, never fabricated as zero)
  (and never ran) and game resources that changed — the evidence
  behind the committed exploration targets
- `randomness` (stamped by the battery parent): whether the
  deterministic-randomness shim intercepted OS-seeded randomness,
  and how or why not
- `archive` (explorer runs only): place archive summary with
  `places_seen`, `places_archived` (first-reaching action sequence
  recorded, capped at 256 actions), `dropped_too_long`, and replay
  bookkeeping: `places_explored` (places explored from at least once),
  `replays_attempted` (every replay episode that started, including one
  still in progress when the shared budget ended), `replays_landed`
  (replay matched the place and live exploration resumed from there),
  and `replays_abandoned` (replay timed out without matching; never
  retried). When `snapshot_replay: true` (opt-in), additive fields omit
  when zero: `replays_snapshot_used` (replays that landed via verified
  DynamicWorld snapshot restore) and `replays_snapshot_fallback` (opt-in
  snapshot attempts that fell back to input replay because the world was
  not reflect-complete or restore verification failed). Absent on
  non-explorer runs. The episode driver `driver::run_scenario_with_archive` runs live
  exploration, and when it stalls for 180 driver frames without a new
  archived place, replays the under-explored archive entry with the
  shortest action sequence (ties: fewest visits, then lowest place key)
  in a fresh App, matching the place over 2 consecutive frames with a
  120-frame timeout; findings from the replay prefix are suppressed and
  each episode resets detector/scheduler/learned state while carrying the
  archive, aggregate violations, global frame numbering and positive
  oracle observations (matched entities, first-held frames, open episode
  folders, progress samples, input-reader taps, held-evidence totals) forward
  so the run-end audit sees the complete run. A capture that lands in any
  episode satisfies its requirement; `capture_unfulfilled` is only reported
  for tags that never landed. `wall_time_s` sums the episodes
- `coverage` (explorer runs only, `bot.type: "explorer"`): per-run
  input coverage — `places_reached` (distinct `ActionSurface::screen`
  keys seen; the archive place signature is not merged on this branch),
  `candidates_seen` / `candidates_tried` / `candidates_reacted` /
  `candidates_never_tried`, `by_evidence` rows in fixed tier order
  (`declared`, `code`, `learned`, `hittable`, `blind`) with
  `seen`/`tried`/`reacted`/`never_tried` counts, and a bounded sorted
  `never_tried` key sample (cap 32). Candidate keys are the surface's
  stable unique keys; counts derive from the scheduler's read-only
  bookkeeping and never alter the bot's actions or reaction results.
  Absent (`None`) on non-explorer runs. Turns tried and reacted are
  tracked run-long; a candidate first seen with one evidence tier keeps
  its strongest tier in `seen`.
- `learned` (explorer runs with `bot.policy: "learned"` only; absent
  on scheduler and non-explorer runs so default reports stay
  byte-identical): learned novelty policy statistics and constants —
  `policy` (`"learned"`), `place_quantization_cell` (32.0),
  `decay_frames` (300), `ucb_c` (0.5), `states_seen` (distinct policy
  place signatures observed), `states_visited` (distinct resulting
  places of attributed reactions), `states_repeated` (attributed
  transitions landing on an already-visited place), `actions_selected`,
  `candidates_tried` (distinct candidate keys selected),
  `updates` (Q updates, including zero-reward non-reactions),
  `attributed_reactions` (ReactionDetector-attributed reactions),
  `table_entries`, and `evictions` (least-visited bounded-table
  evictions). Episode runs union the distinct state/candidate identity
  sets and sum the additive counters across episodes so `states_seen`,
  `states_visited`, and `candidates_tried` are true run-wide totals.
  The same block is threaded into evaluation `RunSummary` and benchmark
  `SeedRun` artifacts when present.
- `frozen_world` classification: a visually-silent streak reports the
  gating `frozen_world` finding ("soft-lock?") once the grace window is
  exceeded. Visual activity under `takeover` covers actual value changes
  of `UiTransform`, `BackgroundColor`, `BorderColor`, `Text`, `TextSpan`,
  `TextColor`, `ImageNode` and `Visibility` on UI nodes (`Node`,
  `UiTransform` or `TextSpan`), so
  same-value rewrites and non-UI entities (sprites, lights, cameras) do
  not count as liveness; digits are stripped from text values (a ticking
  counter/clock alone is not liveness), and harness-injected probes are
  excluded. A phantom-write interval with visible UI activity is not
  flagged, and a phantom streak that crossed as idle advisory escalates
  to gating `frozen_world` once untried candidates are exhausted, no
  reaction is recent, and either the probes stop or the bounded probing
  grace expires — unless UI is still changing during the current
  interval.
  Explorer v2 runs that still have untried candidates on the current
  surface, whose input produced a reaction within the last 300 frames
  beyond the grace window, or that are still actively emitting probes
  after the surface's first pass is exhausted (blind keys / refill
  retries) instead report the informational `frozen_world_idle`
  advisory, detail "idle with N untried candidate(s) — waiting for
  input?", "idle with 0 untried candidates — input reacted recently;
  waiting for input?", or "idle with 0 untried candidates — surface
  exhausted but explorer is still probing; waiting for input?" — non-gating
  by default, escalated to gating by scenario `strict_warnings` (like
  `log_warn`). Surface exhaustion alone is not evidence that input
  stopped, but continued probing is bounded: the probing advisory lasts
  at most twice the grace window (2 * `frozen_grace_frames`; 1800 silent
  frames at the 900-frame/15s battery grace). That bound is strictly
  above the clean mines benchmark's longest inert-probe lull
  (~1286 frames, 601->1887, 33-35 candidates exhausted) with ~514 frames
  of margin, so clean mines stays advisory, while a genuinely static or
  soft-locked world still gates at frame 1801, well inside the
  5000-frame budget. Gating applies once every candidate has been tried,
  no recent reaction is recorded, and either the explorer has stopped
  probing (no emitted action within the same 300-frame margin) or the
  silent streak exceeds the bounded probing grace; non-explorer bots
  that carry no coverage gate as before. Phantom-write crossings are
  classified the same way with the same bound. Stepping-digest
  `_meta.stepping` and phantom-write details remain on `frozen_world`
  only.
- `capability_census` (absent on crash stubs): load-time capability
  rows captured before bot/oracle registration — absence never
  means "no census"
- `ui_surface` (`takeover` feature): the latest snapshot of the
  declared UI/interactable surface plus bounded delta notes —
  absence never means "no UI"
- `a11y_tree` (`takeover` feature): the measured accessibility
  tree — every accessibility node's `entity`, role, label,
  description, toggled state, immediate a11y parent (`parent`:
  the node's IMMEDIATE parent's entity if that parent carries an
  accessibility node, else `null` — bevy's platform-tree rule: a
  node below a non-accessible immediate parent attaches directly
  to the primary window, exactly as a screen reader would see
  it), a11y-hop depth, child count and window-space rect, plus
  `roots`, `depth_max`, `truncated` (nodes suppressed past the
  512 cap), `notes` and `complete` (`false` iff truncated).
  Mirrors what a platform screen reader would receive: hidden
  nodes are included (the platform tree is visibility-unfiltered;
  disclosed in notes, keyed on inherited visibility), and a
  node count of 0 is what a screen reader would also see, never
  an accessibility verdict. Informational only — no verdict
  derives from it; absence never means "accessible"
- `entities_on_screen` (`takeover` feature): the measured
  entity-to-pixel projection: every interactive-world entity
  (a `Sprite`, `Text2d`, `Mesh2d` or `Mesh3d` carrier;
  harness-injected probes excluded) with its screen-space
  `center` and AABB `rect` in PHYSICAL pixels of the chosen
  camera, plus a `class` hint (`sprite`/`text2d`/`mesh2d`/
  `mesh3d`; `sprite` outranks the `Mesh2d` quad
  `SpriteMeshPlugin` injects, mirroring bevy's own bounds-query
  dominance), `entity` id, `name` when carried, and dump-level
  `camera` (which camera won the documented lowest-`order`
  arbitration), `cameras_eligible`, `truncated` (entities
  suppressed past the 256 cap) and `notes`/`complete`. A world
  with no camera dumps entries with null geometry and a
  disclosure note - absence never means "empty world", and no
  verdict derives from it (informational only)
- `render_liveness` (present only with the `render` feature
  and a render sub-app in the game; carries `{ cameras_seen,
  sim_active_ever, tier, samples, notes }` — the evidence behind the
  informational `render_liveness` violation; absence means "not
  evaluated", never "healthy")
- `screen_liveness` (present only with the `screen` feature
  and a render sub-app and an image-asset store in the game; carries
  `{ requests, captures, max_hamming, sim_active_ever, tier, notes }`
  — the pixel-observed evidence behind the informational
  `screen_liveness` violation; absence means "not evaluated", never
  "healthy")
- `captures` (present only with the `screen` feature and
  a scenario that authors captures; empty when nothing landed):
  one ATTESTED row per capture that landed, ordered by the
  requested (settled) frame. Each row carries `tag`,
  `requested_frame`, `landed_frame`, and the attestation fields
  (all additive, absent on pre-attestation reports, which parse
  as their documented defaults — see the
  [captures section](scenario-schema.md#attestation-and-the-deterministic-manifest)
  for the full contract):
  - `digest` — the `phash_4b` perceptual hash of the readback
    pixels; INFORMATIONAL ONLY, never verdict input. A null
    digest is always named: `status: "capture_failed"` or
    `digest_absent_reason: "unreadable_pixel_data"`
  - `status` — the honest persistence outcome (`captured` /
    `capture_failed`); absence reads as `captured`
  - `width` / `height` — the captured image's pixel dimensions
  - `png_file_name` — the persisted PNG's file name (with
    `outdir`, locates the evidence file unambiguously); absent
    on `capture_failed` rows
  - `state_digest_at_frame` — the run's state digest at the
    capture's requested frame, when `record_digest: true` was
    authored
  - `caption` — the authored caption, verbatim
  - `outdir` — the run-indexed persistence directory
    (`<root>/<scenario>/<n>/`); run-allocated, never part of a
    cross-run comparison

The `log_capture_available`/`log_bridge_lost` and
`log_capture_lost` violation entries are the human-facing layer:
silenced by the `BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE` escape
hatch (and the bridge entry requires the capture subscriber to have
won, since `log_capture_lost` otherwise already tells the story).
The fields themselves are never silenced — the report always
carries the machine-readable truth.

- `ensured` (present only on a scenario that authors an `ensure`
  section; the additive-field doctrine — an unseeded run's report
  is byte-identical to the pre-ensure era minus exactly this key):
  the disclosure of world-state seeding, applied at T1 (after the
  first update, before the second). Carries:
  - `seed_frame` — the frame the seed applied (`1` — the
    invariant-echo timing the scenario schema documents);
  - `entries` — one row per authored ensure entry, in AUTHORED
    order, each carrying:
    - `name` — the entry's scenario-unique key;
    - `resolved` — the FULL resolved type paths the entry touched
      (every spawned component's type, the resource's type, every
      patched component's type — never the authored short names);
    - `entity` — the spawn index (`{"Spawned": index}`) or the
      patch collision count (`{"PatchedCount": n}`); `null` for
      resource entries (no entity to name).

  The `ensured` block is invariant under bot-seed sweeps (the
  world seed is constant across sweep members) and re-runs: two
  runs of the same seeded scenario echo identical blocks.
  A run REJECTED at ensure resolution (union-or-nothing: any
  entry failing rejects the whole scenario) carries NO `ensured`
  block — the seed never happened, so the report never claims it
did.

Report helpers on `PlaytestReport`:

- `violation_rules() -> Vec<&str>` — deduplicated, sorted rule names
- `violation_pairs() -> Vec<(&str, &str)>` — deduplicated, sorted
  (rule, target) pairs
- `has_violation(rule, target) -> bool`

Reports from `input-readers` builds also carry `lw_reconciled`, whose
entries and findings use the IR specified in
[the SurfaceEntry schema page](surface-entry-schema.md).

## Lint-mode reports

Setting `BEVY_PLAYTEST_LINT` alongside `BEVY_PLAYTEST_SCENARIO`
makes the takeover lint the scenario instead of running it (see
the environment-variable reference). The report a lint produces
uses this same schema, with three distinctions a consumer must
know:

- `harness_mode` is `"lint"`, not `"in_process"` — the game's frame
  loop never executed (but plugins build and ONE warm-up frame
  runs, so the registry probe sees a booted world).
- Every finding rides `violations` as an entry whose `rule` is
  `lint_finding` — one per aggregated scenario validation error,
  plus one per definite resolution error the type-registry probe
  caught (typo'd resource/component names, numeric paths that
  cannot resolve on the booted App, and typo'd progress-surface
  names — `liveness.progress.markers` and exact `include_paths`
  entries, which resolve at the run's first sampled frame and so
  fail just as certainly at run time). The probe is silent about
  what it cannot confirm (a component with no instances yet, a
  `include_paths` PREFIX whose zero-match judgment needs the whole
  run); its findings mirror the run's resolution machinery and message
  builders (`resolve_registration`, `reflect_resource`,
  `reflect_numeric_path`, `resolve_entity_numeric_path`, and the
  progress recorder's own surface resolution), so
  lint clean-ness transfers: a
  scenario that lints clean stays clean for the resolution errors
  the probe checks.
- `status: "fail"` in a lint report says the *config* is incoherent.
  It is never a statement about the game: lint passes mean "the
  scenario is coherent", not "the game will pass". Exit codes
  follow the normal contract (0 coherent / 1 findings / 2 the game
  panicked during the probe's warm-up frame — a boot crash, not a
  lint verdict / 3 infrastructure failure).
