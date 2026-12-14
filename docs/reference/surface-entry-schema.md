# SurfaceEntry schema (report IR)

The canonical intermediate representation for input-surface
observations: `bevy_playtest::discovery::surface::SurfaceEntry`,
plus the provenance grades, context witnesses, evidence kinds and
finding vocabulary that surround it. Only names with a producer
exist: today the sole producer is the Leafwing reconcile (reported as
`lw_reconciled` on `input-readers` runs), which emits `declared` /
`manager_pipeline_ok` grades in a `Boot` context. A new producing
method adds its grades, witnesses and evidence kinds with it.

The honest-claim rule for this page: a datum says what was observed
and nothing more; silence about a claim is never an upgrade of it.

## SurfaceEntry

One input, one context, the evidence behind its grade:

```rust
pub struct SurfaceEntry {
    pub input: String,                       // normalized name (the scenario schema's key spelling)
    pub grade: ProvenanceGrade,
    pub action_label: Option<String>,         // declared intent name, None for raw discoveries
    pub context: ContextWitness,
    pub evidence: Vec<Evidence>,             // how the grade was earned
    pub mutable: bool,                       // declared source is runtime-mutable (rebind menus)
    pub profile: Option<BuildProfile>,       // "debug" | "release"
    pub notes: Vec<String>,                  // scan-caveat style qualifiers
}
```

Entries live on `ReconciledLw.entries` — inside the report's
`lw_reconciled` field, additive and default-absent. The reconcile
builds one entry per declared binding: grade `declared`
(`Evidence::DeclaredIn` only) or `manager_pipeline_ok` (the tap
corroborated), `context: Boot`.

### `mutable` and `profile`

- `mutable: true` marks a declared binding whose source is
  runtime-mutable (rebind menus). Its purpose is alarm semantics: a
  mutable binding's probe-vs-snapshot divergence is **provenance**
  (the snapshot was taken at init), not necessarily drift. No
  producer detects mutability yet; the field defaults to `false`.
- `profile` records which build profile produced the surface:
  `#[cfg(debug_assertions)]`-gated keys make dev-profile surfaces
  larger than release ones. Compare surfaces across profiles and
  you will see "bindings" that only exist in debug builds.

## ProvenanceGrade

How the entry earned its place. Wire names are snake_case:

| Grade | Asserts | Never asserts |
|---|---|---|
| `declared` | the game code declares this binding (Leafwing `InputMap`, bespoke resource) — what the reconcile emits when no tap corroborates the wiring | that the binding is live — declared + refuted is the `declared_but_dead` alarm |
| `manager_pipeline_ok` | the driver's input reached the input manager and matched a binding (**wiring** liveness) | game liveness: a wiring-forgotten binding fires the action with zero world effect |

`grade_is_consistent()` checks the minimum pairing — grade vs.
evidence shape (`declared` needs `DeclaredIn`, `manager_pipeline_ok`
needs `TapObserved`). Consistent
means "the required evidence is present", never "the evidence is
truthful" — that is the mutation harness's job.

## ContextWitness

A witness records when an entry **is** live, and never encodes
"dead when not" — focus present does not imply gameplay-dead when
absent (radial menus, gameplay without focusable entities, one
global `InputFocus`).

| Witness | Meaning |
|---|---|
| `Boot` | observed at boot context, **without** a recorded fingerprint — genuinely uncharacterized beyond "ordinary startup state" (what the Leafwing reconcile emits) |

`ContextWitness::describe()` renders a non-empty human string for
reports — which context, or "uncharacterized", never silence.

## Evidence

Structured and extensible; an entry's evidence list is how it earned
its grade. Both kinds are produced by the Leafwing reconcile:

- `TapObserved { stage }` — intent-tap observed at a named pipeline
  stage. The Leafwing reader's post-update tap records
  `TapObserved { stage: "manager_pipeline" }` on a binding whose
  driver press fired the action — **wiring** liveness, never game
  liveness (see `manager_pipeline_ok` above). This is the evidence
  behind every `manager_pipeline_ok` grade.
- `DeclaredIn { source_kind }` — e.g. `"leafwing_input_map"`.

## Discovery findings

The disagreement channel between methods — findings annotate
(`ReconciledLw.findings`, inside `lw_reconciled`), they never mutate
the entries they discuss:

- `declared_but_dead` — **alarm grade**: declared, no live evidence at
  the characterized context. The one alarm-grade finding; the
  mutation-harness negative control exists to prove this channel
  fires.
- `context_unverified` — declared and tap-ok but never verified
  outside `Boot`: the honest coverage grade for context-gated
  actions (a context-gated action cannot false-alarm frozen-world,
  and the report must not silently call it `verified`). Emitted only
  by `reconcile` when independent liveness evidence exists; the
  per-run path (`reconcile_without_liveness`) never emits it.

Each finding is `{ kind, input, detail }` — the structured fact is
the kind + the entry it discusses; `detail` is the human one-liner.
