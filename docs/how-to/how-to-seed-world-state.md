# Seed world state before the harness takes over

> **Quarantined, opt-in feature.** `ensure` is behind the non-default
> `ensure` feature and is not used by any required journey or the
> battery. A build without the feature rejects any scenario carrying
> `ensure` at load. Enable it explicitly only when you need seeding.

You need the game to run FROM a state the game itself can never
reach on its own: a resource at the edge of its range, a world
that already contains the entity the invariant judges, a
mid-scenario patch of an anchor the game places at startup. The
`ensure` section plants that state through the reflected-type
vocabulary the invariants already use, then the harness runs
exactly as it always has — the seed is ordinary game state in
every downstream sense: oracles judge it, the state digest (when
recorded) covers it, the minimizer carries it.

## Which field types hydrate: use `String`, not `&'static str`

Seeding hydrates values through serde reflection, so every nested
field type must register `ReflectDeserialize` type data. Plain
borrowed types do not: a `&'static str` field in a reflected
gameplay struct fails ensure resolution with
`did not register the `ReflectDeserialize` type data` — a real
authoring trap, because the struct reflects fine everywhere else
(inspectors, HUDs) and only the seed path trips. Prefer `String`
for text fields on structs you intend to seed; if a borrowed type
is load-bearing elsewhere, add the `ReflectDeserialize` type data
yourself or wrap the value in a newtype that hydrates. Owned leaves
(`String`, numbers, `Option<T>` of hydratable `T`, plain enums,
tuples as JSON arrays, `Option<Entity>` as `null`) all hydrate
cleanly through the leaf delegate.

## Why entries are Names, not indices

Entities have no stable identity across runs — a spawn order
shuffle in the game flips every index — so ensure entries that
NEED to address an entity (`patch`) select by the `Name`
component, the game-facing identity that survives reorderings.
The match is EXACT: `select: "Anchor"` patches every entity
whose `Name` is literally `Anchor` (collisions are disclosed by
count in the report, not errors), and selecting zero entities
REJECTS the run at apply time — a seed that silently never
happened is the hazard, so it fails loudly. At lint the
zero-select is advisory-only (lint's warm-up world need not
match the run's spawn set); run-start is authoritative.

`Name` values themselves are seeded the same way — via
`components: {"Name": "MyName"}` — because the type hydrates from
a bare JSON string (see the scenario schema's ensure section for
the full grammar).

## The STAY-ZERO anti-example (an example queue)

the example game's `ProgressMeter` resource carries
`stuck_queue_guests`, a must-stay-0 counter the game bumps when a
guest queues. The tempting seed:

```json
{ "name": "queue_pressure", "op": { "resource": { "resource": "ProgressMeter",
    "value": { "stuck_queue_guests": 3 } } } }
```

is exactly WRONG as written, and the reason generalizes: an
ensure seed applies at T1 and then the RUN JUDGES IT. Pairing the
seed with the `resource_check` rule demanding
`stuck_queue_guests` `equals 0.0` produces a run whose failure is
the seed — a fine CONSTRUCTED repro, a terrible test of anything.
The disciplines:

1. **Seed the range, judge the in-range behavior**: seeding
   `stuck_queue_guests` to its ADJACENT state (2, with the
   guest-clearing system armed) and demanding it CLEAR tests the
   game; seeding 3 and demanding 3-tests-nothing.
2. **Never seed the judged leaf of a stay-zero rule**: if the
   invariant says the leaf must be 0, the leaf is the game's to
   keep at 0 — seeding it non-zero and judging "returns to 0"
   needs an explicit `stays`-style expectation, and the
   minimizer WILL carry the seed (replay_scenario clones the
   ensure section verbatim), so the repro's failure mode is
   stable across shrinks.
3. **The report discloses the seed**: the `ensured` block echoes
   every entry (name, resolved type paths, spawn index / patch
   count) at `seed_frame: 1`, so a reviewer of the report sees
   precisely which state was planted — no reproducibility gap
   between what the author intended and what the world actually
   got.

## Union-or-nothing at TWO gates

Every entry resolves before ANY applies — one bad entry rejects
the whole scenario, naming the offender — and resolution happens
twice: at lint (the offline walker catches duplicate entry names
and empty lists; the built binary's registry probe catches
unknown types and unresolvable paths) and again at run-start
against the booted registry. A lint pass never certifies a run:
the boot registry is the authoritative one (belt-and-braces, the
R1-3 doctrine).

## Machine-check it

The `ensured` block is the machine surface for CI:

```json
"ensured": { "seed_frame": 1, "entries": [
  { "name": "score", "resolved": ["example_game::ProgressMeter"], "entity": null },
  { "name": "spawn_body", "resolved": ["bevy_ecs::name::Name", "bevy_transform::Transform"],
    "entity": { "Spawned": 0 } },
  { "name": "patch_anchor", "resolved": ["bevy_transform::Transform"],
    "entity": { "PatchedCount": 2 } }
] }
```

Two runs of the same seeded scenario echo identical blocks (the
block does not vary with the bot seed), so a CI diff of reports
isolates behavioral drift cleanly — seeded state never adds
noise.
