# Write a required journey

A required journey is a short, scripted path through real gameplay whose
milestones the game itself witnesses with numeric state. It is the only
required gate on a game; the exploratory bot stays a diagnostic.

> **Synthetic fixture caveat.** The harness repository proves this contract
> on a **synthetic, test-only extension of the `game_menu` showcase**
> (`fixtures/game_menu/src/journey_extension.rs`, behind the fixture crate
> feature `journey_actor`, off in the stock fixture). The extension spawns
> a `JourneyActor` and drives a `PlaytestProgress` witness; it proves the
> harness contract, not that stock `game_menu` is playable. A real game
> must use its own entry and movement systems. The reference pilot also
> exercises this contract on thetawave's real entry and movement systems
> (reference game only, non-required; owner-game rollout remains deferred — see
> [thetawave fixture reference](../reference/thetawave-fixture.md)).

## 1. Add the game-owned witness

The harness never infers progress from button state or entity positions.
Add one small reflected numeric resource in the game (or reuse an existing
one that truly encodes the same facts):

```rust
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub struct PlaytestProgress {
    pub stage: u8,
}
```

Register it in the game's plugin:

```rust
app.register_type::<PlaytestProgress>()
   .init_resource::<PlaytestProgress>();
#[cfg(feature = "playtest")]
app.init_resource::<bevy_playtest::report::InputConsumptionWitness>();
```

Update it only from the gameplay systems it describes:

- `stage = 0` at boot.
- `stage = 1` in the system that actually enters gameplay (for example
  `OnEnter(GameState::Playing)` after the play world is spawned), never on
  menu hover or on a state request.
- `stage = 2` only when the movement system consumes a movement command
  in that state, the player entity's position differs by more than an
  epsilon from the position recorded at the **first consumed command**,
  and `stage == 1` already.
- `OnExit` despawns the actor and resets `stage = 0` so re-entry starts
  cleanly.

In the same movement system that consumes the command, also record the
per-command consumed tick through the game-side witness resource
(initialized above under `cfg(feature = "playtest")`); the harness stamps
the current frame onto the matching active `input_trace` press interval
for that code. Gate the import, parameter, and call on the `playtest`
feature so normal builds with only the optional dependency still compile:

```rust
fn move_actor(
    keys: Res<ButtonInput<KeyCode>>,
    #[cfg(feature = "playtest")] mut consumption: Option<
        ResMut<bevy_playtest::report::InputConsumptionWitness>,
    >,
    // ... actor, progress, motion
) {
    if keys.pressed(KeyCode::KeyD) {
        #[cfg(feature = "playtest")]
        if let Some(witness) = consumption.as_deref_mut() {
            witness.consume("KeyD"); // inside the system that consumes it
        }
        // record baseline, apply displacement, advance stage 2
    }
}
```

The fixture extension (`fixtures/game_menu/src/journey_extension.rs`)
uses the same feature-gated pattern, and a small consumer fixture in the
repository compiles this documented pattern with `playtest` off and on
in CI. Consumption is never inferred from `ButtonInput` alone.

Attribution semantics:

- Each injected press has an active interval from its injection frame
  until its scheduled release frame (exclusive). `consume(code)` only
  stamps the most recent press for `code` emitted at or before the
  current frame, and only while that press is still active and
  unconsumed.
- Repeated `consume(code)` calls during the same acknowledged hold are
  idempotent and keep the first `consumed_frame`. They never spill over
  onto an older ignored or expired press. After a release and repress,
  the new press is a separate command with its own `consumed_frame`.
- Consumption after the press's active interval has ended (release or
  expiry), or for a code with no matching harness press, is unresolved
  and leaves `consumed_frame` absent; it is not attributed to an older
  command.
- The witness identifies commands by `code` only. When multiple bots
  press the same code in overlapping intervals, the most recent press
  owns consumption for that code (trace/author order is the tie-break);
  older overlapping presses stay unconsumed. Use distinct per-player
  codes if you need per-player consumption evidence.

Advance only by `+1`, so `stage = 2` implies `stage = 1` happened first.
Input injection runs in `PreUpdate` before Bevy's `InputSystems` (with
the harness fallback translator after injection), so same-frame reads in
`Update` and `FixedUpdate` see the press.

## 2. Declare the journey invariants

Use the existing `resource_check` eventual form:

```json
{
  "name": "synthetic_journey",
  "required": true,
  "bot": {
    "type": "scripted",
    "key_presses": [
      {"frame": 90, "key": "Enter", "hold_frames": 2},
      {"frame": 120, "key": "KeyD", "hold_frames": 60}
    ]
  },
  "tps": 60,
  "duration_s": 7.0,
  "end_when_all_witnessed": true,
  "observation_window_s": 0.5,
  "liveness": {"timeout_s": 7.0},
  "invariants": [
    {"name": "entered", "rule": "resource_check",
     "resource": "PlaytestProgress", "path": "stage",
     "check": "ge", "value": 1, "eventually_s": 3.0},
    {"name": "moved", "rule": "resource_check",
     "resource": "PlaytestProgress", "path": "stage",
     "check": "ge", "value": 2, "eventually_s": 6.0}
  ]
}
```

