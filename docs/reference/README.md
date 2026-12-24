# Reference

Public API surface for integrators. The documented supported facade is the
plugin/battery entry points (`PlaytestPlugin`, `PlaytestDefaultPlugins`,
`battery::{run, run_and_expect_clean, BatteryConfig}`) plus
`scenario::Scenario`, root `run_scenario`, `report::PlaytestReport`, root
`exit_code`, and root `PlaytestSettleReady`; the other public modules are
advanced or opt-in (see [Architecture](../ARCHITECTURE.md)).

- [Scenario (JSON schema)](scenario-schema.md) — the full grammar:
  bot types, liveness, invariants, scripted input behavior,
  path and driver authoring (composite leaf paths, engine clock
  drivers, opaque leaves, window units), and every class of
  load-time rejection
- [Oracles](#oracles) — what watches a run, and each rule's evidence
  and honest boundary
- [Report](report.md) — every `PlaytestReport` JSON field, what each
  carries, and when absence means "not evaluated" rather than
  "healthy" (includes `ui_surface` under the
  `takeover` feature)
- [Battery](battery.md) — entry points (`run_scenario`,
  JUnit output), the `run`/`run_and_expect_*` helpers, the plugins, and
  the takeover runner's exit codes
- [Minimizer](minimize.md) (quarantined, opt-in `minimize` feature) —
  delta-debug a failing run's recorded inputs down to a load-bearing
  minimum plus a check-in-ready regression scenario; hold-duration
  recovery, signature matching, honest-refusal semantics, and budget
  discipline. Non-default; known signature-matching limitations.
- [Environment variables](environment.md) — every `BEVY_PLAYTEST_*`
  var, and which side of a battery run reads it
- [SurfaceEntry schema](surface-entry-schema.md) — the
  Leafwing-reconcile intermediate representation carried by
  `lw_reconciled`
- [Deterministic boot](deterministic-boot.md) — why runs can diverge
  and how to seed your game's RNG and remove other nondeterminism
- [Known-answer fixture](known-answer-fixture.md) — the planted-truth
  fixture: hand-authored input surface, committed ground truth, and
  the measurement/mutation harnesses that grade the declared tier
- [Judgement-litmus fixture](judgement-litmus-fixture.md) — the planted
  spatial defect: a six-demon contact pile the `pairwise_separation`
  rule must catch as one folded episode, plus the fly-by control
- [Thetawave fixture](thetawave-fixture.md) — the real-world fixture:
  a ported third-party game (Theta Wave, MIT) proving the declared
  tier against actual Leafwing usage

## Oracles

- **NaN/finite transforms** — any non-finite value in any of the ten
  local `Transform` floats (translation, rotation, scale) → Fail. Checked
  on the settled final frame after every update, including the final one
- **Runaway geometry (diagnostic only)** — with nothing declared, the
  advisory heuristic reports an entity outside a global ±1000 box on
  x/y/z that keeps moving away for 0.5 s (e.g. a projectile that is
  never despawned) under `diagnostics`; it never gates. Far-but-static
  level geometry and objects coming in from afar are not flagged.
  Gating bounds come from a declared per-axis `nodes_in_bounds`
  invariant on a selected actor set
- **Frozen world (diagnostic only)** — no movement of any entity (or UI
  change, under `takeover`) over the liveness grace window (default 2 s
  at 60 tps) is reported under `diagnostics` as a possible soft-lock; it
  never gates. With
  `record_digest: true`, a silent streak where the state digest kept
  changing reports "stepping but visually silent" (the sim is running
  while nothing visible moved — presenter layers must write
  Transform/UI to be observable) instead of "soft-lock?"; see
  [Why liveness is time-boxed](../explanation/why-liveness-is-time-boxed.md).
  Phantom
  writes — every frame `Changed<Transform>` fires while the transform
  values stay bit-identical across sampled intervals (a world
  rewriting itself without changing) — defeat the change-streak and are
  caught by a value-hash interval check (30-frame intervals) instead,
  reported once per crossing with a "phantom writes" detail. The
  interval length is a fixed property of the detector — it trades
  detection latency for per-sample cost and is deliberately not
  scenario-configurable. The hash
  covers translation and rotation and scale, so orientation/scale
  animation is genuine change, never phantom; a softer "mostly
  phantom writes" variant fires when ≥90% of interval frames (not
  necessarily all) rewrite bit-identical values, resetting only on a
  genuine value change.
