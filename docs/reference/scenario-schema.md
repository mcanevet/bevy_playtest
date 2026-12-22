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
  "bot": {                       // required: the scenario's bot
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
    "passive": true               // optional, any bot: emit NO inputs — intentional
                                   // observe-only run; permits the empty input lists
                                   // (which otherwise reject) and rejects any declared
                                   // inputs alongside it
  },
  "tps": number,                  // default 60; range 1..=1000
  "simulated_time": boolean,      // default true
  "single_threaded": boolean,      // default true
  "strict_warnings": boolean,     // default false
  "prelude_errors_gate": boolean, // default true; when false, prelude-phase
                                  // ERROR logs are reported with phase "prelude"
                                  // but are informational rather than gating
  "required": boolean,            // default false
  "end_when_all_witnessed": boolean, // default false; early completion after resource/component witnesses, inputs and window
  "observation_window_s": number, // optional seconds after all witnesses+inputs before early end (requires end_when_all_witnessed)
  "duration_s": number,           // default 15.0; max 3600
  "verify_replay": boolean,       // withdrawn: true is rejected at validation
  "ensure": {                    // optional: world-state seeding (see the
    "entries": [                 // ensure section at the bottom)
      { "name": "string", "op": { "spawn" | "resource" | "patch": ... } }
    ]
  },
  "record_digest": boolean,       // default false; record per-frame broadened state digest
  "schedule_shuffle_seed": 1,     // optional deterministic ScheduleBuildSettings::shuffle_seed for every schedule; requires single_threaded: true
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
    }
  ],
  "oracles": ["string"],          // rejected: oracle selection not implemented
  "liveness": {
    "mode": "real_time",          // "off" rejected: not implemented
    "timeout_s": number,          // default 2.0 (capped to duration_s when omitted on shorter runs); must span at least one frame and be <= duration_s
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
      "require_surface": false    // declare progress: opts the scenario into
                                   //  progress findings — an empty verifiable
                                   //  surface is reported warn-only
                                   //  (progress_surface_empty), never Fail
    }                             // a stall gates (stalled_progress) only when markers,
                                   //  include_paths, mode "markers" or require_surface
                                   //  declare progress; an undeclared scenario is
                                   //  silent (rules-audit demote), as it is about
                                   //  an empty surface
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
`path`; `component_check` resolves the path on the selector
component first, then on the entity's `Transform`.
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
"component" even for a `resource` field (the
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

## The explorer bot (`bot.type: "explorer"`)

The explorer is the default bot of the built-in battery. It drives input
through the action queue, observes the game's reaction to each action,
and picks what to try next on the current screen:

- **Evidence tiers**, strongest first: `declared` (authored
  `raw_surface`, input-manager bindings, UI widgets and pointer
  observers), `code` (keys and pads named in the game's sources),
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
  pads, an explicit list (even empty) narrows them. When `ShiftLeft` is
  declared, discovered declared clickable targets also get a
  shift-click candidate; when `ControlLeft` is declared, declared
  draggable targets also get a ctrl-drag candidate (left modifier and
  left mouse button only; no modifier gestures are sprayed on blind or
  hittable targets).
- **Report:** the run carries a `coverage` block (places reached,
  candidates seen/tried/reacted/never-tried overall and per evidence
  tier, and a bounded sorted never-tried key sample). `frozen_world` is a diagnostic-only
  world-scale heuristic (reported under `diagnostics`, never gating) and
  becomes honest about idle menus: while the explorer still has untried
  candidates on the current surface, its input produced a reaction within
  the last 300 frames, or it is still actively emitting probes after
  exhausting the surface's first pass, a visually-silent world reports
  the `frozen_world_idle` diagnostic ("idle with N untried
  candidate(s) — waiting for input?" or a recent-reaction/still-probing
  variant) instead of the plain `frozen_world` soft-lock diagnostic.
  Continued probing is bounded to twice the grace window (1800 silent
  frames at the 900-frame battery grace, above the clean mines benchmark's
  longest ~1286-frame inert-probe lull and well before its 5000-frame
  budget). Once every candidate is tried, no recent input reaction
  exists, and either the explorer has stopped probing or that bound
  expires, the plain `frozen_world` diagnostic applies; other bots use
  the plain diagnostic too. Neither form ever gates the verdict. The
  phantom-write path preserves the same 1800-frame probing bound but
  filters reactions that predate the current phantom streak (they
  explain the start of the silence, not live input during it) and also
  measures the probing grace from when the surface first reached zero
  untried candidates (`phantom_probe_start_frame`), so an isolated
  restart reaction cannot renew the clock forever. The plain frozen
  path keeps the raw pre-streak reaction signal so clean menu and
  loading-screen advisories remain unchanged.

## Required journeys

`"required": true` marks the scenario as a required journey. The report
carries `required_journey: true`.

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
  (e.g. `custom`, and other retired kinds) and unknown bot
  types (e.g. `pursuit`, `replay`) fail deserialization naming the
  offender. Rule-scoped reserved fields reject with `Rejected` naming
  the invariant: the resource vocabulary (`resource`) is meaningful only
  on `resource_check`, and binding it to `component_check` or
  `nodes_in_bounds` fails at load. Blank string fields (`path`,
  `resource`) reject at load too: a blank reflect path resolves the
  resource root, never a numeric leaf.
- **Invalid values** reject with specific `Rejected` errors:
  `tps` outside 1..=1000; `duration_s` non-finite, ≤ 0, or > 3600;
  total ticks (`duration_s × tps`) > 10,000,000; simulated-time frame
  duration > 0.250 s (i.e. `tps` < 5 — `Time<Virtual>`'s max_delta
  clamp would silently distort dt); `liveness.timeout_s` non-finite,
  ≤ 0, shorter than one frame at the scenario's `tps`, or greater than
  `duration_s` (unconditional on the effective value; an omitted
  default is normalized to `min(2.0, duration_s)` and battery duration
  overrides clamp the timeout alongside `duration_s`); seconds→ticks
  conversions are checked rather than
  saturating (overflowing values such as `1e30` reject);
  `schedule_shuffle_seed` with `single_threaded: false`; authored
  `liveness.progress` mis-sizing (window ≥ `duration_s`, sampling slower
  than one frame, sampling ≥ window, non-finite/negative values,
  `markers` mode with an empty marker list — the default progress
  config is exempt from the duration-coupled checks so it can ride
  along short smoke runs); scenario
  `name` outside `[A-Za-z0-9_-]` (it is embedded in report file names —
  path safety); broken bound pairs; typo'd or empty key lists; neither
  bot declared.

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
  scenario validator. An unknown member is NOT caught at load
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
- **Path features are union-or-nothing**: rules whose data
  reads walk a path (`component_check`) probe EVERY named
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

Which sides accept a union: `nodes_in_bounds` (`target_selector`),
`component_check` audit tiers and the `resource_check` audit filter
(per-name reflective tiers, membership-gated: an entity is judged
once, by the FIRST tier whose marker it actually carries — authored
order breaks the dual-marker tie; an entity carrying no member is
judged by none). The `with_component_any` prerequisites are per MEMBER
the same as the `with_component` row for that rule (see the table
below); a marker component (`#[derive(Component, Reflect)]` with
`#[reflect(Component)]`) satisfies every row for every member.

## Invariants

- `nodes_in_bounds`: per-entity AABB check on every entity with a
  `Transform` (zero-annotation);
  bounds are per-axis (`min_x`/`max_x`/`min_y`/`max_y`/`min_z`/`max_z`),
  each defaulting
  to ±1000 when unset. The invariant's `name` must not look like a
  bevy entity debug string (`3v1`) or the literal `entity` — the name
  doubles as the gating finding's target, and such a name would collide
  with the canonicalized entity target used by the advisory runaway
  diagnostic (which is never a gating finding). A `target_selector:
  {"with_component": {"name": "..."}}` narrows the check to entities
  carrying that named registered component (full type path or an
  unambiguous short path — same resolution rules as
  `component_check`, ambiguity and unknown names reported as
  `oracle_error`); an invariant that never matched a checkable entity
  is `vacuous_invariant`. Gating for bounds is per-axis through this
  declared invariant on the selected actor set (`all` or
  `with_component`); the global runaway heuristic is advisory only.
  That heuristic runs on all entities regardless of invariants or
  tagging and reports under `diagnostics` (never gating). Its box is
  ±1000 on x/y/z unless the scenario declares bounds: EVERY declared
  `nodes_in_bounds` box widens the heuristic box per axis — the
  effective extent of an axis is the maximum of 1000 and the absolute
  values of all declared `min_i`/`max_i` across all bounds invariants
  (a per-axis union of the declared boxes with the default; an axis no
  invariant declares stays at ±1000). So a declared world is never
  reported for playing inside itself, while an entity leaking past even
  the declared box, still moving outward, still gets a runaway
  diagnostic. With nothing declared the heuristic is the historical
  ±1000 shape, reported as a diagnostic.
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
  eventually recover. `target_selector` and bounds fields are rejected for this rule at
  load. A resource that is registered and reflected but
  never inserted over the whole run → `vacuous_invariant`; an
  unknown/ambiguous name, a non-Resource type, or an unresolvable
  path → `oracle_error` naming the invariant (config errors suppress
  the vacuity/deadline audit for that invariant, so the report
  tells one story).
### What a `with_component` selector requires of the target type

Every `with_component` selector (and `allow_if` exemptions)
resolves the SAME way: full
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
| `nodes_in_bounds` | archetype | **No** — registration alone |
| `component_check` | archetype | **Yes — required**: the rule READS component values through reflected-data access; a registered type without ReflectComponent data is an `oracle_error` naming `#[reflect(Component)]` |
| `resource_check` | n/a (`resource` field) | n/a — resources need `#[derive(Reflect)]` + `#[reflect(Resource)]`, which auto-registers the ReflectComponent data the read goes through (Bevy 0.20 reads reflected resources via the component registration); the `#[reflect(Component)]` attribute itself is not the resource-side requirement |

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
    the auto-supplied data, so a `component_check` pointing a
    `with_component` selector
    at a resource silently judges it instead of erroring. To
    check a resource, use the `resource` field
    (`resource_check`), never a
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
gamepad list (the observe-only contract).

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
PNG lands on disk. The whole surface requires the quarantined,
non-default `screen` cargo feature (opt-in; scheduled opt-in job only,
never in the battery or required CI path). A build without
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
evidence, additive fields only (within current `schema_version` 2;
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
  explorer is equally vacuous (passive bots reach no places) and
  rejects the same way.
- Requires the quarantined, non-default, opt-in-only `screen` feature,
  like `captures` (the same engine, the same load-time rejection
  without the feature; scheduled opt-in job only, never in the battery
  or required CI path).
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
  environment, forwarded to the child and applied to the built-in
  battery literal (see [Environment](../reference/environment.md)).

## Settle prelude (`settle_assets`, issue #299)

Games with asynchronous startup asset instantiation (GLB roots spawned
when loads complete, custom loaders, deferred scene instancing) can
reach recorded frame 0 with the world partially constituted. The
withdrawn `verify_replay` used to expose this as a page-cache race; the
settle prelude retains the opt-in prelude that pauses the start of
recording until the GAME asserts readiness:

- `"settle_assets": true` — the driver runs an UNRECORDED pre-frame-0
  phase before the recorded tick loop: the first (Startup)
  `app.update()` with zero simulated-time delta, the T1 `ensure`
  application, then further zero-delta
  updates until the game marks the readiness hook
  (`bevy_playtest::PlaytestSettleReady::mark_ready(&mut World)`; a
  game that knows loading failed calls `fail(world, reason)` instead).
  Recorded frame 0 is then the first post-settle tick, with full
  oracle/capture observation. Log and panic capture stays active during
  the prelude: prelude findings are preserved and carry
  `phase: "prelude"`. Prelude ERROR logs gate by default; a scenario can
  explicitly choose non-gating prelude ERRORs with
  `"prelude_errors_gate": false`, which still reports the finding with
  `phase: "prelude"` and counts it as informational (`warn_only`).
  Prelude panics always remain Crash with `phase: "prelude"`.
- `"settle_deadline_s": number` — the WALL-CLOCK settle deadline
  (default 30 when settle_assets is true). Checked COOPERATIVELY
  between settle updates: an infinite hang inside one `app.update()`
  is not preemptible by it (as with any normal-run hang). The deadline
  timer starts AFTER the first (Startup) update and the ensure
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
- `settle_assets: true` with `schedule_shuffle_seed` — its digest
  comparison spans the settle window.

Combinable with `settle_assets: true`: `ensure`, `captures`,
`record_digest` and the normal bot. `verify_replay: true` is
rejected (withdrawn).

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
arbitrarily many times. The hook starts Pending and is insert-if-absent, so a game that
re-marks readiness keeps a ready hook.

Document-only limitations (allowed, no rejection):
- Zero-delta freezes Bevy `Time` only — NOT the number of updates or
  wall-clock state (`Instant::now`, audio-device clocks). Game systems
  still execute during the settle window and can observe a partially
  loaded world; the readiness hook is the game's assertion that this
  is safe. Settle update counts are never a determinism signal.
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
  vary between runs. Games that need entity-keyed determinism
  should load/instantiate in a deterministic order (or key behavior on
  stable identifiers, not query/entity order). The harness cannot sort
  a game's spawner; settle makes the WORLD-CONSTITUTION timing
  deterministic, not the spawn order.
- `ReplayPass` (`bevy_playtest::ReplayPass`, `Pass::A`/`Pass::B`) is a
  harness resource inserted before the first update for settle-enabled
  runs (the driver inserts `Pass::A` when no label was pre-inserted, now
  that replay certification is withdrawn); on non-settle runs it is
  ABSENT — absence means pass A, so a resource entity does not shift
  entity IDs or progress counts in non-settle reports. Games/twins MAY branch on it for DIAGNOSTIC purposes only;
  production game behavior must never depend on it. Both it and
  `PlaytestSettleReady` are `bevy_playtest::` types: invisible to the
  state digest and capability census.

## Informational consistency oracles

One built-in rule runs without any authored declaration and ships
**informational** (it renders ordinary `violations[]` entries on a
`Pass` report, never gates, is not escalated by `strict_warnings`, and
is excluded from benchmark recall/false-alarm scoring):

- `radio_group_selection` — **`takeover` feature only** (no-op in
  in-process-only builds where bevy_ui/bevy_ui_widgets are not linked).
  After each settled frame, a `RadioGroup` (or sibling `RadioButton`
  selection group under one parent) must have at most one
  `bevy_ui::Checked` radio button. Two or more means an app inserted the
  new selection without clearing the old marker (the game_menu
  `focus_marker_not_updated` bug class).

It requires CI benchmark validation (clean fixtures must have zero
informational mismatches; recall measured on the healthy-phase
breakout patches) before any separate decision to promote it to
gating.

## World-state seeding (`ensure`, quarantined opt-in feature)

The `ensure` section requires the quarantined, non-default `ensure`
cargo feature (no required journey uses it; the battery and required
CI path do not include it). A build without the feature REJECTS any
scenario carrying `ensure` at load. When enabled, the `ensure` section
seeds world state before the harness hands
control to the game: it plants resources, spawns entities, and
patches existing ones, all through the reflected-type vocabulary
the invariants already use. Seeded state is GAME state in every
downstream sense — oracles judge it, the state digest (when recorded)
covers it, the minimizer carries it — so a seed that trips an invariant fails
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
recorders and final-state oracle checks that run after each update
returns see the seed from frame 0: the optional state digest, the
invariant baselines taken there (the temporal operators' first sample),
and the final-state checks (finite full-transform NaN, runaway advisory,
per-axis `nodes_in_bounds` invariants) observe the seeded scene on frame
0. Checks that run as scheduled systems inside the update (the frozen
world diagnostic) judged frame 0 before the seed landed and first see it
on frame 1, so a one-tick run never puts a seed in front of them: give a
seeded scenario at least two ticks. The report's `ensured` block echoes
`seed_frame: 1` (applied at T1, before the second update).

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
