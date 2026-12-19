# DynamicWorld snapshots (`snapshot` feature)

Opt-in, conservative snapshot/restore foundation for reflect-complete game
worlds. It is built on Bevy 0.20.1's
`bevy_world_serialization::DynamicWorldBuilder` and never replaces the
existing input-replay fallback unless verification succeeds.

## Public API (`bevy_playtest::snapshot`)

- `capture(&mut World) -> Result<WorldSnapshot, SnapshotError>` — capture a
  snapshot only when the world is reflect-complete.
- `check_reflect_complete(&World) -> Result<(), SnapshotError>` — explicit
  preflight check.
- `WorldSnapshot::restore_verified(&mut World) -> Result<(), SnapshotError>`
  — restore game components/resources and verify equivalence against the
  captured full game-state digest and broadened content digest.
- `WorldSnapshot::{state_digest, engine_digest, content_digest,
  entity_count, resource_count}` — provenance/verification metadata.

## Reflect-complete rule

Every live GAME component and GAME resource must be registered in
`AppTypeRegistry` with `ReflectComponent` / `ReflectResource` and actually
reflectable. Engine types (`bevy_*` / `bevy::*`) and harness types
(`bevy_playtest::*`, plus `HarnessInjected` entities) are excluded with the
same ownership filter as the state digest. Extraction uses explicit
allowlists built from that filter, so an unreflected or unregistered game
type refuses capture (`SnapshotError::NotReflectComplete`) instead of being
silently dropped.

## Restore and verification

Restore removes destination game resources and non-matching game entities,
reuses matching entity IDs (preserving their engine components), applies the
snapshot through `DynamicWorld::write_to_world_with` (so entity references
are mapped through Bevy's `MapEntities` contract where implemented), then
compares two digests:

- full reflected game-state digest (component/resource canonical values,
  spawn-order independent, with Entity references canonicalized to stable
  snapshot-entity ranks so correct `MapEntities` remaps pass and missing
  remaps fail);
- gameplay-relevant engine-state digest (full `Transform` translation,
  rotation and scale; `GlobalTransform`; `ChildOf`/`Children` hierarchy;
  simulation clocks `Time`/`Time<Virtual>`/`Time<Real>`/`Time<Fixed>`; and
  `UiTransform` under `takeover`), also entity-reference normalized.

Combined content digest folds the two. A mismatch returns
`SnapshotError::DigestMismatch`; callers must discard the mutated world and
fall back to input replay. A fresh-App snapshot replay cannot be marked
verified/used when hierarchy, simulation-time, transform rotation/scale, or
global-transform state differs.

## Explorer integration and provenance

Set `"snapshot_replay": true` on an explorer scenario (default `false`) to
capture snapshots at newly archived places during live exploration. Replay
episodes restore a verified snapshot instead of replaying the action prefix;
if capture was unavailable (world not reflect-complete) or verification
fails, the episode falls back to the ordinary input replay for the same
target in a fresh App.

`report.archive` discloses provenance additively (omitted when zero):
`replays_snapshot_used` counts landed snapshot replays and
`replays_snapshot_fallback` counts actual input-replay episodes run as the
opt-in snapshot fallback (a capture refusal or a failed restore/mismatch
that is retried through input replay). Default runs and reports remain
byte-identical. A frame-0 verification failure retries the same target with
input replay in a fresh App and continues the shared run budget rather than
aborting the run.

## Honest limitations

- Engine and harness components are not stored in the snapshot. Restoring
  into a fresh App requires engine-side state to already match (full
  transforms, global transforms, hierarchy, simulation clocks, UI
  transforms); the engine digest catches divergence and triggers fallback to
  input replay. In particular, a game whose simulation clock has advanced
  past the fresh App's first startup tick will honestly fall back to input
  replay rather than claim snapshot equivalence.
- Entity references are verified through reflected Entity values canonicalized
  to stable snapshot-entity ranks: correct `MapEntities` remaps verify,
  missing remaps fail. References to entities outside the snapshot must keep
  matching raw Entity ids; truly opaque custom types that hide Entity values
  from reflection cannot be verified and should not rely on this path.
- Restoring mutates the destination in place. The integration always uses a
  fresh episode App and discards it on fallback.