- **Progress heartbeat** (`liveness.progress`) — the
  churning-but-dead complement to frozen world: the frame loop stays
  hot and transforms jitter, but no game-verifiable state evolves over
  the window (default 8 s). Sampled every `sample_s` (default 0.25 s);
  a window is stalled when it churned at every sampled frame while no
  watched channel showed a non-ticker change. Resources that change in
  ≥90% of sampled transitions are tickers (heartbeats, frame counters)
  and are suppressed — the stalled detail names them. Entity/archetype
  counts are recorded for breadth but never count as progress
  evidence: spawn churn is engine bookkeeping, not state evolution.
  Channels: auto mode watches reflected component types plus
  `include_paths` resources (minus `exclude`); markers mode watches
  only the named reflected resources; `off` disables the oracle entirely.
  One design boundary worth reading twice: the zero-config built-in
  battery's auto-mode surface is COUNTS-ONLY — component-type counts,
  not component values. Structural change (spawns, deaths, archetype
  moves) is visible; value mutation on stable structure (an economy
  growing, units repositioning, meters filling) is not. That is why a
  stall gates only when the scenario declares what progress means
  (`markers`, `include_paths`, mode `markers`, or `require_surface`):
  undeclared, the oracle is silent (rules-audit demote), since a
  window where no count moves is
  as often a quiet stretch as a dead game. Declaring
  `include_paths`/`markers` adds VALUE channels (each resource's
  canonical value hash, compared per sample), never a change to the
  game.
  Authored configs are held to a coherent sampling grid:
  `sample_s·tps` must be a whole frame count and `window_s` a whole
  multiple of it (the default config rides along unvalidated and is
  re-quantized coherently instead). When nothing
  game-verifiable is in scope, a scenario that declares
  progress gets the warn-only `progress_surface_empty` note
  (reported, never gating — no escalation knob gates it); an
  undeclared scenario is silent (the built-in battery does not declare
  progress, so a stock game with no reflected game component types
  passes clean). Verdicts require
  at least one complete window, so runs shorter than `window_s` get
  samples but no progress verdict. Per-run samples are exported in the
  report's `progress_samples` series.
- **Panic capture** — crash → Crash (in-process)
- **System errors** (`system_error`) — gating. Bevy ECS systems returning a
  `BevyError` are captured by wrapping the app's fallback error handler
  (`BevyError` + `ErrorContext::System`), naming the failing system as the
  finding target; the original handler (warn/panic/custom/ignore) still runs
  unchanged. Findings aggregate per system and digit-normalized error message.
  The wrapper is installed after plugin build/finish and restored after the run
  (including early returns and unwinds). Existing sub-apps are wrapped with
  their own original handlers preserved, up to 16 worlds; a handler replaced
  later directly on a world, a newly inserted sub-app, or worlds beyond the slot
  cap are not wrapped (disclosed limitation).
- **Vacuity guard** — if no entity with a `Transform` (or, under
  `takeover`, a `UiTransform`) existed at any point during the run,
  a Pass proves nothing; it fails loudly instead (the criterion is
  any-frame, so a game whose entities despawn before the end is not
  flagged)
- **Application exit (`app_exit` / `app_exit_error`)** — the driver
  observes Bevy's `AppExit` message after every settle or recorded
  update and stops updating the app immediately. A clean exit
  (`AppExit::Success`) is the **informational** `app_exit` finding: it
  never gates and never escalates with `strict_warnings`, so the run
  can end early with fewer frames than `duration_s` and a PASS based
  only on the evidence gathered so far. That is an honest incomplete
  window and a false-pass risk: windows, eventually deadlines or
  liveness/progress windows that never elapsed are not judged. An error
  exit (`AppExit::Error(code)`) is the **gating** `app_exit_error`
  finding and stops the same way, preventing a misleading Pass. During
  the `settle_assets` prelude either exit stops before recorded frame 0
  with `settle.outcome: "exited"` and no recorded frames; a clean exit
  stays informational there too while an error exit gates and carries
  the verdict.
- **Log capture** — ERROR → Fail, WARN → informational (unless
  `strict_warnings: true`); lost or unavailable capture makes a
  log/panic-gated run `Inconclusive` (Crash outranks). A log→tracing
  bridge is installed
  alongside the capture subscriber, so events emitted through the
  `log` crate — bevy's B000x hierarchy validators (B0001/B0004...),
  wgpu/naga, asset loaders, any log-crate user — are captured too
  (they are invisible without a bridge: bevy's validators speak
  `log`, not `tracing`). If the bridge loses the write-once `log`
  logger slot to a game-provided backend, the report gains a
  `log_bridge_lost` violation and the run fails closed as
  `Inconclusive` (evidence lost). Every captured log/panic carries
  `phase` ∈ `setup | prelude | run | finalize`; message-less events
  record their formatted field list; dropped events increment
  `capture_lost` and make the run `Inconclusive` (Crash outranks).
