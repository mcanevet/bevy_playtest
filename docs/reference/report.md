# Report

`bevy_playtest::report::PlaytestReport` — written as JSON to
`BEVY_PLAYTEST_REPORT` (default: `<scenario>.report.json`).

- `schema_version`: `2` (the outcome-model revision changed `status` from a
  string enum to structured outcomes). This is a breaking wire change:
  schema_version 1 reports carrying `"status": "fail"` or `"status":
  "crash"` have **no decode compatibility** in this version (there is no
  migration shim; battery reads of old reports fail as `ReportParse`).
  Only the unchanged unit `"status": "pass"` wire value still decodes.
- `status`: top-level outcome, externally tagged:
  - `"pass"` — all gates accepted, all required evidence present
  - `{"game_failure": {first_unmet, tick, observed, last_input}}` — a
    gate fired or a deadline was missed
  - `{"crash": {phase, message, location}}` — panic or abnormal child
    death. `phase` is `setup` (panic in plugin `finish`/`cleanup` or
    other setup work, or the plugin-readiness wall deadline), `prelude`,
    `run`, or `finalize`; panics before the takeover owns setup (for
    example plugin `build`) still unwind with no report while preserving
    their stderr diagnostics.
  - `{"config_rejected": {errors: [string]}}` — scenario/env rejected;
    the takeover writes the report
  - `{"inconclusive": {reason}}` — emitted for missing readiness
    (`settle_assets` timeout) and for lost or unavailable evidence
    (`reason: "evidence lost"`): dropped capture events
    (`capture_lost > 0`), a lost tracing subscriber
    (`log_capture_available: false`), or a lost `log` bridge
    (`log_bridge_available: false`) make a log/panic-gated run
    Inconclusive. This blocks both Pass and expected-failure
    acceptance; an observed Crash still outranks evidence loss.

  Precedence is
  `ConfigRejected > Crash > Inconclusive > GameFailure > Pass`: no
  lower signal turns a higher one into a passing outcome. When a
  higher-precedence outcome wins, a lower-precedence inconclusive
  signal is still reported in top-level `inconclusive_reason` (absent
  when none).
  Exit codes: `Pass` 0, `GameFailure` 1, `Crash` 2, `ConfigRejected` 3,
  `Inconclusive` 4. The takeover's first 10 stderr lines show the
  outcome, first unmet expectation (if any), observed value, tick, last
  input, and one exact rerun command where available.
- `violations`: `[{ rule, target, first_frame, last_frame, count, detail, last_detail, meta?, phase?, issue?, suppressed_by? }]` — `suppressed_by` names an earlier missed invariant that makes this dependent miss non-independent (it stays in the report for evidence but does not select `first_unmet` or add a second gating finding). Generally aggregated by `(rule, target)`;
  sink-captured findings (`log_error`, `log_warn`, `panic`,
  `system_error`) also carry `phase` ∈ `setup | prelude | run | finalize`
  and group by phase as well as `(rule, target, digit-normalized message)`.
  `target`
  semantics vary by rule: the invariant's `name` for scenario bounds
  checks, the entity id for the runaway diagnostic, the literal `"world"`
  for the frozen-world diagnostic, and the Bevy system name for the gating
  `system_error` rule (a `BevyError` with `ErrorContext::System` recorded
  by the wrapped error handler; the original game handler still executes
  unchanged). Sink-backed rules (`log_error`, `log_warn`, `panic`,
  `system_error`) group by `(rule, target, digit-normalized message,
  phase)`, so one target may carry multiple entries (for `system_error`, distinct
  error templates from the same system become separate findings, each
  aggregating its own frames/count). Informational entries ride the same list: there is
  no separate informational section. The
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
  passing report. One consistency oracle also starts
  informational (it never gates by default, is never escalated by
  `strict_warnings`, and is excluded from benchmark recall/false
  alarms): `radio_group_selection` is
  **`takeover`-only** (no-op in in-process-only builds without the
  bevy_ui/bevy_ui_widgets linkage); it reports a
  `RadioGroup`/sibling radio group with more than one `Checked`
  `RadioButton` after the frame settles, `target` `"radio_group"`.
  Promotion requires benchmark validation on clean fixtures and
  planted bugs before any promotion to gating.
