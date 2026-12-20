# Scenario (JSON schema)

> Applies to: bevy_playtest 0.37.x on Bevy 0.20. Update this
> stamp — and the page — in the same PR that changes the behavior
> it documents.

The full grammar for scenario files, the behavior of the two
scripted-input families, and every class of load-time rejection.

<!-- doc-lint: skip — the annotated grammar sketch below is
     illustrative: field alternatives make it non-JSON on purpose -->
```json
{
  "name": "string",              // [A-Za-z0-9_-] only (used in report file names)
  "preset": "string",            // optional: name of a parameter bundle (see Parameterization)
  "params": {                    // optional: declared parameters (see Parameterization)
    "key": <any JSON value>      // values substituted into {{key}} tokens
  },
  "bot": {                       // the SINGLE-BOT form (see `bots` for the
                                  // co-op alternative — the two are mutually
                                  // exclusive; declaring both rejects)
    "type": "scripted" | "explorer",
    "seed": number,               // default 42
    "key_presses": [              // scripted needs this or another input list
      { "frame": number, "key": "string", "hold_frames": number }
    ],
    "mouse_clicks": [             // optional; scripted clicks, any bot type
      { "frame": number,
        "x": number, "y": number,  // OPTIONAL: absent pair = click IN PLACE at
                                   // the current cursor position (no cursor
                                   // events — real-OS parity; see below).
                                   // Present pair = legacy teleport: cursor
                                   // jumps to (x,y), synthesizing a frame
                                   // delta that is disclosed in the report as
                                   // an informational `cursor_teleport` finding
        "button": "left" | "right" | "middle" | "back" | "forward",
        "hold_frames": number }   // default 1
    ],
    "mouse_motion": [             // optional; scripted motion, any bot type
      { "frame": number, "dx": number, "dy": number,
        "repeat_frames": number } // default 1; net deltas per frame
      // OR a steering form (compiled to raw deltas at load):
      { "frame": number,
        "turn_to": { "yaw_radians": number,
                     "radians_per_pixel": number },
        "repeat_frames": number }
      { "frame": number,
        "aim_at_point": { "from": [x, z], "to": [x, z],
                          "yaw_zero_radians": number,
                          "radians_per_pixel": number },
        "repeat_frames": number }
    ],
    "mouse_scrolls": [             // optional; scripted scroll wheel, any bot type
      { "frame": number,          // fires ONCE on this exact frame
        "x": number, "y": number,    // optional cursor position (both or neither)
        "dx": number, "dy": number,  // wheel deltas; "dy" positive = up (winit)
        "unit": "line" | "pixel" }   // default "line" (mouse notches)
    ],
    "gamepad_connects": [           // optional; scripted gamepad connect, any bot type
      { "frame": number,           // pad materializes in PreUpdate frame+1
        "name": string,           // default "bevy-playtest pad"
        "vendor_id": number, "product_id": number } // optional USB ids
    ],
    "gamepad_buttons": [           // optional; scripted pad buttons (drive pad 0)
      { "frame": number,           // must be > the first connect frame
        "button": "south" | "east" | "north" | "west" | "c" | "z" |
          "left_trigger" | "left_trigger2" | "right_trigger" |
          "right_trigger2" | "select" | "start" | "mode" |
          "left_thumb" | "right_thumb" | "dpad_up" | "dpad_down" |
          "dpad_left" | "dpad_right",
        "hold_frames": number }    // default 1; digital 1.0/0.0 writes
    ],
    "gamepad_axes": [              // optional; scripted pad axes (drive pad 0)
      { "frame": number,           // must be > the first connect frame
        "axis": "left_stick_x" | "left_stick_y" | "left_z" |
          "right_stick_x" | "right_stick_y" | "right_z",
        "value": number }          // raw analog value, -1.0..=1.0
    ],
    "raw_surface": {              // optional; read by explorer
      "keys": ["KeyW", "ArrowLeft"],       // optional; omitted keeps code/bound/blind tiers
      "mouse_buttons": ["Left", "Right"],  // default: all three primary buttons
      "pads": ["south", "left_stick_x"]    // optional (see below)
    },
    "policy": "scheduler" | "learned", // optional; explorer only, default scheduler
                                       // (learned is opt-in; non-explorer rejects)
    "passive": true               // optional, any bot: emit NO inputs — intentional
                                   // observe-only run; permits the empty input lists
                                   // (which otherwise reject) and rejects any declared
                                   // inputs alongside it
  },
  "bots": [                       // the CO-OP form: one entry per scripted player,
                                   // each a full bot object (same shape as `bot`)
                                   // with its OWN keyboard timeline. v1: entries
                                   // must be scripted with keyboard-only
                                   // input; other rejections name the entry index
                                   // (see "Multi-bot scenarios")
  ],
  "tps": number,                  // default 60; range 1..=1000
  "simulated_time": boolean,      // default true
  "single_threaded": boolean,      // default true
  "strict_warnings": boolean,     // default false
  "duration_s": number,           // default 15.0; max 3600
  "verify_replay": boolean,       // default false; needs single_threaded. In-process runs two passes in one process; under the takeover a fresh subprocess is pass B. The report discloses whether it actually ran: see `replay_verified` in the report reference
  "ensure": {                    // optional: world-state seeding (see the
    "entries": [                 // ensure section at the bottom)
      { "name": "string", "op": { "spawn" | "resource" | "patch": ... } }
    ]
  },
  "record_digest": boolean,       // default false; record per-frame broadened state digest
  "snapshot_replay": boolean,     // default false; opt-in verified DynamicWorld snapshot replay (explorer archive path; unreflected/unsafe cases fall back to input replay; non-explorer is a no-op)
  "schedule_shuffle_seed": 1,     // optional deterministic ScheduleBuildSettings::shuffle_seed for every schedule; needs single_threaded
  "order_fragility": {            // optional canonical-vs-shuffled comparison (informational oracle)
    "seeds": [1]                  // default [1]; non-empty, unique, max 32; needs single_threaded + simulated_time
  },
  "settle_assets": boolean,       // default false; opt-in replay-settle prelude (see
                                  // "Settle prelude" below): an unrecorded
                                  // pre-frame-0 phase of zero-delta updates until
                                  // the game marks `PlaytestSettleReady`; needs
                                  // simulated_time
  "settle_deadline_s": number,    // optional; default 30 when settle_assets is
                                  // true; hard-rejected when settle_assets is
                                  // false, non-finite, <= 0, or above 300
  "invariants": [
    {
      "name": "string",
      "rule": "nodes_in_bounds",
      "min_x": number, "max_x": number,
      "min_y": number, "max_y": number,
      "min_z": number, "max_z": number
    },
    {
      "name": "string",
      "rule": "component_check",     // authored-intent oracle
      "target_selector": { "with_component": { "name": "Camera3d" } },
      "path": "translation.z",      // reflect path to a numeric leaf
      "check": "gt",                // lt | le | gt | ge | equals | ne
      "value": number,               // threshold
      "eventually_s": number        // optional: deadline (seconds)
    },
    {
      "name": "string",
      "rule": "resource_check",      // authored intent on a game-wide resource
      "resource": "Scoreboard",      // registered reflected resource type
      "path": "home",                // reflect path to a numeric leaf
      "check": "ge",                 // lt | le | gt | ge | equals | ne
      "value": 0,                    // threshold
      "eventually_s": 3.0            // optional: deadline (seconds)
    },
    {
      "name": "string",
      "rule": "stagnant_resource",   // rate-form livelock catcher
      "resource": "Scoreboard",      // watched resource type
      "path": "home",                // watched leaf: must CHANGE within window_s
      "driver_resource": "MatchClock", // optional: defaults to resource
      "driver_path": "elapsed_s",     // driver leaf: must strictly advance
      "window_s": 300.0,              // max DRIVER-LEAF units the watched leaf may
                                      //  stay constant (NOT seconds unless the driver
                                      //  counts seconds — the budget is consumed in
                                      //  the driver's own unit)
      "driver_units_per_second": 20.0 // optional: driver rate, enables load-time
                                      //  fit validation (window/rate must fit the run)
    },
    {
      "name": "string",
      "rule": "growing_since",       // L4 temporal leaf operator: soft-lock signature
      "resource": "Queue",           // watched reflected resource
      "path": "depth",               // watched leaf: must not RISE-AND-HOLD past window_s
      "window_s": 10.0,              // max DRIVER-LEAF advance the elevated episode
                                      //  may soak before the backlog is a finding
                                      //  (REQUIRED — no instant-fire form)
      "tolerance": 0.5               // optional: jitter guard above the observed baseline
    },
    {
      "name": "string",
      "rule": "response",            // L4 temporal leaf operator: unserviced demand
      "resource": "Heat",
      "path": "level",               // rises above arm_above → game must drop it by `drop`
      "arm_above": 3.0,              // arming threshold (REQUIRED, finite)
      "drop": 2.0,                   // servicing fall (REQUIRED, > 0)
      "window_s": 5.0                // driver advance the game gets to service it
    },
    {
      "name": "string",
      "rule": "stays",               // L4 temporal leaf operator: predicate flip
      "resource": "Health",
      "path": "current",             // once `check value` is true it must STAY true
      "check": "le",                 // lt | le | gt | ge ONLY (equals/ne reject: no band)
      "value": 10.0,
      "window_s": 10.0               // full-window survival fulfills; escape is a finding
    },
    {
      "name": "string",
      "rule": "declared_reset",      // L4 temporal leaf operator: reset restore
      "resource": "Session",
      "path": "depth",               // state that must restore after the signal
      "signal_path": "restarts",     // the game's own reset declaration (monotonic
                                      //  counter on the SAME resource; must differ
                                      //  from `path`)
      "restore_to": 0.0,             // REQUIRED: the restored level
      "window_s": 5.0                // driver advance the game gets to restore
    },
    {
      "name": "string",
      "rule": "action_effect",       // causal claim: injected input → world change
      "action": {"kind": "key", "code": "space", "frame": 120},
                                     // "key" (key_presses) | "mouse_button"
                                     //  (mouse_clicks); MUST match exactly one
                                     //  authored injection (kind/code/frame)
      "scoped_to": {"with_component": {"name": "Racer"}},
                                     // REQUIRED, with_component only; entities
                                     //  matching AT the action frame are obligated
      "observable": {                // REQUIRED; three forms (kind-tagged):
        // {"kind": "leaf", "leaf": "translation.x",
        //  "direction": "increasing|decreasing"}     — numeric reflect-path
        //  leaf, resolved via the tracks three-tier chain, net delta sign
        // {"kind": "vector", "vector": [1.0, 0.0, 0.0],
        //  "min_advancement": 2.5}    — settled GlobalTransform displacement
        // dotted with the vector; optional min_advancement (a negative
        // rejects; an explicit 0 composes with the strict-inequality
        // check as "any strictly positive movement" — the default)
        // {"kind": "region", "region": {"center": [...], "half_extents": [...]},
        //  "approach": "toward|away"} — distance-to-CENTER trajectory
      },
      "window_s": 1.0,               // REQUIRED: driver-leaf width of the
                                      //  obligation window opening at the action
                                      //  frame (frame-clock seconds by default)
      "ambient": "subtract",        // optional; declares ambient-drift correction
      "ambient_reference": {"with_component": {"name": "Scenery"}},
                                     // REQUIRED iff ambient == "subtract";
                                      //  the drift reference population (bound
                                      //  at the action frame, NET of the obligated)
      "driver_resource": "Clock", "driver_path": "ticks",
                                      // optional driver triple (both halves or
                                      //  neither; frame clock in seconds default)
      "driver_units_per_second": 20.0 // optional rate for load-time window-fit
    },
    {
      "name": "string",
      "rule": "dangling_entity_ref", // lifecycle claim: game components'
                                      //  Entity references must point at LIVE
                                      //  entities. Name-only — NO knobs: the
                                      //  registry is the selection (every
                                      //  registered game component with reflect
                                      //  data is swept every frame, post-update).
                                      //  A reference to a despawned entity
                                      //  (the vanished-projectile class) is a
                                      //  state bug the MOMENT it exists — not an
                                      //  episode, so there is no window to size.
                                      //  Engine components (bevy::/bevy_ prefixed
                                      //  types — ChildOf hierarchy state) and
                                      //  harness types are exempt by doctrine;
                                      //  Entity::PLACEHOLDER never counts
                                      //  (bevy_ecs-0.20.1 src/entity/mod.rs:529).
                                      //  GATING findings; a run whose sweep never
                                      //  judged one reflected component instance
                                      //  gets a gating vacuous_invariant finding
    }
  ],
  "oracles": ["string"],          // rejected: oracle selection not implemented
  "liveness": {
    "mode": "real_time",          // "off" rejected: not implemented
    "timeout_s": number,          // default 2.0; must span at least one frame
    "progress": {                 // progress-heartbeat liveness oracle
      "mode": "auto",             // "auto" | "markers" | "off" (default auto)
      "markers": ["string"],      // markers: named reflected resources (watched by hashed value)
      "include_paths": ["string"],// auto mode: extra reflected resources to watch;
                                   //  entries ending in "::" are path prefixes matching
                                   //  all resources under that module path
      "exclude": ["string"],      // auto mode: paths to ignore
      "window_s": number,         // default 8.0; verdict horizon — at authored
                                   //  configs must be a whole multiple of sample_s
                                   //  and sample_s a whole number of frames
      "sample_s": number,         // default 0.25; sampling cadence (whole frames)
      "require_surface": false    // empty verifiable surface → Fail (see below)
    }                             // a stall gates (stalled_progress) only when markers,
                                   //  include_paths, mode "markers" or require_surface
                                   //  declare progress; otherwise it is the informational
                                   //  stalled_progress_advisory. Likewise an empty surface
                                   //  in an undeclared, non-strict scenario folds into
                                   //  stalled_progress_advisory instead of
                                   //  progress_surface_empty
  }
}
```

Key names accept `KeyCode` spellings (`ArrowLeft`, `KeyW`) or lowercase
shortcuts (`left`, `w`); unknown names are rejected at load with a
did-you-mean suggestion. Mouse buttons accept the same tolerance
(`Left`, `left`); valid buttons are `left`, `right`, `middle`, `back`,
`forward`.

## Paths to numeric leaves