- **Log level defense** — while the harness bridge owns the `log`
  logger slot, the `log` max level is harness-owned state for the
  duration of a run: the driver re-asserts it at run start and at
  every tick, overriding any lower level the game set (deliberate
  verbosity curation included — a game that silenced a chatty
  dependency's `log::warn!`s will see them surface as
  informational `log_warn` findings). A one-time foreign
  `log::set_max_level(Off)` thus blinds at most the remainder of the
  tick it lands in; an `Off` re-applied every tick cannot be
  repaired (each tick's tail stays lost) and is detected instead,
  reported as an informational `log_level_tampered` violation whose
  count is the number of tampered ticks.
- **Input delivery trace** — every injected press (bot keys, scripted
  keys, mouse buttons) is checked against the engine channel
  (`ButtonInput<KeyCode>` / `ButtonInput<MouseButton>`, which the
  harness seeds for `MinimalPlugins` apps) after translation on the
  injection frame, via `just_pressed` — the fresh-press signal;
  `pressed` alone survives a mid-frame `clear()`, so it is never
  counted as delivery (the pressed-survivor shape gets its own detail).
  Undelivered presses surface as one informational, never-gating
  `input_undelivered` violation per code, plus the per-frame
  `input_trace` series in the report. The trace names a blind ENGINE
  channel, not game intent: a game reading only raw messages
  legitimately ignores it, and a reader disabled by the game's own
  logic still shows `delivered` on the channel. `consumed_frame` is
  stamped separately from the game-side `InputConsumptionWitness` onto
  the current active, unconsumed press for that code; repeated calls in
  a hold are idempotent and calls after release/expiry or for unknown
  codes remain unresolved. Final-frame presses resolve `delivered` on
  that frame like any other.
- **Unconsumed messages** — informational, never gating,
  always-on: a game-owned `Message` channel the game WRITES but
  nothing READS — dead wiring between systems (the structural
  read walks every initialized schedule's access sets; the
  writer's own implied read bit never acquits). When a blindness
  hides possible consumers (a non-engine observer — engine
  observers like `TransformPlugin`'s parent-validator are exempt
  by system name; a non-driver exclusive system; a read-all
  system; an uninitialized non-driver schedule; masked names in
  the build) the per-channel findings are withheld behind one
  `unconsumed_messages_blind` disclosure memo naming the
  candidates — a disclosed gap, never a silent one.
- **Radio group single selection** (`radio_group_selection`) —
  informational, never gating, **`takeover` feature only** (no-op in
  in-process-only builds where `bevy_ui`/`bevy_ui_widgets` are not
  linked). After the frame settles, a `RadioGroup` ancestor group (or
  sibling `RadioButton` selection group under one parent) with more
  than one `bevy_ui::Checked` button is reported; this catches apps
  that insert the new `Checked` marker without clearing the old one.
  Both new rules require benchmark validation on clean fixtures and
  planted bugs before any promotion to gating.
- **Render liveness** — retired. The informational camera-health
  rule (`render_liveness` violation and report field) was removed
  by the discovery-shrink audit: it never caught a benchmark or
  scenario-level bug, and structural camera checks cannot see
  pixels anyway. The `render`/`screen` features are quarantined
  (non-default, opt-in, scheduled only, never in the battery or
  required path). `render` survives as a dependency gate only: its
  render-sub-app presence probe
  (`capture_rig::render_sub_app_present`) lets GPU-reading
  consumers such as authored captures attach only when a render
  pipeline exists ("not evaluated", never "healthy"); see the
  [headless-CI how-to](../how-to/headless-ci-gpu.md) for the
  capture-path boundary.
## Compatibility

Targets Bevy 0.20.

## Keeping this reference current

These pages document the shipped grammar, not a plan. Two
disciplines keep them from drifting:

- The scenario reference carries an **applies-to stamp**; update the
  stamp — and the page — in the same PR that changes the behavior it
  documents, the same rule the changelog follows. A released rule
  whose documented example no longer loads is a bug.
- Every strict JSON example in these pages is **parsed and
  validated against the current grammar** by a CI test
  (`doc_examples`), so prose examples cannot rot silently. Mark a
  fence that is illustrative-only with `<!-- doc-lint: skip -->` and
  one that teaches a load rejection with
  `<!-- doc-lint: rejected -->` (renders unchanged in markdown).
  Quoted failure texts are not machine-checked; keep them short and
  grep-distinctive so drift is easy to spot.