Optionally set `"settle_assets": true` and call
`bevy_playtest::PlaytestSettleReady::mark_ready(world)` once assets are ready
(or `fail(world, reason)`); a missed settle deadline makes the run
`Inconclusive` (`missing readiness`), never a false pass. See the
[scenario reference](../reference/scenario-schema.md).

`end_when_all_witnessed` may end a run early only after every declared
`resource_check` / `component_check` invariant is witnessed **within its
authored `eventually_s` deadline** (a late witness is not a witness for
early completion), every scheduled scripted input (including hold and
repeat tails) has been scheduled, emitted, and — for key/mouse-button
presses — actually observed as `delivered` on the engine channel in
`input_trace` (scheduled time alone is not delivery), and
`observation_window_s` has elapsed after both. Validation rejects other
invariant kinds alongside this knob (for example `nodes_in_bounds`),
because they cannot be witnessed for early completion. Expected-failure
runs never satisfy the witness condition and run to the last deadline.
Leave the field off to always run the full `duration_s`.

## 3. Build the quartet

Every journey ships with the quartet: the clean journey plus three controls
(passive, wrong-key, and broken-movement). All four must be run; none of them
may be an ambiguous outcome. Start diagnosis from the first ten stderr lines —
see [diagnose a failing journey](diagnose-a-failing-journey.md).

| Scenario | Input | Accepted outcome |
|---|---|---|
| `journey` | scripted entry action, then movement key held about 1 s | `Pass` with `entered` and `moved` witnessed, no other gating finding, `capture_lost == 0` |
| `journey_passive` | `"passive": true` with **all** scripted input lists removed | `GameFailure` whose first unmet expectation is `entered`, readiness/config/evidence valid |
| `journey_wrongkey` | scripted, but the entry action is replaced by a known-ignored menu action | same as passive |
| `journey_nomove` | same script as `journey`, against a build with only displacement disabled | `GameFailure` first on `moved`, with `entered` witnessed |

The fixture quartet uses the `game_menu` synthetic extension:

```sh
cargo nextest run --manifest-path fixtures/Cargo.toml \
  --package fixture_game_menu --features playtest,journey_actor \
  --test playtest -E 'test(/synthetic_journey/)'

cargo nextest run --manifest-path fixtures/Cargo.toml \
  --package fixture_game_menu \
  --features playtest,journey_actor,journey_nomove \
  --test playtest -E 'test(/synthetic_journey/)'
```

For the `journey_nomove` build, only the displacement line is disabled;
command consumption, baseline recording and witness observation stay
intact.

## 4. Control-validity rules

- **Dependent misses.** Automatic suppression is presentation-only and
  mathematically sound: it applies only to missed expectations with the
  same resource/path, the same deadline, and an implied predicate (for
  example `stage >= 1` missed at the same deadline explains `stage > 1`
  missed). Equivalent predicates under distinct names resolve to one
  canonical root (deadline, then name), so declaration order cannot
  create a cycle, and a suppressed finding never erases the gating
  failure. Cross-deadline misses remain independent: `entered` (`>= 1`
  by 3s) and `moved` (`>= 2` by 6s) can both be reported as independent
  gating findings because a game could reach stage 2 between seconds 4
  and 6.
- **No unrelated gating findings.** Any ERROR log, panic, non-finite
  transform, vacuity or other gating invariant finding fails the control
  even if the expected miss is present. Assert this with
  `PlaytestReport::gating_violations()`, which classifies entries under the
  report's own `escalation_context` and excludes suppressed and
  informational findings. World-scale heuristics (runaway, frozen world)
  are advisory diagnostics under `diagnostics` and do not alter the
  verdict. A fixture variant that logs an unrelated ERROR must make the
  twin check fail.
- **No ambiguous controls.** `Inconclusive`, `Crash`, `ConfigRejected`, a
  missing report, missing readiness, or `capture_lost > 0` never count as
  the expected failure. Check evidence availability (`capture_lost == 0`,
  log capture available) and that the report is a `GameFailure`.
- **Liveness stays advisory.** A long static menu can emit the
  `frozen_world` diagnostic; it never gates the verdict. Setting
  `liveness.timeout_s` at (or just below) the journey's duration keeps the
  diagnostic list quiet too.

Read the report's `input_trace` to distinguish the emitted tick (`frame`),
the translated tick (`translated_frame` on `ButtonInput`) and the
game-side consumed witness tick (`consumed_frame`, from
`InputConsumptionWitness`, stamped only while the matching press is
active), never inferring consumption from `ButtonInput` alone.
`PlaytestProgress.stage` remains the gameplay milestone witness; the two
witnesses answer different questions.