`component_check` and `resource_check` read a numeric leaf through
`path`; `stagnant_resource` reads two — the watched `path` and the
driver `driver_path`; the temporal leaf operators
(`growing_since`/`response`/`stays`) read the watched `path` (plus
the driver when declared), and `declared_reset` reads two on the
SAME resource — the watched `path` and `signal_path` (the reset
declaration leaf; must differ from `path`); `tracks` reads two
ENTITY-side leaves, `leader_path` and `follower_path`, resolved
per entity via a three-tier chain: the selector component first
(a marker's own reflect data is tried before any fallback), then
the entity's `Transform`, then the entity's `GlobalTransform` —
the composed axis reachable as `0.translation.x` through the
tuple-struct descent WITHOUT an entity-wide `GlobalTransform`
selector, so the pile self-pair can be authored with both
selectors naming the sprite marker (the follower set stays
sprite-scoped; an entity-wide composed-axis selector sweeps every
bystander — parked cameras, props, backgrounds — into the
follower set and fires by construction).
A path is a
`bevy_reflect` path: field names, nested fields, and index
accesses, composed freely.

| Construct | Spelling | Example |
|---|---|---|
| Named field | `coins` | `"path": "coins"` |
| Nested field | `wallet.coins` | `"path": "wallet.coins"` |
| Array / list index | `score[0]` | `"path": "score[0]"` |
| Tuple-struct index | `0` or `.0` | `"path": "0"` |

Arrays and lists use bracket syntax. Scoreboards are the classic
case — `[u32; 2]` or `Vec<u32>`, not scalar fields — so the
home-score leaf of a `score` array is `score[0]`, never `score.0`:

```json
{
  "name": "score-home-nonneg",
  "rule": "resource_check",
  "resource": "MatchClock",
  "path": "score[0]",
  "check": "ge",
  "value": 0
}
```

Dot-indexing an array fails at evaluation — the tuple-access
grammar is the wrong tool for an array, and bevy_reflect says so in
its own words: `path 'score.0' does not resolve on this component:
Error accessing element with '.0' access(offset 6): Expected index
access to access a tuple, found a array instead.` Bracket-indexing
past the end fails equally loudly (`[5]` on a two-element array:
`The array accessed doesn't have index '5'`).

Newtype-style resources (`pub struct Coins(u64)`) are tuple structs
and take a bare index — `"path": "0"`, with the leading dot optional
(`".0"` is the same path).

Two limits of the bevy_reflect 0.20 path grammar: there is **no map
key access** (an `Access` is a field name or an index — HashMap
leaves are unreachable), and resolution errors always say
"component" even for a `resource` or `driver_resource` field (the
message formatter is shared by all three). An unknown or ambiguous
name reads the same either way:

```
unknown component 'Time' — not registered in this game's TypeRegistry
(components need #[derive(Reflect)] and App::register_type, or the name must be
the full registered type path)
```

Resolution accepts a full registered type path, or a final-segment
short name when it is unambiguous; a short name matching several
registered types rejects listing the candidates. One consequence
worth knowing in advance: with the engine clocks registered (any
app running `TimePlugin`), the bare name `Time` does **not** match
anything — use the full paths in [Engine clock drivers](#engine-clock-drivers)
below.

## Engine clock drivers

The rate-form `stagnant_resource` rule is usually driven by the
game's own clock — a match clock, turn counter, or day counter in
the game's own units (see the `stagnant_resource` bullet under
[Invariants](#invariants)). When the game has no such clock, the
engine's clocks work: every app running `TimePlugin` has
`Time<Virtual>`, `Time<Real>`, and `Time<Fixed>` inserted and
registered. Their registered paths spell the **definition modules**
of bevy_time, not the crate-root re-exports (`bevy_time::Time<...>`
fails as unknown):

| Registered path | Driver leaf | Units |
|---|---|---|
| `bevy_time::time::Time<bevy_time::virt::Virtual>` | `elapsed_secs_f64` | seconds of virtual time; pauses with `Time::<Virtual>::pause()`, honors `set_relative_speed` |
| `bevy_time::time::Time<bevy_time::real::Real>` | `elapsed_secs_f64` | seconds of wall time; never pauses |
| `bevy_time::time::Time<bevy_time::fixed::Fixed>` | `elapsed_secs_f64` | seconds of fixed-timestep sim time; advances in timestep quanta |

Driving on the engine clock looks like:

```json
{
  "name": "score-not-stagnant",
  "rule": "stagnant_resource",
  "resource": "MatchClock",
  "path": "score[0]",
  "driver_resource": "bevy_time::time::Time<bevy_time::virt::Virtual>",
  "driver_path": "elapsed_secs_f64",
  "window_s": 10.0
}
```

There is deliberately **no shorthand** for these paths. A
`"driver": "virtual_clock"` alias would hide *which* clock is
driven, and the rate is the semantics: Virtual pauses, Real does
not, Fixed steps in quanta. Games that *do* have their own clock
should drive on it — it encodes the game's time domain, and the
driver vocabulary stays uniform.

Paths that cannot reach a numeric leaf at all are covered next: some
std types reflect as opaque values.

## Opaque leaves: the Duration trap

Not every numeric-looking field is reachable. `core::time::Duration`
reflects as an **opaque** value — no fields, no subpaths — so
`Time.elapsed`, `Stopwatch.elapsed`, `Timer.stopwatch.elapsed` and
`Timer.duration` all fail with:

```
path 'elapsed' resolves to non-numeric type 'core::time::Duration'
— checks over this resource compare numeric leaves only
```

(the noun in the quoted message reads `resource` or `component`
depending on which kind of target the invariant watches)

The workaround is built into bevy_time: `Time` carries a redundant
float twin of its elapsed time (`elapsed_secs_f64` — the field
behind the driver leaf in the table above). `Stopwatch`-based types
have no such twin; if a timer must be watched or driven, watch a
cumulative float elsewhere (the game's own clock), or add a
reflected `elapsed_s: f32` twin.

A related hazard when choosing a driver leaf: a **repeating**
timer's remaining time sawtooths — down to zero, snap back to
duration, again. A sawtooth is not a strictly-advancing value; the
window machinery treats a retreating driver as a window reset every
cycle (by design — seek/replay must not accumulate budget). What
makes a good driver leaf:

1. **Numeric** — f32/f64 or any integer width (widened to f64).
2. **Strictly advancing while the game runs** — cumulative
   elapsed, turn counters, tick counts. Never a wrapped, repeating
   or clamped value (`elapsed_wrapped`, repeating-timer remaining).
3. **Freezing when the game freezes** — pausing the clock pauses
   the stagnation budget; a paused game must not be called
   stagnant. This is the load-bearing liveness property.
4. **In the game's own time domain if the game has one** — the
   author budgets `window_s` in the driver's units (next section).

## Window units: `window_s` is measured in the driver's own units

The stagnation budget is consumed by the driver leaf's own advance,
in the driver's own units — never converted through `tps`. The
authoring question is always "how much **driver advance** may pass
without the watched leaf changing?", and the wall-clock duration of
the window is an emergent property:
`wall_seconds ≈ window_s / driver_advance_per_wall_second`.

Load validation checks `window_s` as a positive, finite number.
When the scenario declares the driver's rate
(`driver_units_per_second` — the scale-annotating field), the
loader additionally checks the window's *wall cost*: a window
larger than what the run can deliver (`window_s /
driver_units_per_second > duration_s`) rejects at load with the
rate quoted in the error, so the author learns the mismatch
before paying for a run. Without a declared rate the default
frame-clock driver is seconds by definition (1 unit/s), so the
same fit check applies directly: a `window_s` at or above the
run's `duration_s` (checked strictly greater, so a window equal
to the full run stays accepted — fly-by controls pin this shape:
a judged episode approaches but, by the grace and frame budget,
never exactly reaches a full-run span) rejects at load for the
soak-family rules (`pairwise_separation`,
`derived_transform_consistency`, `forbidden_region` (when
`window_s` is declared — the instant-fire form has no soak to
fit), `entity_containment` (same instant-form exemption),
`tracks` (same instant-form exemption),
`entity_stagnation`, and the four temporal leaf operators
`growing_since`/`response`/`stays`/`declared_reset`, whose
`window_s` is always required). Otherwise the recorder would
silently discard every episode as sub-soak — a run that proves
nothing, reported as Pass. For `derived_transform_consistency`
the check compounds with `grace_frames`: episodes accrue span
only on judged (post-grace) frames, so a window longer than the
post-grace remainder of the run rejects too — the grace would eat
the only frames that could have accrued the span.

Three scales, worked:

**1:1 clock.** Driving on `Time<Virtual>.elapsed_secs_f64` at
default settings, driver units are seconds. `window_s: 10.0` means
"no change for 10 seconds of virtual time", costing ~10 wall
seconds per full window at relative speed 1.0.

**Accelerated clock.** A match clock advanced 18× faster than wall
time, with a driver leaf `minutes` counting in-game minutes:

```json
{
  "name": "home-score-not-stagnant",
  "rule": "stagnant_resource",
  "resource": "MatchClock",
  "path": "score[0]",
  "driver_path": "minutes",
  "window_s": 5.0
}
```

`window_s: 5.0` here means "no score change for 5 **in-game
minutes**" — roughly 16.7 wall seconds at 18×. The firing report
quotes the budget in driver units:
`MatchClock.score[0] stayed 0.000 for 5.000 of driver advance on
MatchClock.minutes`. Written the other way — thinking seconds —
`window_s: 30.0` would grant 30 in-game minutes, six times the
grace the author meant.

**Slow tick counter.** A tick resource advancing once per 1/20 s of
game time:

```json
{
  "name": "economy-not-stagnant",
  "rule": "stagnant_resource",
  "resource": "Economy",
  "path": "gold",
  "driver_resource": "TickCount",
  "driver_path": "ticks",
  "window_s": 200.0
}
```

`window_s: 200.0` means "no gold change for 200 **ticks**" — 10
seconds of game time at 20 ticks per second. Ticks-per-second never
appears in the JSON, so the conversion is the author's: "~10 seconds
of grace" → 10 / 0.05 = 200 ticks. Written the other way — thinking
seconds, writing `10.0` — the window would grant half a second and
fire constantly. Converting intent into driver units is the whole
exercise; the harness never converts for you. Declare
`driver_units_per_second: 20` on this invariant and the loader does
the arithmetic for you: 200 ticks at 20/s costs ~10 wall seconds,
and a 4-second run rejects the window at load citing the declared
rate instead of silently starving the window mid-run. An undeclared
rate is audited at run time instead: if the run ends with the window
never fully elapsing, the report carries a `window_unelapsed`
informational note ("the check was unjudgeable") rather than
guessing a verdict.

## The explorer bot (`bot.type: "explorer"`)

The explorer is the default bot of the built-in battery. It drives input
through the action queue, observes the game's reaction to each action,
and picks what to try next on the current screen:

- **Evidence tiers**, strongest first: `declared` (authored
  `raw_surface`, input-manager bindings, UI widgets and pointer
  observers), `code` (keys, chords and pads named in the game's sources),
  `learned` (click archetypes that already reacted earlier in the run),
  `hittable` (laid-out UI nodes and on-screen sprites/meshes nothing
  declared) and `blind` (common prior keys, and clicks anywhere).
- **Policy:** every candidate on a screen is tried once, strongest
  evidence first. A candidate that did not react earns one bounded
  search (spread aim points, a double click, or a longer hold); reacted
  candidates are revisited and reacted keys are combined into chords.
  Candidates that exhausted their search without reacting are demoted
  behind the blind tier on later screens. Gamepad candidates get a
  one-time connect and are promoted early when nothing else reacts.
- **Declared surface:** an authored `raw_surface.keys` is the whole key
  surface (no code or blind keys). A `raw_surface` that omits `keys`
  narrows only the mouse buttons; omitting `pads` keeps scanned/bound
  pads, an explicit list (even empty) narrows them.
- **Policy:** `bot.policy` selects the action-selection policy.
  `"scheduler"` (default) is the fixed evidence-ranked scheduler above,
  unchanged. `"learned"` opts into the deterministic fixed-point tabular
  novelty policy: policy state is the archive place signature minus the
  action-scoped resource-change component (state config + screen +
  quantized content digest, 32-unit cell); only ReactionDetector-
  attributed reactions earn `1/sqrt(1 + decayed_visits)` novelty reward
  (fixed-point exponential decay over 300 frames); evidence tiers are
  optimistic priors and untried `(state, action)` pairs are prioritized;
  counts drive Q + UCB selection with deterministic closing; the table
  is bounded (4096 entries, least-visited eviction); the run seed only
  drives deterministic tie-breaking. Non-explorer bots reject an
  explicit non-default policy. The scheduler path is byte-identical.
- **Report:** the run carries a `coverage` block (places reached,
  candidates seen/tried/reacted/never-tried overall and per evidence
  tier, and a bounded sorted never-tried key sample) and an `archive`
  block (place signatures seen/archived); learned runs also carry a
  `learned` block (policy config constants, states seen/visited/repeated,
  actions selected, candidates tried, updates, attributed reactions,
  table entries, evictions). `frozen_world` becomes honest
  about idle menus: while the explorer still has untried candidates on
  the current surface, its input produced a reaction within the last
  300 frames, or it is still actively emitting probes after exhausting
  the surface's first pass, a visually-silent world reports the
  informational `frozen_world_idle` advisory ("idle with N untried
  candidate(s) — waiting for input?" or a recent-reaction/still-probing
  variant, escalated by `strict_warnings`) instead of the gating
  `frozen_world` soft-lock. Continued probing is bounded to twice the
  grace window (1800 silent frames at the 900-frame battery grace, above
  the clean mines benchmark's longest ~1286-frame inert-probe lull and
  well before its 5000-frame budget). Once every candidate is tried, no
  recent input reaction exists, and either the explorer has stopped
  probing or that bound expires, the gating `frozen_world` finding
  applies; other bots keep the legacy gating behavior.

## Parameterization (`params`, `preset`, external layer)

Scenario files take parameters. A document declares a `params` map
(string keys, any JSON values) and optionally a `preset` name, and
writes `{{key}}` tokens in any string slot of the document —
including nested invariant arms, bot arms, and array elements:

<!-- doc-lint: skip — pre-substitution template: the {{token}} slots
     expand to typed values before the strict schema runs; the
     strict-parse lint would see a string seed where the expansion
     yields a number -->
```json
{
  "preset": "spatial_bracket",
  "params": { "member_seed": 11, "crowd": 5 },
  "name": "member-3",
  "bot": { "type": "explorer", "seed": "{{member_seed}}" },
  "invariants": [
    { "name": "dense-crowd", "rule": "occupancy_cap",
      "radius": 1.5, "cap": "{{crowd}}" }
  ]
}
```

Substitution happens at the RAW-JSON level, before the strict
schema ever parses the file: the document is read as a JSON tree,
the parameter layers are merged, every token is substituted, and
the POST-substitution tree hits the strict schema. That ordering is
the whole power and the whole safety claim:

- **Power**: any JSON value slot takes a parameter — a number, a
  bool, a string, an array element. `"seed": "{{member_seed}}"` with
  `"member_seed": 11` yields the NUMBER `11`, not the string.
  (A string that IS exactly one `{{key}}` splices the value
  node-wise; a token embedded in a longer string interpolates text:
  strings bare, numbers/bools/null their literal, flat arrays of
  those scalars comma-joined. Nested objects do not embed and
  reject loudly — use the whole-string form.)
- **Safety**: substitution can never widen the accepted-document
  boundary. Whatever a template expands to rejects exactly as if the
  author had written the expanded value by hand — unknown fields,
  bad ranges, everything. A token in an object KEY position is
  ignored (keys are structure, not value slots); single braces and
  dangling `{{` pass through as literal authored text.

**Layers** (lowest first; per-key shallow merge, higher layer wins
a key outright):

1. The named `preset`'s bundle.
2. The document's own `params`.
3. The external layer: `BEVY_PLAYTEST_PARAMS` on the child process
   (written by the battery parent's
   `BatteryConfig::params_override`, or by hand), a strict JSON
   object `{"preset": ..., "params": {...}, "bot_overrides":
   {...}}`. A malformed value is a config error (exit 3), never a
   silently ignored layer. Preset NAME resolution: only one bundle
   contributes — the external layer's `preset` choice wins a
   contested name.

**Presets** are parameter bundles only — never rule or bot fields —
so the expanded document is ordinary scenario JSON and every strict
rejection still applies. The crate ships two built-in genre seeds:
`spatial_bracket` (coincident-body bracket pair for arcade/spatial
games: `clean_min_distance`, `firing_min_distance`,
`pair_soak_seconds`) and `crowd_density` (local-density bracket
for tycoon/park sims: `crowd_radius`, `crowd_cap`,
`crowd_soak_seconds`). A game registers its own via
`bevy_playtest::params::register_preset` — idempotent per name,
called from `PlaytestPlugin::build` (which runs before any scenario
loads). Using part of a bundle is the designed use: preset keys are
exempt from the unused-parameter guard, and the full adopted
bundle still appears in the report.

**`bot_overrides`** (external layer only) adjust the bot after
deserialization, arm-level and typed: `seed`,
`passive` (an input-free observational run — the passive-stall bug
class is invisible under active input), and `policy` (`"scheduler"` or
`"learned"`, validated like the scenario field — non-explorer bots
reject a non-default policy). Precedence, high
to low: `BEVY_PLAYTEST_SEED` (the takeover-level repro knob), the
external `bot_overrides`, then the scenario's own `bot` fields.

**Anti-false-confidence, both directions.** Parameterization
rejects loudly at load rather than silently misconfiguring a run:

- a `{{token}}` naming a missing key,
- a document-DECLARED parameter that substitutes nowhere (the
  authoring typo guard, the mirror image of `deny_unknown_fields`
  — a parameter believed to configure the run when it configured
  nothing is exactly the believed-X-ran failure),
- an unknown preset name (the error lists every known name),
- `preset`/`params` of the wrong JSON type,
- an embedded nested-object or nested-array token.

And it **discloses**: a parameterized run's report carries
`effective_params` — the merged parameters with per-key layer
provenance (`preset`/`scenario`/`external`), the preset name, and
applied `bot_overrides` verbatim — so the run is reproducible from
its own report, no scenario file or invocation needed. Plain runs
omit the block; absence means "not parameterized", never "empty
parameters".

## Multi-bot scenarios (`bots`)

`bot` is the single-player form: ONE scripted player, one keyboard
or scripted timeline. `bots` is the co-op form: each entry is a full
bot object (the same shape as `bot`) driving its OWN keyboard
timeline — independent frame indices, no cross-bot arbitration.
Two players can press the same key in the same frame: each hold
emits its own Pressed/Released pair onto the one merged
`KeyboardInput` stream, in author (entry-index) order — exactly
like two people sharing one keyboard.

The two fields are MUTUALLY EXCLUSIVE and validated at load:

- Declaring BOTH a `bot` and a non-empty `bots` rejects.
- Declaring NEITHER rejects (`bots: []` counts as absent — an
  empty fleet is not a fleet).
- A non-empty `bots` list with no `bot` is the multi-bot run.
- A `bot` alone is exactly today's behavior, byte-identical.

v1 restricts `bots` entries: each must be a `scripted`
bot with keyboard-only input — no `mouse_clicks`, no
`mouse_motion`, no `mouse_scrolls`, no explorer. (Scripted mouse/motion remain single-owner.) Violations reject at load NAMING THE ENTRY INDEX
(`bots entry 1: ...`). `seed` on a bots entry parses but is inert in
v1 (a keyboard-only fleet runs fixed authored timelines, so the seed has
no bot-side effect), and Bot-level linters (overrides, seeds, sweeps) apply
to EVERY effective bot uniformly; failure minimization (`minimize`)
REJECTS multi-bot scenarios loudly rather than collapsing the fleet
into a single-bot forgery — restate the minimized failure as a
single-bot scenario.

## Rejection at load

Two distinct error classes, at different stages:

- **Unknown fields** (any misspelled or never-implemented knob, including
  once-documented-in-planning names like `persona`, `actuator`, `inputs`,
  `agent_target`, or gamepad/wheel surface knobs) fail deserialization
  immediately with a serde unknown-field error naming the offender.
- **Known-but-unimplemented fields** parse, then reject at validation
  with `NotImplemented`: `after_s`, `before_s`,
  `eventually_s` (except on `component_check` and `resource_check`,
  where it is supported),
  `oracles` selection,
  `liveness.mode: "off"`
  ([Scenario-authored captures](#scenario-authored-captures-captures-the-walkthrough-build)
  explains it and the capture trigger forms).
  A build without the `screen` feature instead REJECTS
  any `captures` list outright with `Rejected` (the engine is
  compiled out; parsed captures would never fire).
  Unknown rule values
  (e.g. `custom`) and unknown bot types (e.g. `pursuit`, `replay`) fail
  deserialization naming the offender. Rule-scoped reserved fields
  reject with `Rejected` naming the invariant: the resource vocabulary
  (`resource`, `window_s`, `driver_resource`, `driver_path`) is
  meaningful only on `resource_check` / `stagnant_resource`
  (`window_s`/`driver_*` also on `pairwise_separation`,
  `derived_transform_consistency`, `forbidden_region`,
  `entity_containment`, and `tracks`, and —
  as the `driver`/`resource` discriminator — `entity_stagnation`),
  and on the temporal leaf operators
  (`growing_since`/`response`/`stays`/`declared_reset`, where
  `window_s` is required and the driver defaults to the frame
  clock), and on `action_effect` (where `window_s` is required
  too — the obligation horizon; the driver triple follows the
  same both-halves-or-neither grammar), and
  binding any of it to `component_check` or `nodes_in_bounds` fails
  at load — a silently-ignored `window_s` on a component check
  would masquerade as a temporal bound that never existed. The
  spawn vocabulary extends the same doctrine:
  `min_distance_from`/`spawn_only` are meaningful only on
  `spawn_safety`, `min_distance` it shares with
  `pairwise_separation` (required there, required here), and
  `window_s`/`driver_*` never on it — an `all` target_selector
  there rejects too (the judged
  archetype must be named; `min_distance_from` is the side that
  may go `all`). Blank
  string fields (`path`, `driver_path`, `driver_resource`,
  `resource`) reject at load too: a blank reflect path resolves the
  resource root, never a numeric leaf.
- **Invalid values** reject with specific `Rejected` errors:
  `tps` outside 1..=1000; `duration_s` non-finite, ≤ 0, or > 3600;
  total ticks (`duration_s × tps`) > 10,000,000; simulated-time frame
  duration > 0.250 s (i.e. `tps` < 5 — `Time<Virtual>`'s max_delta
  clamp would silently distort dt); `liveness.timeout_s` non-finite,
  ≤ 0, or shorter than one frame at the scenario's `tps`; authored
  `liveness.progress` mis-sizing (window ≥ `duration_s`, sampling slower
  than one frame, sampling ≥ window, non-finite/negative values,
  `markers` mode with an empty marker list — the default progress
  config is exempt from the duration-coupled checks so it can ride
  along short smoke runs); scenario
  `name` outside `[A-Za-z0-9_-]` (it is embedded in report file names —
  path safety); broken bound pairs; typo'd or empty key lists
  (a multi-bot entry's unknown key names the entry index:
  `bots entry N: ...`); the multi-bot grammar
  ([Multi-bot scenarios](#multi-bot-scenarios-bots)): both `bot`
  and a non-empty `bots` declared together, neither declared, a
  non-`scripted` bots entry, or a bots entry carrying
  mouse inputs.
  Parameterization rejects with its own loud errors (see
  [Parameterization](#parameterization-params-preset-external-layer)),
  before the schema itself ever parses:
  a `{{token}}` naming a missing key; a document-declared parameter
  that substitutes nowhere; an unknown preset name; `preset`/`params`
  of the wrong JSON type; an embedded nested-object/array token.

## Union selectors: `with_component_any`

Every component-selecting side that accepts
`{"with_component": {"name": "..."}}` also accepts the union
form
`{"with_component_any": {"names": ["Name1", "Name2"]}}`:
the judged set is the UNION of each member's entities - an
entity carrying ANY member marker is selected, and an entity
carrying SEVERAL member markers is judged ONCE (dual-marker
entities are members of every population they match; recorder
walks dedup per entity). Semantics per rule follow the
single-name form exactly, with the union walked per name:

- **Load validation**: the list must name at least one
  component and no blank members — both reject at load via the
  scenario validator. On `pairwise_separation` the list caps at
  32 members (the population mask is one u32 bit per member —
  the cap rejects loudly instead of shifting overflow). An
  unknown member is NOT caught at load
  (load validation is registry-blind); it surfaces at run
  time as a gating `oracle_error` naming the offending member,
  rejecting the whole rule - never a silently narrowed union.
- **Resolution**: each name resolves through the same
  `with_component` chain (full registered path, or an
  unambiguous short path - the did-you-mean/ambiguity errors
  name the offending member). A name registered but never
  instantiated contributes ZERO entities without dropping the
  invariant; a union where SOME members instantiate is judged
  normally and is NOT vacuous.
- **`pairwise_separation` unions**: every pair of
  union-selected entities must respect `min_distance`. The
  optional `cross_population_only: true` (pairwise only, and
  valid ONLY with a `with_component_any` selector - rejected
  at load otherwise) restricts judgement to pairs whose two
  entities carry DIFFERENT member markers: the one-rider-many-
  props shape, where prop-prop overlaps are noise. The default
  (`false`, or omitted) judges ALL pairs - the union majority
  form. Dual-marker (intersection) entities are in every
  population they match, so under cross-only they pair with
  EVERYONE - they are never excluded from pairing. An exact
  discriminator is the count: same-population pairs skipped,
  cross pairs all judged, so a world of N distinct-population
  bodies yields exactly C(N,2) minus same-population pairs -
  the deterministic-twin standard pins the arithmetic.
- **Path features are union-or-nothing**: rules whose data
  reads walk a path (`component_check`, `entity_stagnation`
  watch paths, `tracks` leader/follower leaf resolution,
  `structure_clearance` variant tiers) probe EVERY named
  member - a path that fails to resolve on ANY member rejects
  the rule loudly naming that member at probe time, never a
  per-member narrowing of the judgement.
- **Rendering**: findings, held records, and provenance echoes
  render a union selector as `Name1|Name2` (pipe-joined in
  authored order) - the `target` of a union rule's finding is
  the invariant's `name` as usual, but selector surfaces
  (`held_invariants[].target`, error strings) show the union
  render so a narrowed or widened union is visible in the
  report.

Which sides accept a union: `pairwise_separation`
(`target_selector`), `forbidden_region` (`target_selector`),
`nodes_in_bounds` (`target_selector`), `occupancy_cap`
(`target_selector`), `entity_containment` (both the target
and the anchor selector), `eventually_enters` (both the target
and the `order_selector` - the obligated subset is the union
of both lists' populations, and the enter ORDER is judged
among whatever the order selector's union enumerates),
`spawn_safety` (both the `target_selector` members and the
`min_distance_from` anchors), `structure_clearance` (both
selectors, margins still rooted in each named margin
component), `tracks` (leader and follower; union leaf
resolution is per member in AUTHORED ORDER with
first-successful-resolution winning), `action_effect`
(`scoped_to` and `ambient_reference`),
`component_check`/`entity_stagnation` audit tiers and the
`resource_check` audit filter (per-name reflective tiers,
membership-gated: an entity is judged once, by the FIRST tier
whose marker it actually carries — authored order breaks the
dual-marker tie; an entity carrying no member is judged by
none), and `derived_transform_consistency`'s filters. The
`with_component_any` prerequisites are per MEMBER the same as
the `with_component` row for that rule (see the table below);
a marker component (`#[derive(Component, Reflect)]` with
`#[reflect(Component)]`) satisfies every row for every
member.

## Invariants

- `nodes_in_bounds`: per-entity AABB check on every entity with a
  `Transform` (zero-annotation);
  bounds are per-axis (`min_x`/`max_x`/`min_y`/`max_y`/`min_z`/`max_z`),
  each defaulting
  to ±1000 when unset. The invariant's `name` must not look like a
  bevy entity debug string (`3v1`) or the literal `entity` — the name
  doubles as the finding's target, and such a name would collide
  with the seed-sweep fingerprint of the global bounds oracle (which
  canonicalizes per-entity targets). A `target_selector:
  {"with_component": {"name": "..."}}` narrows the check to entities
  carrying that named registered component (full type path or an
  unambiguous short path — same resolution rules as
  `component_check`, ambiguity and unknown names reported as
  `oracle_error`); an invariant that never matched a checkable entity
  is `vacuous_invariant`. Additionally, a global runaway-bounds check
  runs on all entities regardless of invariants or tagging. Its box is
  ±1000 on x/y/z unless the scenario declares bounds: EVERY declared
  `nodes_in_bounds` box widens the runaway gate per axis — the
  effective extent of an axis is the maximum of 1000 and the absolute
  values of all declared `min_i`/`max_i` across all bounds invariants
  (a per-axis union of the declared boxes with the default; an axis no
  invariant declares stays at ±1000). So a declared world is never
  flagged for playing inside itself, while an entity leaking past even
  the declared box, still moving outward, still trips it. With nothing
  declared the gate is the historical ±1000, byte-identical.
- `component_check`: an authored-intent oracle. Selects every entity
  carrying a named registered component
  (`target_selector: {"with_component": {"name": "..."}}` — full
  registered type path, or an unambiguous short path like
  `Camera3d`; short names matching several registered types reject),
  reads a numeric leaf via a reflect `path` (e.g. `"translation.z"`
  — tried on the selector component first, then on the entity's
  `Transform` so identity components can select while the check reads
  position), and compares it against a numeric `value` with `check`
  (`lt`/`le`/`gt`/`ge`/`equals`/`ne`). Without `eventually_s` the
  predicate must hold on every frame where the selector matched
  anything; with `eventually_s: N` it must hold for all selected
  entities simultaneously at least once within N seconds of the
  run start (holding only after N seconds elapsed misses the
  deadline and fails; holding at exactly the deadline boundary
  frame counts). `eventually_s` must be positive, finite, and ≤
  `duration_s` — a deadline past the run's end can never elapse
  and is rejected at load. "Simultaneously" is judged per frame
  against the entities matched at that frame: satisfaction
  recorded before a new entity spawns is not retroactively
  invalidated by the latecomer, even if it never satisfies.
  Zero
  matches over the whole run → `vacuous_invariant`; an unresolvable
  name/path → `oracle_error` naming the invariant (config errors
  suppress the vacuous/deadline audit entries for that invariant,
  so the report tells one story). This is the rule
  that catches bugs the generic oracles cannot see: a player whose
  forward input never accumulates (position oscillates near spawn)
  keeps moving and stays in bounds, so only the authored expectation
  "holding W drives the camera forward" flags it.
- `resource_check`: the resource sibling of `component_check` — an
  authored-predicate oracle over a game-wide singleton. Names a
  registered reflected resource (`resource`: full registered type
  path, or an unambiguous short path — same resolution rules as
  `component_check`), reads a numeric leaf via a reflect `path`
  (e.g. `"coins"`, `"score[0]"` — see [Paths to numeric
  leaves](#paths-to-numeric-leaves)), and compares it against a
  numeric `value` with `check` (`lt`/`le`/`gt`/`ge`/`equals`/`ne`).
  NOTE on spelling when grepping reports: the schema accepts the
  word forms (`le`, `ge`, `lt`, `gt`), but violation details RENDER
  the comparison with its symbol (`<=`, `>=`, `<`, `>` — `equals`
  and `ne` render as `==`/`!=`) — a `resource_check` miss reads
  `Scoreboard.home = 1.000 violates <= 2.000`, never
  `violates le 2.000`. Authors writing test needles (or greps)
  against report detail strings must use the rendered symbol
  spelling, not the schema spelling.
  Without `eventually_s` the predicate must hold every frame where
  least once within N seconds of the run start (the deadline must
  be positive, finite, and ≤ `duration_s`). Resources are the
  natural home for economy/score invariants: a coin total that goes
  negative (`check: "ge", value: 0`), a health pool that must
  eventually recover. `target_selector`, bounds fields, and the
  driver fields (`driver_resource`/`driver_path`) are rejected for
  this rule at load. A resource that is registered and reflected but
  never inserted over the whole run → `vacuous_invariant`; an
  unknown/ambiguous name, a non-Resource type, or an unresolvable
  path → `oracle_error` naming the invariant (config errors suppress
  the vacuity/deadline audit for that invariant, so the report
  tells one story).
- `stagnant_resource`: the rate-form livelock oracle. Watches a
  numeric leaf (`path` on `resource`) and requires it to CHANGE at
  least once per `window_s`-worth of advance of a declared driver
  leaf (`driver_path` on `driver_resource`, which defaults to the
  same resource; the engine clocks are documented under [Engine
  clock drivers](#engine-clock-drivers)). The window budget is
  consumed by the DRIVER LEAF'S OWN advance — in the driver's own
  units, never converted through `tps` — so the author's clock
  domain is authoritative (a match clock counting literal in-game
  seconds is the canonical driver; see [Window units](#window-units-windows_s-is-measured-in-the-drivers-own-units)).
  `window_s` is measured in the DRIVER'S UNITS, not seconds: a tick counter
  advancing +1 per FixedUpdate tick at 20 ticks/s consumes a
  `window_s: 300` budget in 300 TICKS (= 15 wall seconds), and a
  300-second window on such a driver would be written `window_s:
  6000`. A watched leaf constant for more than `window_s` of driver
  advance while the driver strictly advances is a livelock finding,
  reported once per episode. Judgeability: with
  `driver_units_per_second` declared, `window_s / rate` must fit
  inside `duration_s` (rejected at load otherwise); with it
  omitted there is no duration-coupled rejection, and a window the
  driver's TOTAL observed advance never reached is reported as an
  informational `window_unelapsed` note at run end (naming the
  observed advance) — never a failure. Budget windows with headroom:
  a run of `duration_s` at `tps` observes `ceil(duration_s × tps)`
  FRAMES and one fewer POSITIVE DELTAS, so a window authored at
  exactly `duration_s × driver_units_per_second` (e.g. 400 units
  for a 20 s run at 20 units/s) is unjudgeable by that one unit and
  lands in the `window_unelapsed` note — author windows at
  `duration_s × rate − 1` or smaller to guarantee the full budget
  elapses. Two invariants sharing one
  driver leaf must declare the same rate or the scenario rejects
  (a full-path and a short-name declaration of the same type count as
  one driver; two distinct full paths are always distinct drivers,
  even when their final segments coincide).
  (`stagnant_resource` rejects `eventually_s` at load, so the
  elision audit never interacts with deadlines.) Note:
  `strict_warnings` does NOT escalate `window_unelapsed` — a
  driver that legitimately pauses is game behavior, so there is no
  knob to make an unjudgeable window fail the run; shrink the
  window or lengthen the run instead. The finding is
  reported once per stagnation episode; the value changing later clears the episode
  and starts a fresh window — an oscillating value is "changing",
  not stagnating. A non-advancing driver FREEZES the window: time
  stopped (pause screens, victory states), so stagnation is not
  provable and a paused clock may legitimately hold a frozen
  scoreboard; a retreating driver (seek/replay) resets the window.
  An absent driver (removed mid-run, never inserted) breaks
  observation continuity: the first fully-observed frame afterwards
  starts a FRESH window — driver advance across the gap is not
  witnessable, so it may not be credited toward the budget. Likewise
  the game removing the WATCHED resource mid-run (teardown, back to
  menu) reads as absence — a legal runtime event, never an
  `oracle_error` — and a non-finite sample (NaN or infinite) in
  EITHER leaf is reported loudly (`oracle_error` naming which leaf,
  watched or driver): a poisoned sample would otherwise disarm or
  freeze the window forever (NaN never equals itself), and the
  frame is treated as an observation gap so driver advance across
  it is never credited. Later non-finite samples on either leaf are
  covered by this one finding.
  This is the rule that catches the bugs every generic oracle is
  blind to: a match whose scoreboard stays 0-0 the whole game
  while the match clock ticks — the world churns, the clock runs,
  motion/liveness/progress oracles all stay green, only the value
  under judgment stands still. Predicate fields
  (`check`/`value`), `eventually_s`, `target_selector`, and bounds
  fields are rejected at load; a redundant
  `driver_resource` equal to `resource` is rejected as likely
  authoring confusion — the full message is
  `driver_resource is redundant when it names the same resource as
  'resource' — omit it (the driver leaf defaults to the same
  resource)` — and the same-resource driver is authored by setting
  only `driver_path` (e.g. `"driver_path": "minutes"` on a match
  clock watched at `score[0]`, driven by its own `minutes` leaf).
  Honesty doctrine matches `resource_check`:
  never-resolved resource/leaf → `vacuous_invariant`;
  a watched leaf that resolved while the DRIVER never did →
  `vacuous_invariant` naming the driver (stagnation was unprovable,
  not proven);
  unknown/ambiguous names → `oracle_error`.
- `tracks`: the differential leaf-agreement oracle (the
  judgement layer's agreement/relative-frame family, rung 2)
  — the rule for the incident class where one entity's state is
  defined by its AGREEMENT with another entity's state, leaf
  against leaf: a camera that forgot the follow, a rider that
  outgrew its mount, and the sprite PILE discriminator's native
  shape (an entity whose COMPOSED axis must track its own LOCAL
  axis — the self-pair). `leader_selector` is REQUIRED
  (`with_component` only; an explicit `all` rejects at load —
  an unbounded leader set is a cost hole and a vacuity trap,
  the `entity_stagnation` doctrine) and names the REFERENCE
  entities; `follower_selector` is REQUIRED (the same selector
  grammar) and names the JUDGED entities (`all` IS allowed
  here: "everything must track the leader" is a legitimate
  demand); `leader_path` and `follower_path` are REQUIRED
  numeric reflect paths on each side (see
  [Paths to numeric leaves](#paths-to-numeric-leaves); the
  entity-path doctrine resolves selector-component first, then
  the entity's `Transform`, then the entity's `GlobalTransform`
  (the third tier lets the composed axis be addressed as
  `0.translation.x` through the tuple-struct descent WITHOUT an
  entity-wide `GlobalTransform` selector — the pile self-pair
  stays marker-scoped). The third tier applies to the
  `with_component` sides only: the wide (`all`) follower form
  reads its leaf from the entity's `Transform` alone, so a
  composed-axis leaf is unreachable there (there is no selector
  component to probe — authoring it starves every pair into
  clause-3 vacuity, loud but misattributed; keep the wide form
  to `Transform`-reachable leaves); `tolerance` is
  REQUIRED, finite ≥ 0 — the
  agreement band; it has no default because any default would
  silently author a band the game never chose (the
  `must_stay` doctrine). Every frame BOTH sides resolve is
  judged: DISAGREEMENT is `abs(follower − closest leader) >
  tolerance`, opens an episode AT THE FIRST DISAGREEEMENT FRAME
  (the violation begins when the leaves first disagreed, not
  when it ends), and closes when a sample falls back inside
  the band. POOLING is closest-leader: a follower disagrees
  only when it disagrees with EVERY leader — its sample is
  the SMALLEST distance over the leader set (the agreement it
  could have chosen; a follower agreeing with ANY leader is
  agreeing — the `entity_containment` escort-union doctrine).
  SELF-PAIRS ARE JUDGED (a deliberate departure from
  containment's self-skip: the follower and leader sets may
  overlap or coincide, and the same-entity comparison with
  differing leaves is exactly the pile discriminator —
  composed axis vs local axis on one sprite). MULTI-FOLLOWER
  is the norm: every judged entity folds its own episodes.
  Windows use the shared episode grammar: `window_s` OPTIONAL
  — PRESENT = the soak (a closed episode becomes a finding
  only when its span soaks at least `window_s` of driver
  advance; sub-soak episodes are legal catch-up lag,
  DISCARDED) with the driver triple (`driver_resource` +
  `driver_path`, both-halves-or-neither, frame-clock default
  in seconds, soaks in driver units, window fits `duration_s`
  at load when a rate is declared); ABSENT = the INSTANT-FIRE
  form — every closed disagreement episode is a finding, no
  minimum dwell. GAPS (either selector resolving nothing,
  either leaf unresolvable on a matched entity, or a
  non-finite sample) close any open episode WITHOUT findings
  and re-seed. Still-open episodes at run end are judged
  against the full-run span (the drain doctrine). The
  finding's `_meta` carries a `tracks_episode` block
  (`sampled_entities`, capped worst-first `roster` of
  disagreeing followers, `roster_truncated`, run-wide
  DISTINCT leader count `leaders`, both leaves echoed,
  `tolerance` echoed) — see
  [the report reference](report.md). Vacuity is the loud-failure
  doctrine in THREE clauses, all gating under
  `vacuous_invariant`, transposed from containment: a
  follower selector that never resolved a checkable entity
  over the whole run; a leader that never appeared
  (followers galore must not read green with no reference to
  track — the anti-gaming clause); and both sides alive but
  never one judged pair (existence evidence — a wrong-variant
  leaf starves every pair into vacuity). Foreign vocabulary
  rejects at load, both directions: the tracks fields
  (`leader_selector`/`follower_selector`/`leader_path`/
  `follower_path`) belong to tracks only, and the resource
  tier's (`resource`, `check`/`value`, `arm_above`/`drop`,
  `signal_path`/`restore_to`, bounds fields,
  `eventually_s`) never on tracks.
- `growing_since` / `response` / `stays` / `declared_reset` —
  the L4 TEMPORAL LEAF OPERATORS (the judgement layer's
  resource-leaf temporal family): four episode machines built on
  the `stagnant_resource` recorder machinery — one state machine
  per invariant, folding samples whose episode soaks are measured
  in DRIVER units. The common grammar is verbatim
  `stagnant_resource` minus the rate knob: a named reflected
  resource (`resource`), a watched numeric leaf (`path` — see
  [Paths to numeric leaves](#paths-to-numeric-leaves)), a
  REQUIRED `window_s` (no instant-fire form exists for this
  family — a windowless temporal rule is rejected at load), and
  the driver grammar (both-halves-or-neither
  `driver_resource`/`driver_path`, defaulting to the FRAME CLOCK
  IN SECONDS — `bevy_time::time::Time<bevy_time::virt::Virtual>`
  at `elapsed_secs_f64` — see [Engine clock
  drivers](#engine-clock-drivers); soaks consume the driver's own
  units, exactly the [Window units](#window-units-windows_s-is-measured-in-the-drivers-own-units)
  doctrine; `window_s` must be ≤ `duration_s` when driving on the
  frame clock). Driver honesty is inherited wholesale: a
  non-advancing driver FREEZES the window (obligations pause, no
  guilt accrues), a retreating driver (seek/replay) RESETS
  observational timers, an absent resource/driver or a non-finite
  sample on either leaf is an observation GAP (re-seed without
  findings, never an `oracle_error` for the absence — the
  unregistered-name case stays loud), and at run end the drain
  judges still-open obligations against the FULL-RUN span.
  In explorer-v2 episode runs every fresh-App boundary is
  treated like a gap: the previous episode's open stretch is
  closed and judged on that episode's own frames, and the next
  App's temporal machines re-seed from its first observations —
  no `stays`/`response`/`growing_since`/`declared_reset`
  obligation or span crosses between Apps (vacuity facts and
  existence evidence still accumulate across the whole run).
  Foreign vocabulary is rejected at load, both directions:
  `check`/`value` on `growing_since`/`declared_reset` (the
  baseline is OBSERVED, the restore target is `restore_to`),
  `tolerance` on `response`/`stays` (no slack in a demand or a
  band predicate), `arm_above`/`drop`/`restore_to`/`signal_path`
  off their owning operator, plus the component-tier vocabulary
  (`target_selector`, bounds fields, `eventually_s`). The
  family's cross-operator doctrine: entries ship in
  `held_invariants` too (the pass-side evidence trace —
  `frames_matched`, the run-total driver advance, and the
  operator's authored thresholds rendered in wire syntax), with
  the same exclusion guard as the resource tier (a config error
  or a zero-frame run yields no entry — vacuous invariants get
  no entry, so the wrong-path signal stays legible).
  The four operators:
  - `growing_since` — the SOFT-LOCK SIGNATURE catcher (the
    stuck-queue family: a backlog that climbs and never drains).
    The first witnessed sample seeds the BASELINE (the episode
    origin doctrine: the leaf's resting level is empirical). A
    sustained rise above `baseline + tolerance` (optional
    `tolerance`, the jitter guard, default 0) opens an episode;
    the episode closes when the leaf falls back to
    `baseline + tolerance` — closing SUB-WINDOW is a transient
    burst, discarded (the fly-by bobble control); closing at or
    past `window_s` of driver advance is the FINDING: "rose from
    baseline and stayed elevated", the run-worst elevation the
    signature. While elevated, the run-worst sample is tracked;
    a leaf that SINKS at rest lowers the baseline (the resting
    level is empirical — follow it down). A still-open episode
    at run end whose accrued soak exceeds `window_s` is judged
    by the drain as "stayed elevated through the end of the
    run". Retreat voids the episode span and re-rests (the
    level across a rewind is the new resting truth). Never-rising
    is CLEAN (a flat backlog owes nothing).
  - `response` — the UNSERVICED DEMAND catcher: the leaf rises
    above `arm_above` (required, finite) → the demand ARMS; the
    game must service it by dropping at least `drop` (required,
    strictly positive) within `window_s` of driver advance. A
    fall ≥ `drop` from the armed level FULFILLS (one rising edge
    can satisfy many overlapped armings: obligation closes on
    the earliest-armed window's fulfillment — no
    double-charging). The window elapsing unserviced is the
    FINDING: ONE per unfulfilled arming, the shortfall
    (`drop −` best observed fall) the signature. Still-armed at
    run end with the window elapsed by the full-run span is
    judged by the drain. Never-arming is CLEAN, no vacuity
    (nothing owed means nothing judged — the trigger-proof
    fixture's own doctrine). Retreat disarms without a finding
    (demand observed, time rewound — unverifiable, not guilty).
  - `stays` — the PREDICATE FLIP catcher (doom's
    low-health-camper family: once a predicate establishes, it
    must HOLD). `check` (REQUIRED: `lt`/`le`/`gt`/`ge` only —
    `equals`/`ne` have no band semantics, rejected at load) and
    `value` (REQUIRED) declare the band. The first TRUE sample
    ESTABLISHES the obligation; surviving the FULL `window_s`
    of driver advance without violation FULFILLS — and keeps-
    holding RENEWS: the next true sample opens a fresh
    obligation, so a leaf that keeps flipping must keep
    re-paying, while a leaf that holds forever passes (which is
    the point). An ESCAPE after establishment is the FINDING:
    ONE, instant-form, AT the escape frame — the signed outward
    excursion (boundary-relative, positive = how far OUTSIDE
    the band) the signature. NEVER ESTABLISHED over the whole
    run is GATING `vacuous_invariant` (a stays rule that
    verified nothing reads vacuous, never green); retreat voids
    the establishment span (re-establishes post-rewind).
  - `declared_reset` — the RESET-RESTORE catcher (kickflip's
    session-restart family: the game declares a reset, the state
    must come back). `signal_path` (REQUIRED, a numeric leaf on
    the SAME resource — the path vocabulary [Paths to numeric
    leaves](#paths-to-numeric-leaves); must DIFFER from `path`
    — a leaf cannot be both the reset signal and the state to
    restore, rejected at load) names the game's own reset
    declaration: typically a monotonic restart counter the game
    raises. The first witnessed signal is a SEED (the
    fixture's own baseline — never an increment). Each
    witnessed INCREMENT of the signal opens a restore
    obligation: the watched leaf must reach
    `restore_to ± tolerance` (REQUIRED `restore_to`; optional
    `tolerance`, the restore slack, default 0) within
    `window_s` of driver advance. Restored in time FULFILLS
    (the run-worst deviation tracked). The window elapsing
    unrestored is the FINDING: ONE per unrestored decree, the
    worst deviation the signature. A second increment while an
    obligation is open KEEPS the original decree's timer
    (first-decree-wins — restart on every decree would let a
    toggle-happy reset launder the elapsed clock; the drain
    judges against the ORIGINAL decree). A signal that NEVER
    INCREMENTS over the whole run is GATING
    `vacuous_invariant` (nothing was ever declared to owe a
    restore). Retreat keeps the obligation alive with a
    re-anchored timer (the increment is the game's own
    declaration — it happened).
- `pairwise_separation`: the coincident-bodies spatial oracle.
  Selects every entity carrying a named registered component
  (`target_selector: {"with_component": {"name": "..."}}` —
  required; "all" is rejected at load because pairwising every
  `Transform` in the world — walls, camera, UI — at O(n²) is
  never what an author means) and requires every PAIR of
  selected entities to stay at least `min_distance` apart.
  The selector also accepts the union form
  `{"with_component_any": ...}` with optional
  `cross_population_only` — see
  [Union selectors](#union-selectors-with_component_any).
  `min_distance` has ε semantics: it is "coincident bodies",
  NOT "personal space" — author it BELOW gameplay-speed
  closing distances or legitimate fly-bys false-positive.
  Violating frames are folded into EPISODES: a maximal stretch
  over TIME (not over pair identity — overlapping or handed-off
  pairs never split an episode, so a persistent offender cannot
  masquerade as many short findings), and an episode only
  becomes a finding when its `window_s` soak elapses (forward
  driver-leaf advance only; a retreating driver is a seek, not
  progress). Episodes shorter than the soak are discarded as
  transient fly-bys. The finding reports the WORST observation
  (minimum distance, tie-broken by earliest frame) plus, in
  `_meta`, a bounded roster of distinct pairs (first + worst +
  frame count per pair, capped, truncation-disclosed) so a
  handoff A–B → A–C cannot hide the persistent offender A.
  `window_s` is required on `pairwise_separation` (a windowless
  form is rejected at load — unlike
  `forbidden_region`, pairwise has no instant-fire variant) and
  is measured in DRIVER UNITS like
  `stagnant_resource`'s window: declare
  `driver_path`/`driver_resource` for a game-clock soak (both
  halves or neither — there is no `resource` to default the
  host to), or omit them to soak against the frame clock in
  seconds (which has no declarable rate:
  `driver_units_per_second` without a declared driver is
  rejected). Soak gaps — a missing, removed, or non-finite
  driver sample — CLOSE the open episode rather than extending
  it across an unobservable clock; the evidence gathered so
  far is judged on its own accumulated span. A selector that
  never has a pair to check over the whole run →
  `vacuous_invariant`. `check`/`value`/`eventually_s`/`path`/
  `resource` and the bounds fields are rejected at load.
  `spatial_frame` (pairwise only, default `"local"`): which
  transform the enumeration reads per selected entity — `local`
  is the historical behavior (each body's own `Transform`, the
  parent's coordinate space; additive-safe: existing pins are
  untouched), `global` reads the composed `GlobalTransform` (
  world space). The tier exists because parented bodies are
  judged in their parents' frames under `local`: two bodies
  riding different parents into the same WORLD spot are
  invisible (their locals differ), and coincident locals under
  differently-posed parents are flagged although their worlds
  are apart. The two frames DISCRIMINATE, not decorate: one
  app-world under `global` passes what `local` flags and flags
  what `local` passes. Note the harness gates an identity-
  zeros trap: in a bare App without transform propagation,
  `GlobalTransform`s stay at the origin — the global frame
  reports every selected pair coincident (a REAL finding about
  a non-composing world, not a false positive). Bodies
  carrying the marker but lacking the declared frame's
  transform are `not checkable` (the bounds-recorder
  doctrine). The field is rejected at load on every other rule
  (parsed-but-never-read knob doctrine).
- `structure_clearance`: the variable-margin spatial oracle —
  pairwise_separation's episode/soak doctrine with PER-ENTITY
  margins read live from reflected leaves instead of one flat
  `min_distance`. Built for the hull-space question a flat floor
  cannot express: `distance(a, b) >= margin(a) + margin(b)` (a
  bastion's clearance is not a storehouse's, and the pair-sum —
  not the max, not either alone — is the geometrically correct
  no-interpenetration bound). Fields:
  `target_selector: {"with_component": {"name": "..."}}` —
  required, `all` rejected (same O(n²) rationale as pairwise);
  `margin_component` + `margin_path` — required, the registered
  component and numeric reflect path holding each entity's
  margin (e.g. `HullRadius(f32)` + `"0"`), one source of truth:
  the game stores its hull size where the game owns retunes, and
  the rule reads it live each frame (a margin that changes
  mid-run changes the predicate, no re-authoring); an entity
  selected but carrying no readable margin leaf is NOT
  CHECKABLE (skipped — the bounds-recorder doctrine, disclosed
  by vacuity, never a per-frame error); `variant_any` —
  optional list restricting enumeration to entities whose
  selector-enum component currently HOLDS one of the named
  variants (the `leaf_where` variant-equality generalized to set
  membership; for kind enums where only some variants are
  spaced structures); `window_s` — required, the fly-by soak in
  driver units, same grammar as `pairwise_separation` (declare
  the driver triple for a game clock, omit for frame-clock
  seconds; a soak the run can never elapse rejects at load).
  Violating frames fold into episodes exactly as pairwise's
  (maximal stretches over time, handoffs cannot split them), and
  the OBSERVATION VALUE is the penetration DEPTH
  (`margin_sum - distance`, larger = deeper), so the finding's
  worst pair is the deepest interpenetration. In `_meta`, the
  roster's per-pair worst field is `worst_depth` — NOT pairwise's
  `worst_distance` (a depth is a shortfall, not a distance;
  reusing the distance name would silently invert the reader's
  arithmetic). A selector that never yields TWO checkable
  entities over the whole run → `vacuous_invariant` (the
  zero-or-one-structure run never silently passes).
  `check`/`value`/`eventually_s`/`path`/`resource`/`min_distance`
  and the bounds fields are rejected at load — a flat
  `min_distance` CANNOT express the pair-sum predicate, so
  accepting one would be a parsed-but-never-read knob.
- `derived_transform_consistency`: the compositional identity over
  Bevy's one canonical derived relationship — every entity with a
  `Parent` must observe
  `GlobalTransform == parent's GlobalTransform ∘ own Transform`,
  with both sides read at the SAME settled frame (the check asks
  "is the stored pair internally consistent", never "did the game
  call propagate"). `target_selector` is OPTIONAL: unlike
  `pairwise_separation` (whose O(n²) over "all" is never what an
  author means), the whole hierarchy is exactly what this rule is
  for, so absence means every parented entity. Optional knobs:
  `tolerance` (absolute per-element slack between observed and
  composed GlobalTransform; healthy f32 composition sits at
  ~1e-6..1e-5, real misses diverge by whole units — loosen for
  deep hierarchies, a deliberate author decision rather than a
  hidden growth formula), `grace_frames` (startup-settle skip;
  relationship application and first propagation land
  asynchronously in the startup sequence), and
  `exclude_components` (type-path PREFIX list — the
  progress-surface exclude grammar — for entities that
  legitimately write `GlobalTransform` after propagation:
  camera-smoothing ghosts, interpolation layers; prefer the
  in-game `SkipDerivedConsistency` marker component for
  per-instance opt-outs). `window_s` is REQUIRED and is the
  PERSISTENCE soak, not a fly-by discard: consistency defects
  are state bugs (frozen/stale globals), so violating frames
  fold into episodes and only an episode that soaks past
  `window_s` (in driver units — the same
  both-halves-or-neither driver grammar as
  `pairwise_separation`, frame-clock default in seconds) counts
  as a finding. NOTE: the rule is PROMOTED to gating — flip-test
  evidence demonstrated the pile-up discrimination (defect-present
  RED, defect-absent GREEN, rotating/scaling hierarchies
  coherent), so a soaked divergence finding FAILS the run.
  `check`/`value`/`eventually_s`/`path`/
  `resource`/`min_distance` and the bounds fields are rejected
  at load.
- `derived_transform_consistency` note vocabulary (both
  INFORMATIONAL, never gating): a rule that never found a
  parented entity reports `hierarchy_absent` — a flat world is a
  coherent scene, and the note certifies it as TRULY flat. A
  rule that found a parented entity in scope whose parent was
  never observable with a `GlobalTransform` reports
  `unjudgeable_parent` instead — a hierarchy the rule could not
  read is not a flat world, and the note says so rather than
  letting a broken-but-unreadable subtree read as coherence.
  The same note also fires once when SOME subtrees were judged
  and at least one stayed unreadable (partial blindness: the
  verdict covers what was checked, and the unchecked subtree is
  disclosed, never silently dropped).
- `forbidden_region`: the declarative no-go-zone oracle — the
  author draws an axis-aligned box an entity's translation must
  not LINGER inside (the rail-tunneling incident class, made
  declarative). `target_selector` is REQUIRED (`with_component`
  only; "all" rejects at load — a region forbidden to every
  `Transform` in the world, walls and camera included, is never
  what an author means) and selects Transform-bearing entities.
  `region` is required and is an inclusive box:
  `{"center": [x,y,z], "half_extents": [hx,hy,hz]}` — a
  translation lying EXACTLY on a face counts as inside (the
  boundary belongs to the region), half-extents must be finite
  and strictly positive (a zero-thickness region is a plane —
  vacuous by construction), and NaN translations are never
  inside (comparisons are false — `finite_transforms` keeps
  owning NaN findings, no double-reporting). `allow_if`
  (optional) names a REGISTERED component that marks
  LEGITIMATE presence (a mounted rider on the rail-surface may
  legally overlap): the exemption is resolved per entity, per
  frame — an exempt entity stops counting as incursive at the
  acquisition frame, so its roster participation ends there and
  loss re-opens its judgment; the EPISODE is per-invariant, so
  an acquisition closes the open episode only when no incursive
  entity remains (a survivor's soak spans the exempted
  period — the roster still shows the exempted entity's
  `violating_frames` stopping at acquisition). AUTHOR IT AS A
  FLIP TEST: name
  the component whose presence is the LEGITIMATE state, never
  the buggy one, and keep a RED/GREEN pair in the acceptance
  table. Incursion frames fold into EPISODES keyed by entity
  (one region per invariant — folder identity IS region
  identity; two zones means two named invariants), with the
  every-frame-push discipline: frames with zero incursions still
  push, so an excursion out and back cannot weld two visits into
  one long stretch. `window_s` is OPTIONAL and picks the form:
  PRESENT = the soak — an episode only becomes a finding when
  its soak elapses (the same both-halves-or-neither driver
  grammar, frame-clock default in seconds, declared-rate fit at
  load — a window the run can never elapse rejects; sub-soak
  incursions are transient fly-bys, discarded); ABSENT = the
  INSTANT-FIRE form — every closed incursion episode is a
  finding, no minimum dwell, the one-frame clip counts exactly
  as much as a full soak (a tunnel-through caught in the act of
  crossing, not only when it lingers; for "no presence is ever
  legitimate" zones — pits that are supposed to be sealed —
  instant is the designed default, since any presence is the
  bug). Because the driver fields measure a soak, they REQUIRE
  `window_s` — driver fields on a windowless forbidden_region
  reject at load. The observation value is PENETRATION DEPTH
  (distance to the nearest face; deeper is worse), so the worst
  evidence names the most-embedded frame, and the finding's
  `_meta` carries a capped roster of distinct incursive entities
  (worst depth + frame per entity, truncation-disclosed) — a
  crowd cannot hide behind the cap. A selector that never
  resolves a checkable entity over the whole run →
  `vacuous_invariant` (gating). `check`/`value`/`eventually_s`/
  `path`/`resource`/`min_distance`/`tolerance` and the bounds
  fields are rejected at load.
- `entity_containment`: the entity-anchored box oracle (the
  judgement layer's agreement/relative-frame family member) —
  the rule for the incident class where one entity's position
  is defined by its AGREEMENT with another entity: camera
  follow that forgot the follow (the sprite pile-up family's
  flagship shape), riders that outgrow their mount, followers
  escaping the leader. Where `forbidden_region` draws a
  world-fixed box, `entity_containment` anchors the box to
  ANOTHER ENTITY'S LIVE TRANSLATION: the judged question is
  per-frame against the anchor's CURRENT position, so a
  follower a constant world-distance behind a moving anchor is
  caught the moment it drifts. `target_selector` is REQUIRED
  (`with_component` only; an explicit `all` rejects at load) and
  names the judged entities; `anchor_selector` is REQUIRED (the
  same selector grammar) and names the ANCHOR — the entity whose
  live translation centers the box (typically one entity: the
  camera root, the player, the mount; MULTIPLE anchors are
  legal — inside-form is UNION semantics (in ANY anchor's box
  satisfies), outside-form is worst-violating-anchor — but the
  judge is QUADRATIC in anchor count: every target is judged
  against every anchor per frame, so a large anchor set makes
  the containment sweep O(targets × anchors) — keep anchors to
  the handful of frame-defining entities, never tag a whole
  crowd). The box
  itself is `anchor_half_extents`: required, finite and
  strictly positive per axis (a zero-thickness box is a plane —
  vacuous by construction, the forbidden_region doctrine), an
  axis-aligned box in the ANCHOR's local frame centered on the
  anchor's translation. `must_stay` is REQUIRED — the polarity
  has NO default, because the two anchor use-cases are OPPOSITE
  obligations: `"inside"` — the camera-follow/rider relation
  (the target must remain within the anchor's box; the
  observation value is ESCAPE distance beyond the nearest
  violated face, larger is worse); `"outside"` — the
  personal-space/solid-overlap relation (the folded
  solid_overlap scope: no selected entity within the anchor's
  box; the observation value is PENETRATION depth to the
  nearest face, deeper is worse — the forbidden_region severity
  doctrine, so one number serves both polarities and its
  MEANING flips with `must_stay`). Boundary doctrine: `inside`
  is violated beyond any face (boundary INCLUDED on the
  satisfying side — on-face satisfies), `outside` is violated
  within the box inclusive of the faces (FR's on-edge
  doctrine); NaN translations never violate either polarity
  (comparisons are false — `finite_transforms` keeps owning
  NaN findings, no double-reporting). SELF-ANCHORING IS
  SKIPPED: an entity carrying BOTH the target and anchor
  markers is never judged against its own box (a camera that
  is its own follower is trivially contained) — but with no
  OTHER anchor, nothing is judged and the third vacuity
  clause fires. Excursion frames fold into EPISODES keyed by
  target entity (the every-frame-push discipline: clean frames
  close the open episode, so out-and-back cannot weld two
  visits into one long stretch), with the same `window_s`
  grammar as `forbidden_region`: PRESENT = the soak (an
  episode only becomes a finding when its soak elapses;
  sub-soak excursions are transient fly-bys, discarded —
  driver fields require `window_s`, both-halves-or-neither,
  fit checks at load); ABSENT = the INSTANT-FIRE form — every
  closed excursion episode is a finding, no minimum dwell.
  The finding's `_meta` carries a `containment_episode` block:
  `must_stay` echo, the run-wide DISTINCT-anchor count
  (`anchors` — the box center's provenance; typically a
  single anchor), and a capped roster of distinct excursive
  entities (worst excursion + violating-frame count per
  entity, truncation-disclosed — a crowd cannot hide behind
  the cap). Vacuity is the loud-failure doctrine in THREE
  clauses, all gating under `vacuous_invariant`: a target
  selector that never resolved a checkable entity (marker +
  `Transform`, the family doctrine) over the whole run; a
  never-observed ANCHOR — a box centered on nothing verifies
  nothing (the anti-gaming clause: targets galore must not
  read green while the box has no center); and a run that
  never judged a NON-SELF target-anchor pair — every target
  WAS its own anchor (self-pairs are skipped), so nothing's
  containment was ever checked. `check`/`value`/`eventually_s`/
  `path`/`resource`/`min_distance`/`tolerance`/`region`/`allow_if`
  and the bounds fields are rejected at load;
  `anchor_selector`/`anchor_half_extents`/`must_stay` on other
  rules are rejected too (foreign fields, both directions).
- `spawn_safety`: the archetype-entry spatial oracle — the rule
  for the pile-up incident class where a respawned body APPEARS
  inside the danger zone. Judged ONCE, at the frame an entity
  enters the selected archetype: a newborn bearing the target
  component at spawn, or a PRE-EXISTING entity first acquiring
  it (the component-addition transition; `spawn_only: true`
  filters the verdict to brand-new entities when the
  conversion shape is legitimate). `target_selector` is
  REQUIRED and must name a component (the same resolution
  rules as `component_check`; an explicit `all` is rejected —
  the judged archetype must be named) and
  `min_distance_from` selects the ANCHOR set (the full
  target-selector grammar including `all`: everything with a
  settled `GlobalTransform`), against which every entry must
  clear `min_distance` (a positive finite radius). Anchors are
  snapshotted at the END of the same judging frame, so
  same-frame anchors PARTICIPATE — an anchor arriving alongside
  the entry is a participant in the judgment, not an excuse.
  The entering entity itself is never its own anchor (an `all`
  anchor selector would otherwise measure every entry at
  distance 0 from itself). There is NO episode and NO soak:
  the transition frame is the whole verdict, and the rule
  GATES — a body appearing inside the zone is a state bug AT
  the transition, not a transient fly-by the window doctrine
  exists to smooth over (the pairwise rule owns the
  persisted-overlap shape; the entry verdict and the soak
  verdict are different questions). The frame-0 scene is never
  an entry: the recorder stores its first snapshot at frame 0
  and judges nothing — entities the scenario authored upfront
  are the initial scene, not spawn events, and planted
  mid-run transitions are exactly what the rule exists for.
  Id-reuse soundness is generation-tracked: the diff keys on
  (index, generation) pairs, and a despawned pair leaving the
  previous snapshot forces every re-entry to be judged anew —
  and observable recycles cannot forge continuity anyway: the
  World-path despawn bumps the generation before freeing
  (`mark_free(index, 1)`), so a recycled slot returns as a NEW
  (index, generation) pair unknown to the previous snapshot,
  while same-tick re-fills take a fresh slot outright
  (`Commands::spawn` allocates eagerly at queue time, before
  any despawn command applies). An invariant whose anchors never
  resolve over the whole run → `vacuous_invariant` (the rule
  could never judge anything, the pairwise never-a-pair
  doctrine, anchor-shaped). `window_s`/`driver_resource`/
  `driver_path`/`driver_units_per_second`/`check`/`value`/
  `path`/`resource`/`eventually_s` and the bounds fields are
  rejected at load; `min_distance_from`/`spawn_only` on other
  rules are rejected too (foreign fields).
- `entity_stagnation`: the per-entity rate-form liveness oracle
  — the rule for the immortal-guest incident class (guests
  arrive at a demolished ride, enter `Queued`, and wait
  forever: no panic, no error log, the world looks perfectly
  alive; only the per-entity soak can name the stuck one).
  `target_selector` is REQUIRED (`with_component` only; an
  explicit `all` rejects at load — stagnation-watching every
  `Transform` in the world, walls and cameras included, would
  judge legitimately inert scenery) and selects the watched
  entities. `watch_path` is required and names the REFLECT
  PATH of the leaf whose value is digest-compared across
  samples — e.g. `hunger` (a plain field) or
  `state.Queued.waited` (a variant-qualified path reaching
  into an enum's struct variant). Resolution is TWO-TIERED,
  selector component first, then the entity's `Transform`:
  a path that fails on the component falls back to the
  entity's own `Transform` (probe-time too, with both roots
  named in the rejection), so a marker whose reflect data is
  a CONSTANT can still watch a POSE — Bevy's own bone tags
  (`AnimationTargetId`) carry a UUID that never changes, and
  `watch_path: "rotation"` under that selector authors
  "animated characters must actually animate" without any
  hand-maintained mirror component. THE SELECT-EVERYTHING TRAP:
  do NOT select every bone under such a tag and demand churn
  of all of them — most real rigs are mostly curve-less
  (skinned-mesh attachments, hair, outfit proxies: measured
  on a 22-character 3D football rig, ~65% of `AnimationTarget`
  entities never rotate because the clips only drive the
  23-node core skeleton), so a whole-rig watch FALSE-FIRES on
  legitimately still auxiliaries. The canary-bone mitigation:
  tag the bones every clip drives (a rig's hips is typically
  driven by all clips — verify against the clip's channel
  list) and watch the CANARIES; a frozen canary means the
  animation pipeline went dark for that avatar, and
  curve-less extras never judge. The watch is SCOPED: a
  mutation anywhere OUTSIDE the path does not clear stagnation
  (watching `state` does not care that `hunger` mutated), and
  the digest comparison is BITWISE on the leaf's value — f32
  bit patterns via `to_bits()` — so -0.0 → +0.0 counts as a
  change and distinct NaN payloads are distinct values; the
  leaf must actually change bits. `leaf_where` (optional) is a
  precondition with a deliberately narrow grammar,
  `path == VariantName` — only entities whose reflected `path`
  currently holds `VariantName` are watched (e.g.
  `state == Queued`), so a guest who walks past a demolition
  site healthy is never judged for standing still. The path
  and the variant are checked at PROBE time: a typo there
  surfaces as an `oracle_error`, never a silent never-true. A
  variant-qualified `watch_path` implies the corresponding
  `leaf_where`; both present is legal and idempotent. The
  leaf is read on a SAMPLED CADENCE: every `sampling_s` of
  driver-leaf advance (default 1.0 driver-leaf unit; the
  cadence converts
  through a declared `driver_units_per_second` the same way
  `window_s` does), with fit checks at load — a sub-frame
  cadence rejects (repeated identical samples) and
  `window_s >= 2 * sampling_s` is enforced so a soak always
  spans at least two samples. `driver` picks the clock the
  budget is consumed against: `"global_time"` (the default —
  the frame clock) or `"resource"` (soak against a game leaf
  via `driver_resource` + `driver_path` + optional
  `driver_units_per_second`), the same both-halves-or-neither
  grammar as `pairwise_separation` (the driver must strictly
  advance; a retreating driver is a seek, not progress).
  `window_s` is REQUIRED and is the SOAK: a stretch where an
  entity's leaf is digest-constant across consecutive samples
  accrues span in driver-leaf units (sample-to-sample driver
  advance, summed — RELAY SAFE: a stint ending by change or
  despawn banks its span, a sampled gap where no qualifying
  entity was readable contributes nothing, and a successor
  entity at a recycled slot is a NEW (index, generation) pair
  whose stint starts fresh — slot recycling can never weld a
  successor to its predecessor's stint, and despawn is
  ACQUITTAL: turnover never refunds the span already served).
  An episode — a maximal connected stretch of stuck entities —
  only becomes a finding when its worst entity's span soaks
  past `window_s`; sub-soak stints are discarded as lulls. The
  finding's `_meta` carries a capped roster of distinct stuck
  entities (index AND generation, first/worst frames, accrued
  stuck-span in driver units per entity, truncation
  disclosed) — the immortal guest cannot hide behind a crowd.
  Vacuity is SPLIT by what the world offered: a selector that
  never RESOLVED a checkable entity over the whole run →
  `vacuous_invariant`; a resolved watch whose `leaf_where` was
  never satisfied is a PASS WITH EVIDENCE (the held trace
  keeps its entry with zero judgments — the world simply never
  offered the qualifying state); likewise a watch that ran and
  judged every sample but saw no stuck leaf is a pass whose
  per-sample digest workload still lands in the held trace.
  `check`/`value`/`eventually_s`/`path`/`resource`/
  `min_distance`/`region`/`tolerance` and the bounds fields
  are rejected at load; `watch_path`/`leaf_where`/`sampling_s`
  on other rules are rejected too (foreign fields).
- `occupancy_cap`: the local-density crowd oracle — the rule for
  the congestion incident class, and the first WARN-ONLY
  invariant (see the proposal §1/§8 ship-gate honesty: the
  round-1–round-4 record contains no measured crowding
  litmus, so the vocabulary ships WITHOUT fail-power; the
  park sim's queued-at-entrance crowds are the natural first
  owner). `target_selector` is REQUIRED (`with_component`
  only; an explicit `all` rejects at load) and names the
  counted crowd — marker plus `Transform` (a marked entity
  without a `Transform` is not checkable, the family
  doctrine). `radius` is required, finite and > 0; `cap` is
  required, an INTEGER ≥ 1 (`cap: 0` rejects — self-inclusive
  counting means the count is always ≥ 1, so a zero cap
  degenerates to "fire whenever any entity is selected").
  The QUESTION is per-entity density: at most `cap` selected
  entities (SELF-INCLUSIVE — everyone counts themselves) within
  `radius` of a selected entity's position, INCLUSIVE on the
  boundary (distance exactly radius counts as within, the
  squared-distance compare `d² ≤ r²` with no sqrt).
  Enumeration is ENTITY-WITNESSED, not point-sampled: the
  count runs over entities (a spatial hash buckets positions
  for counting only), so a wide-spaced ring around an empty
  center — adjacent members within radius, diagonals outside —
  is a documented NON-FIRING case when each member's
  self-inclusive count stays at cap. `window_s` is REQUIRED
  and is the SOAK: a crowd — a maximal connected stretch of
  over-cap witnesses, UNION TIMELINE (witness-set changes
  never close an episode; only a frame with no witnesses, a
  non-finite driver sample, or a driver gap does) — only
  becomes a finding when its span soaks past `window_s`;
  sub-soak gatherings are discarded as transients. `driver`
  picks the clock the soak is measured against: the frame
  clock (default) or a game leaf via `driver_resource` +
  `driver_path` + optional `driver_units_per_second`, the
  same both-halves-or-neither grammar and fit checks as
  `pairwise_separation` (rate without a declared leaf, a
  window exceeding the run, sub-frame budgets). Evaluation
  is EVERY FRAME (no sampling cadence — density reads are
  the cost being paid). The finding is WARN-ONLY: it renders
  as an ordinary `violations[]` entry on a status `"Pass"`
  report (there is no informational section), with
  `_meta.unpromoted_rule: true` marking the posture, the
  detail sentence carrying the warn-only disclosure, and an
  `occupancy_episode` block (`sampled_entities`, `radius`,
  `cap`, roster of distinct WITNESSING entities — index AND
  generation, first/worst frames, worst self-inclusive count,
  violating frames — worst-first, capped at 32 with
  `roster_truncated` disclosed). NOTHING about the rule can
  flip run status: `strict_warnings` does not touch it, and
  the rule is excluded from every gating path by
  construction. Vacuity is split: a selector that never
  offered a checkable entity over the whole run emits a
  never-a-crowd NOTE under `occupancy_cap`'s own
  (informational) name — NEVER `vacuous_invariant`, which
  gates — while a within-cap population is simply silent.
  `check`/`value`/`eventually_s`/`path`/`resource`/
  `min_distance`/`region`/`tolerance`/`watch_path`/
  `sampling_s`/`spawn_only` and the bounds fields are
  rejected at load; `radius`/`cap`/`window_s` on other rules
  are rejected too (foreign fields, both directions).
- `eventually_enters`: the at-least-once region-membership
  oracle — the PASS-SIDE counterpart of `forbidden_region`
  (the same inclusive-box grammar: `center` +
  `half_extents`, finite and strictly positive; a translation
  lying EXACTLY on a face counts as inside, and NaN
  translations are never inside — `finite_transforms` keeps
  owning NaN findings, no double-reporting). Where
  forbidden_region proves a traversal did NOT linger,
  eventually_enters proves an intended traversal DID happen:
  menu → gameplay, door → corridor, a courier reaching its
  destination. `target_selector` is REQUIRED (`with_component`
  only; an explicit `all` rejects at load) and names the
  entities the obligation watches; marker plus `Transform`
  (a marked entity without a `Transform` is not checkable,
  the family doctrine). `region` is required. `after_s` and
  `before_s` (both optional, frame-clock seconds) are the
  JUDGMENT WINDOW: only an entry observed at a frame with
  `after_s <= t < before_s` satisfies, and both DEFAULT — a
  defaulted window (0.0 .. the run's duration) is printed in
  every finding, never assumed. There is NO episode and NO
  soak: at-least-once means the grazing one-frame clip
  counts exactly as much as a committed stay (a miss is a
  negative only the run's END can prove, so judgment is
  run-end). `order_selector` (optional) narrows the
  obligation to entities that EVER matched it during the
  window: the no-order form is satisfied when ANY selected
  entity enters (drift-in legitimately satisfies — the
  omniscient-author grammar), while the order-scoped form
  obligates EVERY matching entity individually — one
  entity's entry discharges only ITS OWN obligation, so an
  untasked bystander drifting in cannot mask the tasked
  courier that never arrived (the per-entity-obligation
  doctrine). The miss finding is GATING under the
  `eventually_enters` name, and the detail echoes the
  effective window and the triage evidence (worst
  nearest-approach distance and frame, last observed
  position); its `_meta` carries the `eventually_enters_miss`
  block: the effective `after_s`/`before_s`, the obligated
  count (order-scoped only), and a capped roster of the
  never-entering entities (nearest-first: index,
  nearest_distance, nearest_frame, last_position, last_frame
  — the distance/frame pair absent when every in-window
  observation was NaN, `finite_transforms` owning that
  finding — truncation disclosed). `warn_only: true` downgrades the
  miss to the ADVISORY name `eventually_enters_advisory`
  (informational, never gating — the author's recorded
  choice); the advisory never touches vacuity. A satisfied
  invariant's held record carries the pass-side proof:
  under an `order_selector`, the earliest entering OBLIGATED
  entity's entry (never an untasked bystander's earlier
  drift-in); on the no-order form, the earliest entering
  selected entity — the entry frame, entry position, and the
  first-entry span in frames (grazing one-frame clip vs
  committed crossing), plus the judged in-window frame and
  entity-judgment workload. Vacuity is the loud-failure doctrine, gating
  under `vacuous_invariant` in three shapes: a target
  selector that never resolved a checkable entity over the
  whole run; a declared window that never judged an
  in-window frame (the selector matched, but no checkable
  entity existed inside the window — a window that never
  opened proves nothing); and a declared `order_selector`
  that never matched an entity (an order clause about
  nothing obligates nothing, and a miss under it would read
  as a guarded pass). `check`/`value`/`eventually_s`/
  `path`/`resource`/`min_distance`/`tolerance`/`watch_path`/
  `sampling_s`/`spawn_only`/`allow_if`/`min_distance_from`/
  `window_s`/`driver_resource`/`driver_path`/
  `driver_units_per_second`/`grace_frames`/
  `exclude_components` and the bounds fields are
  rejected at load; `order_selector`/`after_s`/`before_s`/
  `warn_only` on other rules are rejected too (foreign
  fields, both directions).
- `action_effect`: the causal-claim oracle (the judgement
  layer's agreement/relative-frame family, rung 3) — the rule
  for the incident class where a scripted input was supposed
  to MOVE the world and nothing moved: a jump key that
  deaffened, a recall button the drones ignored, a toggle
  wired to a dead system. The author declares the CAUSE (the
  `action`: an injected scripted input), the SUBJECTS
  (`scoped_to`: entities matching a `with_component` selector
  AT the action frame become obligated, bound ONCE — the
  window-opening snapshot), the MEASURABLE (`observable`,
  three forms), and the HORIZON (`window_s`, REQUIRED,
  driver-leaf units; a window the run cannot elapse rejects
  at load — the fit counted from the ACTION frame, not the
  run start: `action.frame / tps + effective window seconds`
  must fit inside `duration_s`). At the action frame the scope binds and every
  obligated entity's observable BASE is sampled; within the
  window each obligated entity's observable must STRICTLY
  advance in the declared direction — leaf form: net delta
  sign; vector form: displacement (settled `GlobalTransform`
  translation, sampled post-update) dotted with the declared
  vector, reaching `min_advancement` when authored (default:
  any strict positive movement); region form: distance to
  the region CENTER shrinking (`toward`) or growing (`away`).
  Judgment is N-of-N and run-end (only the run's END can
  prove an obligation went unserviced): every obligated
  entity must discharge; a single never-satisfied entity
  fires the GATING `action_effect` miss — no advisory
  companion, no `warn_only` this slice — with the worst-first
  `_meta` roster (see the report reference). `ambient:
  "subtract"` declares drift correction: the MEAN directed
  delta of the `ambient_reference` population (bound at the
  action frame, NET of the obligated members) per frame
  against its own bases is subtracted from each obligated
  entity's delta before the direction check — a world
  drifting uniformly makes bare advancement FREE, and the
  subtraction divides exactly that out (the de-scope triggers
  stay loud: a zero-MATCH reference and a never-MEASURED
  reference are both vacuities, never a silent zero). The leaf
  form resolves PER POPULATION, never through a shared chain:
  the obligated side probes the `scoped_to` component first,
  the reference side the `ambient_reference` component first
  (each falls back to Transform, then GlobalTransform) — a
  drift reference is read through its OWN component, never
  through the obligated marker's. The action must name EXACTLY
  ONE authored
  injection (`key` matches `key_presses` kind/code/frame;
  `mouse_button` matches `mouse_clicks`): code matching is
  SPELLING-NORMALIZED on both sides ("space" matches an
  authored "Space" — the same normalizers the driver uses at
  injection), zero matches reject
  at load (the scenario never performs the declared cause),
  and two or more reject too (an ambiguous window opening).
  The window clock inherits the family's driver-gap doctrine:
  a stalled or absent declared driver never CLOSES the window —
  `window_s` bounds only OBSERVED driver advance, so an
  obligation whose driver gaps mid-window stays open until
  the run ends. Vacuity is the loud-failure doctrine in FIVE
  clauses,
  all gating under `vacuous_invariant`: (1) the window never
  opened (the run ended with the action's injection frame
  never reached — a miss on air, a pass unearned; rejected at
  load when the window-fit check catches it, retained as the
  audit's defense-in-depth); (2) a `scoped_to` that matched
  ZERO entities at the action frame (an obligation about
  nothing proves nothing); (3) a declared `ambient: "subtract"`
  whose `ambient_reference` matched ZERO entities at the
  action frame (a drift estimate with no reference
  population divides out nothing and judges nothing); (4) a
  bound, non-empty scope whose observable never resolved for
  ANY obligated member on ANY in-window frame (an obligation
  nothing observable ever discharged — the alternative is a
  silent PASS certifying a causal claim the run never
  observed); (5) a reference population that matched at the
  action frame but never yielded ONE measurable sample across
  the window (the drift estimate folded to the
  nothing-to-subtract zero all run — a silent zero is a stolen
  vacuity verdict). A
  satisfied invariant's held record carries the causal
  story: the action frame, scope sizes, the earliest
  satisfying frame and the best drift-corrected delta
  (see the report reference). `all` rejects for
  `scoped_to` (every Transform-bearing entity including
  static scenery owes movement — a guaranteed miss dressed
  as an obligation); foreign vocabulary rejects at load
  both directions: the action_effect fields (`action`,
  `scoped_to`, `observable`, `ambient`, `ambient_reference`)
  belong to action_effect only, and `order_selector`/
  `after_s`/`before_s`/`warn_only`/`grace_frames` never on
  action_effect.
- `dangling_entity_ref`: the lifecycle oracle (the judgement
  layer's lifecycle family) — the rule for the vanished-
  projectile class: a game component still points at an
  entity the world no longer has (a homing missile chasing a
  despawned target forever, a UI list holding a dead enemy's
  Entity). The author declares the CLAIM by name alone — no
  selectors, no thresholds, no windows: the sweep's scope is
  the game's own type registry (every registered component
  with reflect data that is not engine- or harness-prefixed),
  and the predicate is fixed (every `Entity` leaf reachable
  through reflection must resolve in the live entity table).
  Detection runs POST-UPDATE every frame (the referrer
  stands still while the WORLD changes around it) through TWO
  paths, each pinned by its own twin: the engine's own
  `#[entities]` field enumeration (`ReflectComponent::
  map_entities` fed a recording mapper — the PRIMARY path for
  attribute-marked fields) and a recursive reflect walk over a
  `reflect_clone` (the FALLBACK that alone sees unmarked
  fields — `Option<Entity>`, `Vec<Entity>`, `HashMap<_,
  Entity>` shapes). Findings are GATING, attributed (component
  type + owner entity + target entity), reported once per
  (owner, component, target) triple at first sight and once
  per re-entry after a healed frame. `Entity::PLACEHOLDER`
  (bevy_ecs-0.20.1 src/entity/mod.rs:529) never counts — the
  documented uninitialized-Entity sentinel — and engine-owned
  components (`bevy::`/`bevy_` type prefixes: `ChildOf`
  hierarchy state is the engine's own bookkeeping, never a
  game leak) are exempt by doctrine, as are harness types
  (`bevy_playtest::` prefixes — the digest's own exclusion
  set). Vacuity is the loud-failure doctrine: a run whose
  sweep never judged one reflected component instance (empty
  registry or nothing instantiated) gets a gating
  `vacuous_invariant` finding — never a silent pass. Zero-
  taint by construction: the sweep reads the world through
  `&World` reflection and walks clones, and ALL its
  bookkeeping is driver-loop-local (never a Resource — a
  Resource spawns a world entity in bevy 0.20, which would
  taint the digest twin). Every OTHER rule's reserved field
  rejects on this arm — name-only, both directions
  (`action`/`scoped_to`/`observable`/`ambient`/
  `ambient_reference` never on it either).

### What a `with_component` selector requires of the target type

Every `with_component` selector (and `allow_if` exemptions,
`min_distance_from` anchors) resolves the SAME way: full
registered type path, or an unambiguous final path segment
(with a did-you-mean suggestion for close typos; an ambiguous
short name instead rejects listing the candidates). The same
holds PER MEMBER for `with_component_any` union selectors
(see [Union selectors](#union-selectors-with_component_any)):
the table below applies to each named member of a union.
once the type carries `#[derive(Reflect)]` and has been passed
to `App::register_type` — but what the RULE then does with
the resolved type differs, and that difference decides the
second prerequisite:

| Rule | Membership decided by | `#[reflect(Component)]` needed? |
|---|---|---|
| `pairwise_separation` | archetype (`ComponentId` contains-check) | **No** — registration alone |
| `forbidden_region` (selector and `allow_if`) | archetype / `TypeId` | **No** — registration alone |
| `entity_containment` (target and anchor selectors) | archetype | **No** — registration alone |
| `tracks` (leader and follower selectors) | archetype | **Yes — required for the SELECTOR-COMPONENT read**: leaf resolution goes selector-component first (a marker's own reflect data is tried before the `Transform`/`GlobalTransform` fallbacks), so both sides' markers need `#[reflect(Component)]` to be readable when the authored path addresses their own fields. Note the fallback tiers apply to the `with_component` sides ONLY — the wide (`all`) follower form reads its leaf from the entity's `Transform` alone, so a composed-axis leaf (`0.translation.x`) is unreachable on the wide side (it cannot be probed: there is no selector component to walk), and authoring it starves every pair into clause-3 vacuity |
| `eventually_enters` (target and order selectors) | archetype | **No** — registration alone |
| `action_effect` (`scoped_to`, `ambient_reference`) | archetype | **No** for membership (registration alone) — but the vector/region observable forms read the settled `GlobalTransform` translation, so obligated entities need a `Transform` under a plugin that propagates it; the leaf form resolves through the tracks chain, whose selector-component tier needs `#[reflect(Component)]` when the authored leaf addresses the marker's own fields |
| `derived_transform_consistency` | archetype (child pairs, parents) | **No** — registration alone |
| `nodes_in_bounds` | archetype | **No** — registration alone |
| `spawn_safety` (member and anchor) | archetype | **No** — registration alone |
| `occupancy_cap` | archetype | **In practice, yes** — membership is archetype-decided, but the walker additionally rejects a registration carrying no ReflectComponent data (supplied by `#[reflect(Component)]` — or automatically for `#[reflect(Resource)]` types, which Bevy 0.20 registers the data for), so a plain component type is effectively required to carry the attribute |
| `component_check` | archetype | **Yes — required**: the rule READS component values through reflected-data access; a registered type without ReflectComponent data is an `oracle_error` naming `#[reflect(Component)]` |
| `entity_stagnation` | archetype | **Yes — required**: the digest reads reflected field values the same way |
| `resource_check` / `stagnant_resource` | n/a (`resource` field) | n/a — resources need `#[derive(Reflect)]` + `#[reflect(Resource)]`, which auto-registers the ReflectComponent data the read goes through (Bevy 0.20 reads reflected resources via the component registration); the `#[reflect(Component)]` attribute itself is not the resource-side requirement |
| `dangling_entity_ref` | n/a (the registry is the scope) | **Yes — required to be SWEPT**: the sweep enumerates instantiated components through each registration's ReflectComponent data and walks their values; a registered type without `#[reflect(Component)]` is never visited by the sweep (its `Entity` fields go unchecked — a gap, not a finding; carrying the attribute is what puts a component in scope) |

Consequences worth knowing before the first run:

- A marker component (e.g. `#[derive(Component, Reflect)]` with
  `#[reflect(Component)]`) satisfies EVERY row: derive +
  attribute + `App::register_type` is the universally safe
  form. The registration-without-attribute corner exists only
  for types derived and registered without the component role.
- Naming the wrong KIND of type behaves differently by the
  type's role, and neither path is what you might expect:
  - Plain reflected data (no ECS role attribute) carries no
    ReflectComponent data and no entity ever bears it: the
    marker rules come out vacuous, and the value-reading
    rules reject with the not-a-reflected-component config
    error naming the attribute to add.
  - A `#[reflect(Resource)]` type is a genuine trap: Bevy 0.20
    auto-registers ReflectComponent data for it (reflected
    resource reads go through the component registration),
    and resources are entity-backed — exactly one entity
    bears the type, visible to every archetype walk. The
    spatial marker rules still end vacuous, but only because
    the resource entity carries no `Transform` (no frame ever
    offers a checkable entity). The value-reading rules are
    worse: they READ and judge the resource's fields through
    the auto-supplied data, so a `component_check` or
    `entity_stagnation` pointing a `with_component` selector
    at a resource silently judges it instead of erroring. To
    check a resource, use the `resource` field
    (`resource_check` / `stagnant_resource`), never a
    `with_component` selector.
- Selector resolution runs at first evaluation (frame 0 of a
  run; lint mode resolves once up front and rejects unknown
  names there) and again at every frame — a
  type registered late (after `App::register_type` was called
  mid-run) is picked up on the frames after its registration.

### Scripted-input coordinates and authoring notes

The cursor the bots and scripts move is the harness-owned
`CursorInputResource` position, expressed in **window-space
pixels with the origin at the top-left, +y down** — the winit
convention, not bevy's world-space +y up. Two different
coordinate stories share this space, and conflating them is the
classic first-run mistake:

- `mouse_clicks`/`mouse_motion` coordinates are used **verbatim**
  as window-space positions and deltas — no scaling against
  the window, no headless fallback extent. Authored (x, y) lands
  at exactly that window position (off-window values go where
  they say and picking will ignore them, exactly as a real
  click past the screen edge would). They are **window pixels,
  never world units**: the harness does not own your camera, so
  it cannot convert pixels to your world plane — pin where a
  widget actually renders on screen (capturing a screenshot of
  the running game is the reliable way) before scripting a click at it.
- A `mouse_clicks` entry with **no `x`/`y`** fires **in place**:
  at whatever position the harness cursor currently holds, with
  NO `CursorMoved` and NO `MouseMotion` — the exact message set a
  real OS click without a preceding move produces. Prefer this
  form when the position is irrelevant (or when a motion-reader
  system — camera pan, look controls — must not see a synthetic
  drag): it deletes the compensating-motion hazard at author
  time. An entry WITH `x`/`y` teleports first (legacy behavior,
  preserved for compatibility) — but every synthesized frame
  delta is disclosed in the report as an informational
  `cursor_teleport` finding, so a report reader always sees the
  jumps the scenario performed. A click-in-place with no prior
  cursor position parks at the first-appearance origin (0,0),
  still emitting no motion (first appearance is a teleport, not
  a movement — winit parity).

#### The gamepad: `gamepad_connects` / `gamepad_buttons` / `gamepad_axes`

Scripted gamepad input follows the mouse lists' shape but with a
CONNECT step, because bevy's gamepad pipeline starts at a
CONNECTION EVENT, not at a device read. The bot plays the backend
role exactly as `bevy_gilrs` does in a live run: a
`gamepad_connects` entry spawns the pad entity and writes the
engine's `GamepadConnectionEvent`; the engine's own
`gamepad_connection_system` inserts `Name` + `Gamepad` on the
referenced entity (and `GamepadSettings` via the `require` on
`Gamepad`). Subsequent `gamepad_buttons`/`gamepad_axes` entries
write raw backend-parity events (`RawGamepadEvent` + the dedicated
`RawGamepadButtonChangedEvent`/`RawGamepadAxisChangedEvent`
channels — both, like gilrs) against the FIRST declared pad; the
engine's `gamepad_event_processing_system` folds them into the
`Gamepad` component's digital/analog state and emits the derived
`GamepadButtonStateChangedEvent`, `GamepadButtonChangedEvent`,
`GamepadAxisChangedEvent` and umbrella `GamepadEvent` streams —
exactly the two readable halves every game consumes:

- **Component polls** (`pad.pressed(button)`, `pad.get(axis)`,
  `pad.left_stick()`, ...) — the canonical game API.
- **Derived message streams** — the transition/change events
  menu systems and input replays read.

Because there is no host gamepad backend under the headless
takeover, the bot is the SOLE producer of every gamepad signal —
every observation is bot-attributable. (Fixture apps usually
disable `GilrsPlugin` alongside `WinitPlugin`; a live OS backend
would compete with the script and break determinism.)

**Frame discipline** (enforced at load): the bot writes during
`Update`, and the engine consumes in `PreUpdate` of the NEXT frame
— the same one-frame lag every bot input carries. So the pad
materializes in `PreUpdate` of connect-frame+1, and button/axis
entries must reference frames STRICTLY GREATER than the first
connect frame; an entry at or before it would race the component
insert and be silently dropped by the engine — the loader rejects
it loudly instead (bevy itself tolerates the hole; the harness
doctrine is loud refusal over silent no-op).

**Buttons** are digital writes with `hold_frames` semantics like
`mouse_clicks`: a press writes the raw analog value 1.0 at `frame`
and a release 0.0 at `frame + hold_frames` (default 1). The
engine's `ButtonSettings` thresholds (pressed >= 0.75, released
<= 0.65 — both inclusive, `gamepad.rs:889-898`) turn the pair
into digital state; the digital state
PERSISTS across the hold window (no per-frame repeats — a real
backend's ButtonRepeated stream carries no transition and is
invisible to games anyway).

**Axes** write the authored `value` verbatim through the engine's
`AxisSettings` filter (defaults: deadzone ±0.05 folds to 0, livezone
±1.0 saturates, changes smaller than the 0.01 threshold versus the
stored value are SWALLOWED — author steps ≥ 0.01 apart). Two
numbers leave the engine, and they DIFFER, by design:

- `Gamepad::get` (the component state) reports the RAW authored
  value verbatim (bevy stores `filtered_value.raw`);
- the derived `GamepadAxisChangedEvent` carries the SCALED
dezone-remapped value (`linear_remapping(v, 0.05..=1.0, 0..=1.0)`).

Both are pinned by the delivery twins (`tests/it/input_gamepad.rs`),
including the exact frames. Out-of-range values are NOT rejected
at load: the engine clamps at READ time (`Axis::get` clamps to
[-1, 1], `axis.rs:52-59`; `Axis::set` stores verbatim, `axis.rs:
48-50`) — author in range anyway. NaN/infinite values reject at
load.

The NaN rejection arm has no negative twin BY DESIGN, the same
precedent as the motion/scroll finite guards: scenario JSON cannot
represent NaN or infinity (serde_json rejects them at the number
layer before validation runs), so the arm is defended by
construction — the guard is defense-in-depth for programmatic
(Rust API) scenario construction.

**Delivery-trace finding**: unlike keys and mouse clicks, gamepad
has NO `ButtonInput` channel under the harness's seeding — the
digital state lives ON the `Gamepad` component, which the bot never
touches directly — so the B1 input-trace ledger
(`input_undelivered`) has no gamepad entry to resolve. Gamepad
delivery assurance rides the delivery twins instead (the same
finding as motion and scroll, which also lack a `ButtonInput`
channel).

Rejections at load (mirroring the sibling doctrines): button/axis
entries without a `gamepad_connects` list (events for an
unconnected pad are silently dropped by the engine — loud refusal
instead), entries at or before the first connect frame (the frame-
discipline rule above), unknown button/axis names (with did-you-mean
suggestions — "suth" suggests "south"), NaN/infinite axis values,
and entries at/past the run end. Passive bots may not declare any
gamepad list (the observe-only contract), and multi-bot `bots`
entries may not (v1 fleets drive keyboards only).

#### The scroll wheel: `mouse_scrolls`

A `mouse_scrolls` entry fires a wheel event ONCE on its exact `frame` —
no `repeat_frames`, no hold state, no cursor movement. The deltas
`(dx, dy)` are delivered VERBATIM in the declared `unit` (default
`"line"` — the OS wheel-notch unit a real mouse reports under winit;
`"pixel"` for trackpad-style smooth scroll). `dy` is POSITIVE UP,
winit's convention (scrolling up zooms in, in most games).

Every entry is written through BOTH delivery forms, exactly like
clicks and motion: the raw `bevy_input::mouse::MouseWheel` (which the
`accumulate_mouse_scroll_system` sums into `AccumulatedMouseScroll`,
the canonical zoom-reader API) and the wrapped
`bevy_window::WindowEvent::MouseWheel` (the only form bevy_picking's
mouse backend reads — scrollable-UI games consume this path). A plain
scroll never moves the harness cursor and never synthesizes motion:
motion stays a separate channel, winit parity. An entry MAY declare an
optional cursor position `x`/`y` (both or neither, like `mouse_clicks`)
— the harness teleports to that position before firing the wheel on
the same frame, so a picking-driven scroll consumer (a bevy_ui list, a
picking-based zoom overlay) sees the pointer over its target without a
separate `mouse_motion` park. Without a position, a picking-driven
scroll consumer needs a PRIOR cursor park — a leading `mouse_motion`
(or `mouse_click`) entry putting the cursor over the UI before the
first scroll — to populate the hover state; without it a scroll-only
scenario silently never hits the UI (see the frame-0 parking note
below for where the cursor starts).

Rejections at load (mirroring the sibling doctrines): a zero-delta
entry (both `dx` and `dy` zero — a silent no-op), NaN/infinite deltas,
a half-specified position or NaN/infinite position coordinates, an
unknown `unit` name, or an entry starting at/past the run end.

#### Steering forms: `turn_to` and `aim_at_point`

A `mouse_motion` entry may declare a **steering program** instead
of raw `dx`/`dy` — the two forms exist so turn scenarios stop
hand-computing trig in JSON (derive the yaw on paper, divide by
sensitivity and frame count, embed a magic pixel constant):

- `turn_to: {yaw_radians, radians_per_pixel}` — sweep the
  accumulated yaw to an ABSOLUTE target in the shortest arc,
  ending exactly at it, as a uniform per-frame delta ramp over
  `repeat_frames` frames.
- `aim_at_point: {from: [x,z], to: [x,z], yaw_zero_radians,
  radians_per_pixel}` — compute the target the same way from
  authored geometry (`yaw_zero_radians + atan2(to.x - from.x,
  to.z - from.z)`) and delegate to the identical sweep path.
  Headings use the `atan2(x, z)` convention: -Z is π, +Z is 0,
  +X is π/2; `yaw_zero_radians` is the heading the actor faces
  when accumulated yaw is 0 (an actor spawning facing -Z
  declares π).

Both compile to the **same raw delta stream** an author could
have written by hand (`compile_into_deltas`, at load) — the
driver's consumption path, the winit-parity timing, and every
existing pin are untouched, and a compiled scenario replays
bit-identically to its hand-written equivalent.

Authoring contract, the parts that can bite:

- **`radians_per_pixel` is your game's look sensitivity** and is
  REQUIRED, nonzero: the yaw contribution of cursor dx is
  unknowable without it, and a guessed default would silently
  aim wrong (the same doctrine that rejects `repeat_frames: 0`).
- **Yaw accumulates from prior motion entries only** — authored
  prior turns must appear EARLIER in the same `mouse_motion`
  list; each entry's sweep accounts for everything the list
  declared before it (per-entry sensitivities, summed in order).
- **Raw and steering entries cannot mix** in one list: a raw dx
  has no declared scale, so the accumulated-yaw accounting would
  have to guess — the mix rejects at load. Express the raw
  segment as a `turn_to`, or drop the steering entries.
- Exactly one of dx/dy, `turn_to`, `aim_at_point` per entry
  (half-specified raw pairs, empty entries, multi-program
  entries all reject, mirroring the clicks' pair-form doctrine).
- `aim_at_point` `to == from` rejects (a coincident aim has no
  defined heading). Pitch is out of scope: compiled entries emit
  `dy = 0.0` (a pitch-carrying aim is a follow-up tier).

Two timing facts worth encoding in the first scenario draft:

- **Frame-0 parking**: the cursor sits at the window origin
  `(0, 0)` — the top-left corner, not a centered position —
  until the first click or motion script applies, and
  `mouse_motion` deltas accumulate from that origin when no
  click teleported first. Any UI depending on hover state sees
  "no hover" at frame 0; script an explicit first-frame click
  or motion if a centered or moved starting point matters (a
  game camera that pans toward the cursor at the window corner
  from frame 0 will drift diagonally — observed in practice,
  and worth a stabilizing first-frame input when authoring).
- **Held-click interplay**: scripted `hold_frames` is a minimum
  of 1; scripted holds refcount per physical button so overlapping holds
  the same button — `Released` fires only when the last holder
  never clear one another
  releases at the later of the two expiry frames.

## Scenario-authored captures (`captures`, the walkthrough build)

The `captures` list authors screenshot moments for the generated
walkthrough: each entry describes WHEN a capture fires and HOW its
PNG lands on disk. The whole surface requires the
`screen` cargo feature (default-off); a build without
the feature REJECTS any scenario that authors captures at load —
parsed-but-never-fired captures would silently vanish as missing
PNGs, and the harness refuses to guess (see
[Rejection at load](#rejection-at-load)).

Each capture declares exactly one trigger form:

- `frame`: an absolute 0-based driver tick.
- `on_event`: fires whenever the named message type is WRITTEN.
  The value is the message type's SHORT NAME — its final path
  segment (`ObjectiveWon` for `my_game::events::ObjectiveWon`) —
  resolved at run start against the game's registered message
  channels (`app.add_message::<T>()` — the registration the game
  needs anyway to send the event). Detection is a per-frame
  change-tick poll on the channel's wrapper resource: NO Reflect
  derive on the event type, no payload inspection — "any
  `ObjectiveWon` written this frame". Same-frame multi-sends
  coalesce to ONE occurrence, and likewise writes during a
  capture that is still in flight coalesce into the next
  occurrence once the slot re-arms — a write landing in a window
  that never re-arms before run end is missed (v1 honest gap: one
  screenshot per occurrence that can land). An unresolvable
  short name (typo / never added / ambiguous final segment)
  rejects the run at start with a message naming the tag and the
  authored name; a build whose dependency graph lacks
  `bevy_ecs/debug` (component names masked) rejects with a
  count-diagnostic and the remediation — masking is a graph-wide
  property, so when it holds, ALL name resolution fails. An
  armed event that never fires across the run surfaces as a
  gating `capture_unfulfilled` finding naming the tag AND the
  event name. Like `on_transition`, an event capture re-arms
  after landing and fires on EVERY occurrence, with
  `settle_frames` applying per occurrence.
- `on_transition`: fires when a reflected resource transitions —
  `{ "resource": ..., "field": ..., "from": ..., "to": ... }`
  with short-name resource resolution; `from`/`to` are optional
  reflect-compared values (an absent side matches any change), a
  missing `field` watches the whole resource, and the FIRST
  observation establishes the baseline (never fires on it). A
  transition capture re-arms after landing and fires on EVERY
  subsequent occurrence.

Shared fields: `settle_frames` waits N frames after the trigger
before the request dispatches; `tag` is the scenario-unique,
filename-safe PNG stem; `caption` is optional manifest prose
(carried VERBATIM into the walkthrough document — trusted
scenario input, not sanitized; a caption is markdown of the
author's choosing); `expect_clear: true` opts this capture out
of the black-capture tripwire.

Load-time discipline (all rejected loudly, never warned):

- exactly one trigger form per capture;
- tags non-blank, filename-safe, unique within the scenario
  (duplicate tags would overwrite each other's PNGs);
- `frame` captures whose settled frame (`frame + settle_frames`)
  falls past the run's total tick budget reject — they can never
  fire;
- two frame captures colliding on the same settled frame reject
  (one screenshot request per render frame — the upstream wire
  drops duplicate-target requests).

Runtime behavior:

- The capture camera is a full clone of the selected game camera
  (exactly-one → take; else the highest-`order` window camera)
  retargeted to a private offscreen image from birth; ambiguous
  or missing candidates surface as a `capture_unfulfilled` finding
  naming them.
- Adjacent-frame captures queue through the one-in-flight
  discipline (a blocked request retries every tick — sticky); no
  authored capture is dropped without a finding.
- Persistence: `<tag>_<requested_frame>.png` plus a
  `captures.json` manifest (sorted by requested frame, header
  counts expected-vs-landed) under a run-indexed exclusive-create
  directory `<captures_root>/<scenario>/<n>/` (default under the
  OS temp dir). Manifest write failures are findings, never
  silent degradation. An empty `captures_root` selects the
  default root; the field is per-scenario, not an env var.
- **Honest v1 gap**: multiple simultaneous game cameras render a
  composite the single capture camera cannot reproduce
  faithfully — author one view per capture moment for now.

### Attestation and the deterministic manifest

Every landed capture's report row is ATTESTED — self-describing
evidence, additive fields only (`schema_version` stays 1;
pre-attestation rows deserialize with the fields absent, which
reads as `captured`, the only outcome those rows could carry):

- `status` — the honest persistence outcome: `"captured"`
  (the PNG persisted) or `"capture_failed"` (the capture
  LANDED but its evidence could not persist: PNG write
  failure or outdir allocation failure). A failed capture's
  row KEEPS its digest — the pixels were read back before
  persistence failed — and the `capture_unfulfilled` finding
  rides `violations` as before; never-landed captures stay
  violations-only (no speculative rows).
- `digest` — the `phash_4b` perceptual hash of the readback
  pixels. **What the digest proves**: that the same pixels
  flowed through the same camera at the same frame on this
  machine. It is RENDERER-DEPENDENT — llvmpipe CI and local
  Metal may produce different pixels for the same scene, so
  digest equality is a same-rig claim, never a cross-machine
  pixel-truth claim. A `digest: null` never appears silently:
  either the row's `status` is `capture_failed`, or the row
  carries `digest_absent_reason: "unreadable_pixel_data"`
  (degenerate readback bytes — the hash refuses to guess).
- `width` / `height` — the captured image's pixel dimensions
  (needed to interpret the 8x8 hash cells, and to sanity-check
  manifest diffs). Equals the authored `captures_resolution`
  (default 1280x720).
- `png_file_name` — the persisted PNG's file name; with
  `outdir` it locates the evidence file unambiguously.
- `state_digest_at_frame` — present only when the scenario
  authored `record_digest: true`: the run's broadened state
  digest at the capture's requested frame, welding the visual
  evidence to the state evidence at the same frame.

The manifest (`captures.json`) carries the same rows, so its
DIFF is the deterministic visual-regression check:

- **How to compare two runs**: run the same seeded scenario
  twice (the same machine, the same renderer) and `diff` the two
  `captures.json` files. Equal files mean same tags, same
  frames, same digests, same sizes — the walkthrough did not
  visibly drift. A differing digest names the exact capture
  where pixels changed. Nothing in the manifest is masked.
- **Run-stable fields** (identical across two seeded runs on the
  same rig): `tag`, `requested_frame`, `landed_frame`,
  `digest`, `width`, `height`, `png_file_name`, `status`,
  `caption`, `tripwire_status`, `digest_absent_reason`,
  `state_digest_at_frame`.
- **Run-allocated fields** (never compared): the report row's
  `outdir` — its index is allocated per run — and the on-disk
  location it names. The manifest contains NEITHER, which is
  why two manifests of the same seeded run are byte-identical.
- **Never commit goldens**: digest drift is DISCLOSURE, never a
  gate. Renderer differences (llvmpipe vs Metal) legitimately
  shift pixels, so no cargo test may hang a verdict on digest
  equality — compare two manifests of runs YOU control, never
  committed expected bytes (the vacuous-pass doctrine forbids
  golden-image gating).

Two gating rules ride the findings surface:

- `capture_unfulfilled`: an authored capture that never lands
  (renderless app, missing camera, or a stranded request)
  reports its tag and why — a loud boundary, never a silent
  pass, never a crash. Exception (settle prelude, `settle_assets: true`):
  an `on_event`/`on_transition` occurrence that happened ONLY during the
  unrecorded settle window is neither photographed nor reported
  unfulfilled — blaming the game for a capture the harness chose not to
  take would be false evidence; frame-trigger captures stay
  post-settle-relative.
- `capture_clear_trap`: a landed capture that is ≥99% the
  effective clear color (camera override or the world's
  `ClearColor`, ±3 per channel, never luminance) is almost
  certainly a renders-nothing proxy or a fade to black — gating
  unless the scenario says `expect_clear: true`.

## Explorer auto-captures (`explore_captures`)

`"explore_captures": N` turns the explorer's free walkthrough into
screenshots automatically: every NEW place the explorer first
reaches enqueues a capture (auto tag `explore_<k>`, auto caption
naming the place ordinal and the first-reach frame), up to N
total. There is nothing to author beyond the number — no frames
to guess, no event names to resolve; the bot's own exploration
chooses the moments.

Rules:

- Absent = off (byte-identical behavior). `0` rejects (a no-op
  masquerading as configuration); `> 512` rejects (each capture
  is a real render; bound the walkthrough).
- Requires an explorer bot: the field promises NEW-PLACE moments
  and only the explorer first-reaches places; any other bot set
  rejects at lint with a message saying exactly that. A PASSIVE
  explorer is equally vacuous (passive bots archive nothing) and
  rejects the same way — as does a battery run whose external
  `bot_overrides` flip the bot passive (re-linted after overrides
  act).
- Requires the `screen` feature, like `captures` (the same
  engine, the same load-time rejection without the feature).
- Auto captures participate in the one-in-flight dispatch
  discipline and the black-capture tripwire (a black explore
  capture IS a real finding — the bot reached a place whose
  screen never drew). They are INFORMATIONAL on unfulfillment:
  a late new-place whose shot cannot land before run end never
  becomes a gating `capture_unfulfilled` violation — the bot DID
  reach the place; the shutter ran out of runway. The loss is
  disclosed honestly instead: the report carries
  `explore_captures_issued` (every shot enqueued), and the
  SUMMARY prints `explore captures: K/L landed` — issued (L)
  minus landed (K) is exactly the shots lost to the runway, with
  an explicit `[note: ...]` when any were lost.
- Tag reservation: the engine mints `explore_<zero-padded digits>`
  (`explore_000`...) for auto captures. AUTHORED tags matching
  that exact shape reject at lint (they would be misattributed to
  the auto ledger); plain `explore_cave`-style tags stay lawful.
- PNGs land under the same run-indexed outdir as authored
  captures (`<captures_root>/<scenario>/<n>/explore_<k>_<frame>.png`).
- The battery parent can enable the feature WITHOUT any scenario
  document: `BEVY_PLAYTEST_EXPLORE_CAPTURES=N` in the parent's
  environment, traveling to the child as the external parameter
  `battery_explore_captures` (see
  [Parameterization](#parameterization-params-preset-external-layer)).
  Provenance is stamped on the report via `effective_params`.

## Settle prelude (`settle_assets`, issue #299)

Games with asynchronous startup asset instantiation (GLB roots spawned
when loads complete, custom loaders, deferred scene instancing) can
fail `verify_replay` nondeterministically: one pass reaches recorded
frame 0 with the world constituted, the other without it — the
page-cache race. The settle prelude fixes the OPT-IN case by pausing
the start of recording until the GAME asserts readiness:

- `"settle_assets": true` — the driver runs an UNRECORDED pre-frame-0
  phase before the recorded tick loop: the first (Startup)
  `app.update()` with zero simulated-time delta, the T1 `ensure`
  application, the replay snapshot restore, then further zero-delta
  updates until the game marks the readiness hook
  (`bevy_playtest::PlaytestSettleReady::mark_ready(&mut World)`; a
  game that knows loading failed calls `fail(world, reason)` instead).
  Recorded frame 0 is then the first post-settle tick, with full
  oracle/capture observation.
- `"settle_deadline_s": number` — the WALL-CLOCK settle deadline
  (default 30 when settle_assets is true). Checked COOPERATIVELY
  between settle updates: an infinite hang inside one `app.update()`
  is not preemptible by it (as with any normal-run hang). The deadline
  timer starts AFTER the first (Startup) update and the ensure/snapshot
  work, so slow startup does not consume deadline budget (the report's
  `updates` count still includes that first update). Note the corollary
  for metrics: `wall_time_s` measures the RECORDED run only — the
  settle prelude (including a timeout that consumed up to the deadline)
  is excluded from it. A game that
  never marks ready within the deadline fails LOUDLY with a GATING
  `settle_deadline` finding; a game that calls `fail` fails with a
  GATING `settle_failed` finding naming the game's reason. There is no
  silent pass: the outcome also lands in the report's `settle` block
  (see the report reference).

Hard rejects (each has a lint twin):
- `settle_assets: true` with `simulated_time: false` — the zero-delta
  prelude is incompatible with wall-clock soak semantics.
- `settle_deadline_s` present while `settle_assets` is false; and
  `settle_deadline_s` non-finite, `<= 0`, or above 300 (the deadline
  is a runaway guard, not a soak budget).
- `settle_assets: true` with `schedule_shuffle_seed` or
  `order_fragility` — their digest comparisons span the settle window.

Explicitly ALLOWED (the primary use): `settle_assets: true` with
`verify_replay: true`, plus `ensure`, `captures`, `record_digest`,
snapshots, and normal bots.

How the game marks readiness:

```rust
use bevy_playtest::PlaytestSettleReady;

fn mark_ready_when_constituted(
    roots: Query<&WorldAssetRoot>,
    mut world: &mut World,
) {
    if roots.iter().all(|r| r.is_some()) {
        PlaytestSettleReady::mark_ready(&mut world);
    }
}
```

Games should mark ready when the CURRENT world is constituted, and
keep pre-ready update behavior idempotent/convergent (or gate gameplay
on their own readiness state): zero-delta settle updates repeat
arbitrarily many times. Hook persistence is per-EPISODE scope: each
replay episode builds a fresh App, so a fresh episode starts with a
fresh Pending hook and the game re-marks readiness there; only a
snapshot RESTORE within the same episode can carry an already-ready
hook over (insert-if-absent keeps it ready).

Document-only limitations (allowed, no rejection):
- Zero-delta freezes Bevy `Time` only — NOT the number of updates or
  wall-clock state (`Instant::now`, audio-device clocks). Game systems
  still execute during the settle window and can observe a partially
  loaded world; the readiness hook is the game's assertion that this
  is safe. Settle update counts may legitimately differ between replay
  passes and are never a determinism signal.
- `on_event`/`on_transition` capture occurrences that happen ONLY
  during the settle window are never photographed (the window is
  unrecorded) and never reported `capture_unfulfilled`; authored
  `frame` triggers are post-settle-relative (`frame: 0` is the first
  post-settle tick).
- Explorer discovery/coverage starts from the settled world at
  frame 0.
- An `ensure` selector that only matches an entity spawned DURING the
  settle window still hits the apply-time zero-select rejection (ensure
  applies at T1, before settle, not after).
- Liveness/progress timing starts at frame 0; startup hangs are
  disclosed only by the settle deadline. Settle updates count in
  neither `frame_count`, `duration_s`, nor `EMIT_WARMUP_FRAMES`.
- Mid-run streaming loads and entity/spawn ORDER are not settled:
  concurrent loads may complete in IO-scheduling order, so entity IDs,
  `Children` order and iteration-order-sensitive game logic can still
  diverge between passes. Games that need entity-keyed determinism
  should load/instantiate in a deterministic order (or key behavior on
  stable identifiers, not query/entity order). The harness cannot sort
  a game's spawner; settle makes the WORLD-CONSTITUTION timing
  deterministic, not the spawn order.
- `ReplayPass` (`bevy_playtest::ReplayPass`, `Pass::A`/`Pass::B`) is a
  harness resource inserted before the first update of every run —
  pass A for plain runs and the first verified pass, pass B for the
  second verified pass. Games/twins MAY branch on it for DIAGNOSTIC
  purposes only; production game behavior must never depend on it.
  Both it and `PlaytestSettleReady` are `bevy_playtest::` types:
  invisible to the state digest and capability census.

## Informational consistency oracles

Two built-in rules run without any authored declaration and ship
**informational** (they render ordinary `violations[]` entries on a
`Pass` report, never gate, are not escalated by `strict_warnings`, and
are excluded from benchmark recall/false-alarm scoring):

- `order_fragility` — opt-in order-fragility check (`order_fragility` scenario
  field). Runs the scenario once in canonical schedule order and once per
  deterministic `ScheduleBuildSettings::shuffle_seed` in fresh Apps (in-process
  via `bevy_playtest::order_fragility::run_scenario_order_checked`, takeover via
  fresh child subprocesses), comparing broadened per-frame state digests and
  pass statuses. Before seed runs, a same-order canonical control pass repeats
  canonical order in a fresh App: if that diverges, hidden nondeterminism is
  present even without schedule-order changes, so per-seed findings are
  withheld and one informational `order_fragility_inconclusive` disclosure
  explains why. When the control matches, a divergence reports one
  informational `order_fragility` finding per seed with target `seed:<n>` and
  the first differing frame + hashes, naming the likely cause: systems whose
  relative order is unconstrained by `before`/`after`/`.chain()`. The check
  requires `single_threaded: true` and `simulated_time: true`, rejects
  combination with `verify_replay` or `schedule_shuffle_seed`, and pins seeded
  bots, single-threaded execution and simulated engine time. Game-owned
  randomness and direct wall-clock/SystemTime reads are NOT universally
  intercepted (unless the deterministic OS-randomness shim is preloaded); the
  same-order control is the false-accusation guard and finding details say
  this explicitly. Canonical crashes are crash-exempt: no seed children run
  and `order_fragility_checked` is `false`. Informational initially (never
  gates); promotion requires validation on clean fixtures and planted
  order-dependency bugs. `schedule_shuffle_seed` is the lower-level single-run
  knob that applies one seed without the dual-run comparison. Absent = no
  shuffle and no extra runs; default reports stay byte-identical.
- `resource_world_mismatch` — always-on, run-self-learned resource/world
  consistency. It observes generic game-only resource changes (reflected
  canonical value hashes, plus ECS change ticks for plain unreflected
  resources) and component-kind lifecycle deltas (ECS archetype entity
  counts, so no `Reflect` registration is required; engine `bevy_*` and
  harness `bevy_playtest::` types are ignored). Resource→lifecycle and
  lifecycle→resource associations are learned independently: each
  direction needs at least 4 of its own events with >=90% coincidence in
  the same or ±1 frame (covering Commands-flushed despawns). Only
  established directions are checked, so a pair may have one direction
  established and the other not; drift reports resource, component kind,
  frame, delta, and learned coincidence evidence. Pairs with no
  established direction stay silent (zero-evidence silence).
- `radio_group_selection` — **`takeover` feature only** (no-op in
  in-process-only builds where bevy_ui/bevy_ui_widgets are not linked).
  After each settled frame, a `RadioGroup` (or sibling `RadioButton`
  selection group under one parent) must have at most one
  `bevy_ui::Checked` radio button. Two or more means an app inserted the
  new selection without clearing the old marker (the game_menu
  `focus_marker_not_updated` bug class).

Both rules require CI benchmark validation (clean fixtures must have
zero informational mismatches; recall measured on the healthy-phase
breakout patches) before any separate decision to promote them to
gating.

## World-state seeding (`ensure`, the walkthrough build)

The `ensure` section seeds world state before the harness hands
control to the game: it plants resources, spawns entities, and
patches existing ones, all through the reflected-type vocabulary
the invariants already use. Seeded state is GAME state in every
downstream sense — oracles judge it, fingerprints cover it, the
minimizer carries it — so a seed that trips an invariant fails
the run exactly as if the game had drifted there itself.

<!-- doc-lint: skip — the fragment below illustrates the ensure
     grammar only: an embedded key, not a standalone document -->
```json
"ensure": {
  "entries": [
    { "name": "score",        "op": { "resource": { "resource": "ScoreBoard",
        "value": { "points": 42 } } } },
    { "name": "spawn_body",   "op": { "spawn": { "components":
        { "Transform": { "translation": { "x": 3.0 } } } } } },
    { "name": "patch_anchor", "op": { "patch": { "select": "Anchor",
        "components": { "Transform": { "translation": { "x": -7.0 } } } } } }
  ]
}
```

Every entry carries a scenario-unique `name` (a stable key for
reports, minimizer verdicts, and error messages — duplicates
reject at lint) and one `op`:

- **`spawn`** — `components` maps type names to partial component
  values (the same reflect-path JSON the invariants' `path`
  grammar walks). Authored keys hydrate; everything else takes
  the type's own defaults (FromReflect default-merge for types
  that opt in, `Default` + apply otherwise). A type with no way
  to fill the gaps (no `#[reflect(Default)]`, no `FromWorld`, and
  a value that `FromReflect` cannot complete) must be authored in
  full: a partial value rejects at lint and at run start, naming
  the entry and the missing fields. Multiple components land on
  ONE new entity.
- **`resource`** — `resource` names the reflected resource type,
  `value` is its partial value. The resource must already be
  initialized in the world (`init_resource` / `#[reflect(default)]`);
  seeding never initializes it for the game — racing the game's
  own init order would be a lie about the world the game runs.
- **`patch`** — `select` is an EXACT `Name` match (the component
  name, not a selector grammar), `components` are the partial
  values to overlay. EVERY entity carrying that `Name` patches —
  collisions are disclosed by count in the report, not errors.
  Selecting ZERO entities rejects the run at apply time (the
  seed silently never happening is the hazard); at lint it is
  advisory-only, since lint's warm-up world need not match the
  real run's spawn set. A patch only edits components that are
  already there: if any selected entity lacks a named component,
  or the component is immutable, the run rejects at apply time
  naming the entry (use `spawn` to add components).

**Tuple structs** (newtypes such as `struct Health(u32)`) are
authored as objects keyed by field index: `{"Health": {"0": 5}}`.
Any other key — a field name, an index past the last field, a
padded index like `"00"` — rejects the entry, just as an unknown
struct field does. Indices must also run from `"0"` with no gaps,
for patches and spawns alike: to set only the second field of
`struct Stats(u32, f32)`, author `{"0": ..., "1": 2.5}`, not
`{"1": 2.5}`. A leading prefix (`{"0": 7}`) is fine: a patch
leaves the remaining fields untouched, a spawn fills them like any
other partial value.

**Timing**: entries apply at T1 — after the driver's first
update (so `Startup` schedules have run and the game's own
initial entities exist to be patched), before the second. The
recorders that run after each update returns see the seed from
frame 0: the state digest and fingerprint, and the invariant
baselines taken there (spawn_safety's initial scene, the temporal
operators' first sample), so a seeded entity or value is part of
the starting scene, not an in-run change. Checks that run as
systems inside the update (frame timing, frozen world,
nodes_in_bounds, NaN and bounds oracles) judged frame 0 before the
seed landed and first see it on frame 1, so a one-tick run never
puts a seed in front of them: give a seeded scenario at least two
ticks. The report's `ensured` block echoes `seed_frame: 1`
(applied at T1, before the second update).

**Union-or-nothing**: resolution happens twice, and every entry
must resolve before ANY applies — one bad entry rejects the whole
scenario, naming the offending entry and cause (union-or-nothing,
the Q5 chain):
- at **lint** (offline walker: shape findings — duplicate names,
  empty lists; then the registry probe inside the built binary:
  unknown types, unresolvable paths, noun mismatches), and
- again at **run-start**, against the booted registry — lint
  findings never certify run-time resolution (R1-3).

An unseeded scenario runs byte-identically to the pre-ensure era
except for the absent `ensured` report key — the additive-field
doctrine.

For the authoring disciplines (why `patch` selects by `Name`, the
STAY-ZERO anti-example and when seeding a judged leaf is wrong),
see [seed world state](../how-to/how-to-seed-world-state.md).