- `diagnostics`: `[{ rule, target, first_frame, last_frame, count, detail, last_detail, meta?, phase?, issue?, suppressed_by? }]` — advisory world-scale heuristics in the same entry shape as `violations`, kept in a separate list so they can never gate the verdict. Currently the runaway-geometry heuristic (`nodes_in_bounds` detail "out of bounds and still moving away"), `frozen_world` (soft-lock heuristic), and `frozen_world_idle` ride here. Absent when there are none. Gating bounds come only from declared per-axis `nodes_in_bounds` invariants on the selected actor set, which remain in `violations`.
- `finding_summary`: top-level skim-guard block (absent on crash
  stubs and pre-field reports; additive). `gating` /
  `warn_only` split the `violations` rows by verdict class under
  the SAME escalation context the verdict used:
  `strict_warnings` escalates `log_warn` to gating (world-scale
  heuristics are diagnostics and never escalate); the demoted progress advisories
  (`stalled_progress_advisory`, `progress_surface_empty`) are
  warn-only under every escalation knob and (since the demote)
  emitted only for scenarios that declare what progress means —
  the summary can never disagree with
  the status line. `warn_only` covers informational notes plus
  `log_warn` on runs that escalated it. `near_misses` rows
  carry the pass-side near-miss story for passing episode-tier
  invariants that discarded at least one sub-soak episode:
  `invariant`, `rule`, `discarded_subsoak_episodes`, the worst
  discarded episode's `worst_span` / `worst_span_frame` against
  its authored `soak` (`window_s`, same driver units), and
  `span_vs_soak` — how close this pass came to failing (instant-form
  `span_vs_soak` — how close this pass came to failing (instant-form
  `tracks` invariants never appear here: window_s omitted means every
  closed episode fired, so a passing run discarded nothing). Worst
  first, capped at 8 rows; the per-invariant detail stays in
  `held_invariants`. Guidance: pair any soak-family finding on a
  failing run with the passing side's `discarded_subsoak_episodes`
  check — episodes that ALMOST soaked are the calibration signal,
  never noise
- `metrics`: `{ input_count, frame_count, worst_frame_ms, crash_detected }` — `worst_frame_ms` is non-gating wall time per update (observed around `app.update()` in the driver loop; the old simulated-delta timing metric was removed).
- `escalation_context`: `{ strict_warnings, require_surface,
  prelude_errors_gate? }` (additive; absent on pre-field reports,
  parsing as non-escalated and `prelude_errors_gate: true`; the
  optional `prelude_errors_gate` key is omitted when true to preserve
  older report bytes and appears as `false` only when the scenario
  opted prelude ERRORs out of gating). The flags the child's verdict
  actually used, stamped at the finding-summary choke point:
  downstream consumers (e.g. golden-verdict expectations) classify
  entries under EXACTLY the context the child's verdict used, never
  a drifted approximation. A `log_error` with `phase: "prelude"` is
  informational only when this flag is `false`.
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
- `input_trace`: `[{ frame, kind, code, status, translated_frame?, consumed_frame?, detail? }]` — `frame` is the emitted tick, `translated_frame` the tick the engine channel showed the translated press, and `consumed_frame` is stamped from the game-side `InputConsumptionWitness` (never inferred from `ButtonInput` alone; absent when no game system recorded consumption). Each entry records the
  input-delivery trace: one entry per injected PRESS (keys and
  mouse buttons), checked against the engine channel
  (`ButtonInput<KeyCode>` / `ButtonInput<MouseButton>`) after
  `app.update()` on the injection frame (injection and translation both
  complete in `PreUpdate`). `kind` is `key` or `mouse_button`; `code` is the
  `KeyCode` debug spelling (`KeyW`, `Space`) or the canonical
  lowercase mouse name (`left`); `status` is one of
  - `delivered` — `just_pressed` observed at the same-frame check; the
    press reached ButtonInput-reading game code
  - `undelivered` — no fresh-press state after the frame: the press
    went blind between the harness and the game (missing or doubled
    `InputPlugin`, or game code clearing the channel mid-frame).
    `detail` names the shape: a surviving `pressed` bit means a
    wipe-between-translation-and-check; a fully cold channel means
    the press never translated. Aggregated as one INFORMATIONAL
    `input_undelivered` violation per undelivered `code` — it never
    gates (a game reading only raw messages legitimately ignores the
    channel; the trace reports the channel fact, not game intent)
  - `unresolved` — the check frame never ran; delivery unknown, honestly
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
  `nodes_in_bounds` / `pairwise_separation` / `response` / `tracks` /
  `dangling_entity_ref`
  invariant,
  the mirror of the
  violations list for invariants that held. A passing run previously
  carried zero per-invariant evidence (a deadline met at frame 299 of
  300 was indistinguishable from one met at frame 3):
  - `name`, `rule`, `target` — the invariant's identity, the rule
    kind, and the reflect target (`Resource.leaf` for the resource
    tier; `Component.leaf` for `component_check`, the selector
    component for `nodes_in_bounds`, `all` for the all-selector;
    for the episode rules the selector component (pairwise);
    for `response` `Resource.leaf` — the resource tier's
    `watched leaf`; for `tracks` the FOLLOWER selector component
    (the judged side), or `all` when the follower selector went
    wide; for `dangling_entity_ref` `all registered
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
    checkable entities co-existed; `tracks`: ≥1 frame BOTH sides
    resolved (≥1 checkable follower AND ≥1 live leader — the pair
    had something to compare); for `response`,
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
    for pairwise; `tracks` renders
    `le <tolerance>` (the agreement band — required, no default);
    `response` renders `fall ge <drop> within <window_s> driver
    units of arming`; `dangling_entity_ref` renders `references
    resolve` (the fixed lifecycle predicate — name-only authoring,
    no threshold to echo)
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
    (`stagnant_resource` only) — stagnation episodes that fired (0 on
    a passing run) and the run-total driver-leaf advance (sum of
    positive deltas across fully-observed frames; gaps and rewinds
    are never credited), plus the driver reflect path. `response`
    reuses `driver_advanced`/`driver` for the same evidence (its
    `episodes_fired` stays 0 on passing runs — an episode that
    fired IS the violation)
  - `eventually_s` / `window_s` — the authored parameters, when
    present; `window_s` rides the episode rules' entries too (the
    soak the worst-span witness is compared against)
  - `entity_judgments` (component tier: `component_check` /
    `dangling_entity_ref` reuses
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
    the run and earns no entry
  - `pair_judgments` (`pairwise_separation`) — run-total
    pair-judgments: `n·(n−1)/2` per frame where the selector
    resolved and ≥2 checkable entities co-existed, summed over the
    run. A workload figure, not a census (pairs re-enumerated each
    frame are re-counted)
  - `closest_approach` / `closest_approach_frame`
    (`pairwise_separation`) — the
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
  `stepping` (step-capture
  runs) predates the
  episode blocks. All fields are wire-stable names
- `harness_mode`: `"in_process"` for a real run, `"lint"` for a
  lint-mode artifact (see below), or `"takeover_config"` for a
  `ConfigRejected` report — the exit-3 artifact preserving the
  report-always contract (see the battery reference's exit-codes
  section). A report is written on every exit path the takeover
  controls; a child that dies without one is classified by the parent
- `required_journey`: `true` when the scenario declared `"required":
  true` (a required journey). For such runs the issue gate is off: an
  open or muted issue can never turn a failure into a pass,
  `issue_gate` / per-violation `issue` blocks are absent, and
  `BEVY_PLAYTEST_UPDATE_ISSUES` is refused loudly in `minted_issues`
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
- `log_capture_available` (absent when not applicable; `log_capture_available: false` also produces a
  `log_capture_lost` violation and makes a log/panic-gated run
  `Inconclusive` (`evidence lost`) — see the
  [lost-log-capture how-to](../how-to/how-to-handle-lost-log-capture.md);
  when the capture subscriber wins but the log→tracing bridge cannot
  install, a `log_bridge_lost` violation is produced instead and the
  run is likewise `Inconclusive`)
- `log_bridge_available` (absent when not applicable; `false` means
  another `log` crate logger owned the write-once slot, so
  `log`-crate events — bevy's B000x hierarchy validators, wgpu/naga —
  are invisible to `log_warn`/`log_error` even when
  `log_capture_available` is `true`; paired with the `log_bridge_lost`
  violation, which is emitted when the capture subscriber won and not
  silenced by the `BEVY_PLAYTEST_ALLOW_MISSING_LOG_CAPTURE` escape
  hatch. Unavailable bridge capture fails closed as `Inconclusive`)
- `capture_lost` (non-zero only; absent means `0`): sticky count of
  capture events dropped during this run by buffer-cap overflow, lock
  contention, or suppressed-capture drops. Sticky across drains and
  retained on Crash reports as a lower-precedence loss signal
  (`inconclusive_reason: "evidence lost"`). Any non-zero value makes a
  log/panic-gated run `Inconclusive` unless Crash wins precedence.
  Production `ConfigRejected` reports are pre-run and cannot carry
  capture loss; the struct-level precedence rule would preserve such a
  signal if one were ever present.
- `game_build_profile` (absent on stubs and old reports): the
  reporting game binary's own debug/release profile — dev-profile
  behavior differs from release (`#[cfg(debug_assertions)]` keys)
- `schedule_shuffle_seed` (absent when canonical order): the deterministic
  shuffle seed actually applied to every Bevy schedule on this single run.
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
  and how or why not. Interception is reported only when the shim's
  marker file proves it was actually called; the shim is opt-in
  (off by default)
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
  120-frame timeout; findings from the replay prefix are suppressed (each
  suppressed drop increments `capture_lost`) and each episode resets
  detector/scheduler/learned state while carrying the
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
  `never_tried` key sample (cap 32), plus `input_kinds_exercised` and
  `input_kinds_never_exercised` (stable action-kind names in fixed
  report order: keys/chords, clicks/double-clicks, drag, shift_click,
  ctrl_drag, hover, scroll, pad connect/button/axis, text, wait; shift_click
  uses ShiftLeft and ctrl_drag ControlLeft only, and both require the
  modifier key and mouse button to be declared plus a discovered declared
  target), so every input family the
  action language can express is either exercised or disclosed as
  never exercised. Candidate keys are the surface's stable unique keys;
  counts derive from the scheduler's read-only bookkeeping and never
  alter the bot's actions or reaction results. Absent (`None`) on
  non-explorer runs. Turns tried and reacted are tracked run-long; a
  candidate first seen with one evidence tier keeps its strongest tier
  in `seen`. In the episode driver (`run_scenario_with_archive`), a
  key or chord reaction credit whose window newly changed the place is
  probed by replaying the episode's action prefix without the reacting
  action in a fresh App: if the NEW target place is reached anyway (a
  timed transition), that claim is rejected and drops the candidate's
  credit only when no other claim for that candidate was confirmed or
  left unconfirmed. Claims are per credit and scoped to the final
  episode's coverage; a key/chord reaction that left the place
  unchanged is never claim-confirmed. Confirmation is bounded (at most
  8 probes per run; the remainder stay unconfirmed and keep their
  credit), requires a fresh App that reconstructs the same world, is
  skipped for snapshot-restored episodes (their input prefix is
  incomplete), and treats replay errors, crashes, failed pre-place
  reconstruction, or short budgets as unconfirmed rather than confirmed
  or rejected. Confirmation work runs after the shared frame budget
  (its wall time is included in `wall_time_s`). Coverage reports
  `key_reactions_confirmed`, `key_reactions_rejected` and
  `key_reactions_unconfirmed` (omitted when zero). A confirmed claim
  records only that the recorded action prefix without the reacting
  action did not reach the new target place within the confirmation
  timeout in a reconstructible fresh App; it is not a proof that the key
  was necessary unconditionally (a non-reconstructible world or a longer
  timed transition stays unconfirmed/confirmed respectively). Single-App
  explorer runs report followed-by reactions (no fresh App is available
  to replay), so `reacted` is a bounded, reconstruction-dependent
  confirmation.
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
- `frozen_world` classification (diagnostic only — reported under
  top-level `diagnostics`, never gating): a visually-silent streak reports
  the `frozen_world` diagnostic ("soft-lock?") once the grace window is
  exceeded. Visual activity under `takeover` covers actual value changes
  of `UiTransform`, `BackgroundColor`, `BorderColor`, `Text`, `TextSpan`,
  `TextColor`, `ImageNode` and `Visibility` on UI nodes (`Node`,
  `UiTransform` or `TextSpan`), so
  same-value rewrites and non-UI entities (sprites, lights, cameras) do
  not count as liveness; digits are stripped from text values (a ticking
  counter/clock alone is not liveness), and harness-injected probes are
  excluded. A phantom-write interval with visible UI activity is not
  flagged, and a phantom streak that crossed as idle advisory escalates
  to the `frozen_world` diagnostic once untried candidates are exhausted,
  no reaction is recent, and either the probes stop or the bounded
  probing grace expires — unless UI is still changing during the current
  interval.
  Explorer v2 runs that still have untried candidates on the current
  surface, whose input produced a reaction within the last 300 frames
  beyond the grace window, or that are still actively emitting probes
  after the surface's first pass is exhausted (blind keys / refill
  retries) instead report the `frozen_world_idle` diagnostic, detail
  "idle with N untried candidate(s) — waiting for input?", "idle with 0
  untried candidates — input reacted recently; waiting for input?", or
  "idle with 0 untried candidates — surface exhausted but explorer is
  still probing; waiting for input?". Surface exhaustion alone is not
  evidence that input stopped, but continued probing is bounded: the
  probing advisory lasts at most twice the grace window (2 *
  `frozen_grace_frames`; 1800 silent frames at the 900-frame/15s battery
  grace). The bounded horizon remains well inside the 5000-frame budget.
  The classification applies to both the `frozen_world` and
  `frozen_world_idle` diagnostics once every candidate has been tried,
  no recent reaction is recorded, and either the explorer has stopped
  probing (no emitted action within the same 300-frame margin) or the
  silent streak exceeds the bounded probing grace; non-explorer bots
  that carry no coverage use the plain `frozen_world` diagnostic. The phantom-write path keeps
  the same 1800-frame probing bound and still protects genuinely
  probe-active worlds, but applies two intentional refinements: a
  reaction observed before the current phantom streak only explains
  why the silence began and no longer classifies that streak as idle,
  and the bounded probing grace is also measured from when the surface
  first reached zero untried candidates
  (`phantom_probe_start_frame`), so a brief reaction that restarts a
  phantom streak cannot reset the probing clock indefinitely. The plain
  frozen path intentionally keeps the raw pre-streak reaction signal
  (clean menus and loading screens rely on it). Stepping-digest
  `_meta.stepping` and phantom-write details remain on `frozen_world`
  only; neither diagnostic ever gates the verdict.
- `capability_census` (absent on crash stubs): load-time capability
  rows captured before bot/oracle registration — absence never
  means "no census"
- `ui_surface` (`takeover` feature): the latest snapshot of the
  declared UI/interactable surface plus bounded delta notes —
  absence never means "no UI"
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
- `captures` (present only with the quarantined, non-default `screen`
  feature and a scenario that authors captures; empty when nothing landed):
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
carries the machine-readable truth. Acknowledging the loss silences
the warning/violation only; it does not waive fail-closed
`Inconclusive` when capture is unavailable.

- `ensured` (present only with the quarantined, non-default `ensure`
  feature on a scenario that authors an `ensure` section; the
  additive-field doctrine — an unseeded run's report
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
- `status: {"game_failure": ...}` in a lint report says the *config* is incoherent.
  It is never a statement about the game: lint passes mean "the
  scenario is coherent", not "the game will pass". Exit codes
  follow the normal contract (0 coherent / 1 findings / 2 the game
  panicked during the probe's warm-up frame — a boot crash, not a
  lint verdict / 3 infrastructure failure).
