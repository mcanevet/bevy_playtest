# PR6 reference-game pilot on thetawave

> **Historical document.** Kept for provenance; current architecture and
> workflows are described in `docs/ARCHITECTURE.md` and the how-to/reference docs.

Status: amended PR6 pilot completed on the **thetawave reference game**.
This is not an owner-game rollout: the detailed owner inventory was waived
by the owner on 2026-12-22, owner-game PR13 rollout is deferred/waived
unless a specific game repo is later provided, and PR9/PR12 are unblocked
on that acceptance. No claim here says an owner game has been rolled out
or that the owner trio is a required check.

## What was proven

The game-owned numeric witness `PlaytestProgress` lives in the thetawave
fork (`src/playtest_witness.rs`, registered by `ThetawaveGamePlugins` and
compiled in stock builds too; the `InputConsumptionWitness` resource is
initialized under the `playtest` feature). It is advanced only by the real
game systems:

- `stage = 0` at boot;
- `stage = 1` in the real `OnEnter(AppStates::Game)` schedule after the
  spawn world/player exists (`mark_gameplay_entered` in
  `GameEnterSet::BuildUi`, requires a spawned player);
- `stage = 2` only inside the real `player_movement_system` after it
  consumes a non-zero movement command in that state (`ActionState<
  PlayerAction>` with `movement_enabled`), the selected `PlayerIDComponent
  ::One` transform differs by more than `0.25` from the position recorded
  at the first consumed command, and `stage` was already 1. Stage advances
  only by `+1`; `OnExit(AppStates::Game)` resets it.

Command consumption is recorded by the real movement system through
`InputConsumptionWitness` (never inferred from `ButtonInput`), and the
same system passes the selected player's position baseline to the witness.

### Synthetic vs real

The earlier fixture contract (`fixtures/game_menu/src/journey_extension.rs`,
feature `journey_actor`) is explicitly **synthetic and test-only**: a
spawned `JourneyActor` and an added movement system prove the harness
journey contract. Thetawave is the **real-game pilot**: no synthetic
actor, no test-only journey feature, and no mock movement path. Its
journey drives the game's own declared menu actions through
`CharacterSelection` into `OnEnter(AppStates::Game)` and then holds the
real player movement key; `PlaytestProgress` is read by numeric
`resource_check` invariants (`entered` = stage >= 1, `moved` = stage >= 2).

## Owner trio on the reference game

Committed in `fixtures/thetawave/tests/playtest.rs` (fork branch
`env-only-captures`, pinned SHA
`6b79b8b3a1892040398253544379482cb9ad965f`; harness copy byte-identical):

- **journey** — scripted ArrowDown/Enter menu entry, two Enter presses to
  join and ready the keyboard player, then KeyD held 60 frames. Outcome:
  `Pass`, `entered` witnessed, `moved` witnessed, KeyD has
  `consumed_frame = 540`, `capture_lost == 0`, log capture available, and
  only the pinned informational camera-dithering `log_warn` appears.
- **passive** — passive scripted bot with no inputs. Outcome:
  `GameFailure`, `first_unmet = resource_check @ entered`; `moved` is
  present as an independent gating miss (different deadlines, so no sound
  suppression); no unrelated gating finding; evidence available; run
  reaches the last deadline (660 frames at 11 s).
- **wrong-key** — KeyQ (unbound in thetawave's committed `input.ron`)
  substituted for the real entry sequence, later KeyD still delivered.
  Outcome: same accepted failure as passive (`first_unmet =
  resource_check @ entered`, `moved` independent, no other gating
  finding, evidence available, reaches the last deadline).

The control checker rejects ambiguous outcomes (`Inconclusive`, `Crash`,
`ConfigRejected`, missing report/evidence), non-`GameFailure` statuses,
unrelated gating findings, or an unexpected gating-miss count (the two
cross-deadline journey misses are independent). Expected-failure runs are
asserted to run to the last deadline rather than end early.

## One-time broken-movement regression (honest evidence)

One-time manual pilot exercise on 2026-12-22, not a recurring test and not
left in the tree:

1. Temporarily disabled **only** the displacement application in the real
   `player_movement_system` by commenting the two symmetric acceleration
   writes (`vel.linear.x += ...` and `vel.linear.y += ...`). Command
   consumption, baseline recording, witness observation, physics, and all
   other game systems stayed intact. No opt-in helper was added; the
   code was reverted immediately afterwards and is clean at the pinned
   fork SHA.
2. Rebuilt `fixture_thetawave` with the same `playtest` feature and ran
   the committed journey scenario (ArrowDown frame 270, Enter frames
   330/400/460, KeyD hold 60 from frame 540; duration 11 s, `entered`
   deadline 9 s, `moved` deadline 10.5 s).
3. Observed outcome (exit 1):
   - `outcome: game_failure`;
   - `first_unmet: resource_check @ moved`;
   - `observed: authored intent missed its 10.5s deadline (~630 frames)`;
   - `last_input: key KeyD @ frame 540 (delivered)`;
   - `held_invariants`: `entered` met at frame 466; `moved` never met;
   - input trace: KeyD `consumed_frame = 540` (consumption witness still
     fired; only displacement was disabled);
   - violations: the expected `resource_check @ moved` plus only the
     pinned informational camera-dithering `log_warn` (no unrelated
     gating finding); run reached frame 660 (last deadline).
4. Reverted the two commented lines and verified `TEMP BROKEN` no longer
   appears in the source.

## CI placement

Coverage is **non-required** in `.github/workflows/scheduled.yml`:
`broad-fixtures` runs the dedicated
`Thetawave real-game journey trio (non-required pilot)` step
(`-E 'test(/^thetawave_journey::/)'`, `--test-threads 1`, log uploaded as
`scheduled-thetawave-trio.log`), and the broad battery step excludes those
three tests so they run once in the labelled step. Required `ci.yml` is
unchanged; the fixture quartet remains the required journey gate, and the
owner-game rollout/required owner trio remains deferred.

## Sync / regeneration

- Fork branch `env-only-captures` at
  `6b79b8b3a1892040398253544379482cb9ad965f` (pushed; no Co-Authored-By
  or ledger IDs).
- `scripts/fetch_bevy_examples.sh` pins that SHA; regeneration succeeds
  and byte-compares the committed canonical `tests/playtest.rs` with the
  fork copy (no divergence).
