# Thetawave fixture (real-world port)

Reference for `fixtures/thetawave/`: a real third-party game —
Theta Wave — vendored into the fixture battery to prove the
declared-tier machinery (Leafwing reader, intent-tap,
reconciliation) against code nobody involved in bevy_playtest wrote.
Where the [known-answer fixture](known-answer-fixture.md) checks the
instrument against hand-derived truth, this fixture checks it against
reality: RON-loaded `InputMap`s, multiple `Actionlike` types, real
gameplay actions, and zero knowledge of the harness.

It is deliberately not a known-answer oracle: there is no ground-truth
file, no truth rows, and no accuracy claim. The battery proves the
game boots headless under takeover and reacts to a real declared
action; the demo-level assertions prove the reader enumerates the
game's actual `InputMap`s and that a driven action reaches
`manager_pipeline_ok`. Honest claims only.

## NOTICE — upstream attribution

- **Upstream project**: Theta Wave —
  <https://github.com/thetawavegame/thetawave>
  (formerly `mdrummies/thetawave`)
- **Commit ported from**: `94fad04fb913bb50245ef33d96abc95ca8cd2355`
  (upstream `main`, 2024-10-06)
- **Upstream license**: MIT — kept verbatim as `LICENSE.upstream`
  inside the fixture directory (Copyright (c) 2022 Theta Wave)
- **Statement of modifications**: ported to Bevy 0.20 /
  leafwing-input-manager 0.22 (crates.io release; upstream pinned a
  git revision); companion crates bumped to their
  Bevy-0.20-compatible releases; assets reduced to the
  headless-minimum set (see below); playback-only/steam/wasm
  scaffolding, the serial-port cabinet-hardware crate, and the
  optional `cli` feature (argh) removed; local
  sqlite persistence (thetawave_storage) kept as an off-by-default
  `storage` feature — upstream parity, excluded from the playtest
  battery; gameplay unchanged. The port itself lives in the
  [mcanevet/thetawave](https://github.com/mcanevet/thetawave) fork
  (branch `env-only-captures`) and is cloned into `fixtures/thetawave/` by
  `scripts/fetch_bevy_examples.sh` at the pinned commit SHA — same
  pattern as the showcase games, except the remote is our fork
  because the port is ours. The fork also carries the game-owned
  `PlaytestProgress` journey witness (`src/playtest_witness.rs`) wired
  into the real gameplay-entry and movement systems, the fixture-crate
  `journey_nomove` broken-movement control feature, and the real-game
  journey trio + control tests; see the PR6 pilot notes below.

### Stand-in assets (honesty statement)

The upstream repository does not ship a runnable-by-default asset
set: ~55 art files are served from a private S3 bucket (absent even
from a pristine upstream checkout), the ~13 MB of real sound files
are likewise not in the repo, and one required font is not in it
either. The port substitutes, without touching gameplay code:

- **Placeholder art** — ~55 1×1 PNGs standing in for the
  premium S3-only textures, at the paths the game's asset lists name.
- **Silent audio** — one tiny silent WAV standing in for every real
  sound file, with all 30 dynamic-asset keys repointed at it, plus a
  copy at `sounds/menu_input_success.wav`, which the pause menu loads
  by path rather than through the asset collection.
- **Added font** — `fonts/Lunchds.ttf` ("Lunchtime Doubly So" by
  codeman38, <https://zone38.net/>, a 100%-free dafont.com font whose
  license asks for credit; credit hereby given). Absent from the
  upstream repo but required by its asset lists; added from an
  equivalent public copy.

None of these substitutions affect the input surface, which is what
this fixture exercises.

## What the committed tests assert

`fixtures/thetawave/tests/playtest.rs` (committed, path-neutral,
surviving fetch regeneration):

- **Battery** — the standard zero-config verdict run via
  `battery::run_and_expect_findings`: the game boots headless under
  takeover, and one finding is pinned: the stock demo's informational
  camera dithering warning. (The bot ends up where animations churn
  while no verifiable state changes, but the battery declares no
  progress, so the rules audit's demote keeps the progress oracle
  silent — the stall is not reported there; the deterministic
  menu-idle scenario below pins the stall exhibit.) Anything else fails.
- **Menu-idle stall** — a deterministic passive scripted scenario
  (`MENU_IDLE_SCENARIO`, 12s) that idles in the main menu with
  `progress.require_surface` declared: the menu idle animation keeps
  the world churning while no verifiable game state changes, so
  `stalled_progress` is pinned at frame 0 with exact count 1 — independent
  of where an explorer bot would go.
- **Reader demo** — a deterministic `MENU_DRIVE_SCENARIO`
  (Enter/arrows/WASD/Escape script) driving the real game binary,
  asserting from report data only:
  - the reader enumerates the game's actual RON-loaded
    `InputMap<MenuAction>` as `Declared` entries;
  - the intent-tap observes the driven action fire;
  - reconcile grades at least one binding
    `manager_pipeline_ok` when driven.
- **Real-game journey trio + nomove control (PR6 reference-game pilot)** — scripted
  scenarios read the numeric game-owned `PlaytestProgress.stage` via
  `resource_check` (`entered` = stage >= 1, `moved` = stage >= 2):
  - **journey** drives thetawave's own menu actions (ArrowDown selects,
    Enter confirms, Enter joins/readies keyboard player), then holds KeyD;
    asserts `Pass`, both witnesses met, KeyD `consumed_frame` stamped by
    the real movement system, evidence available, and early completion
    before the duration.
  - **passive** (no scripted inputs) and **wrong-key** (KeyQ, unbound in
    `input.ron`, substituted for the entry sequence) assert `GameFailure`
    with `first_unmet = resource_check @ entered`, `moved` as an
    independent gating miss (the 9s and 10.5s deadlines differ, so the
    sound rule does not suppress it), no unrelated gating findings,
    available evidence, and a run reaching the last deadline.
  - **nomove control** (fixture-crate feature `journey_nomove`, off in
    the stock fixture — mirrors the synthetic `game_menu`
    `journey_nomove` control) disables ONLY the real movement system's
    velocity application; the input-consumption witness and the
    `observe_consumed_movement` observation stay intact. The clean
    journey's own scenario must then fail deterministically:
    `GameFailure` with `first_unmet = resource_check @ moved`,
    `entered` witnessed/held, no unrelated gating findings, available
    evidence, and a run reaching the last deadline. Scheduled CI builds
    a second cached fixture variant with this feature and runs the
    control test in its own lane.
  - These scenarios use thetawave's **real** `OnEnter(AppStates::Game)`
    spawn path and real `player_movement_system` (game-owned
    `PlaytestProgress`, stage 0 boot / 1 entered / 2 moved after first
    consumed movement command displacement exceeds epsilon). They are
    not the synthetic `game_menu` extension (`journey_actor`).
  - CI runs the trio plus the nomove control in a **non-required
    scheduled** step (`scheduled.yml`, log
    `scheduled-thetawave-trio.log`); it is not a required check. The
    waived-inventory / deferred-owner-rollout status is unchanged: the
    owner-game rollout remains deferred.
  - Changing the fixture: change the fork (branch `env-only-captures`),
    commit, push, cut a new pinned SHA, re-pin `THETAWAVE_REV` in
    `scripts/fetch_bevy_examples.sh`, and keep the two copies of
    `tests/playtest.rs` byte-identical (the fetch script verifies this
    loudly — see Maintenance rules below).

Known honest limitation, asserted as fact rather than papered over:
the reader snapshot freezes `lw_declared` at the first non-empty
frame-0 read, so only the `MenuAction` map appears there —
`PlayerAction` taps surface through the tap/reconcile evidence
instead, not through the frozen declaration list. And because the
game's background picker uses `rand::thread_rng`, the fixture makes
no determinism or byte-stability assertions.

## Known historical upstream gameplay bug

A longer evaluation run against this third-party game surfaced a **real
upstream thetawave bug** (triaged 2026-12-14, before the v0.52 line; not yet
rerun on v0.52):

- The arena's side barriers sit at `x = ±500` (`arena/barrier.rs`), but the
  despawn gate at `y = -600` is only 1000 units wide (`arena/gate.rs:20`).
  Entities that escape past a side wall therefore fall forever without ever
  touching the gate.
- The `nodes_in_bounds` oracle flagged this on a longer gameplay run (seed 2):
  entities `589v39` at `(782.62, -1260.44, 20)` and `644v37` at
  `(598.54, -1260.44, 20)`, out of bounds and still moving away after 30
  frames. The first 20-seed audit flagged `nodes_in_bounds` on 3/20 seeds,
  and the post-fix audit on 1/20 (that audit had 2/20 total gating failures;
  the other was a `log_warn` case), while 20 × 1200-frame audit runs were too
  short to reproduce it.
- The oracle is correct; this is not a harness false alarm. No upstream issue
  was filed; the suggested fix is to widen the despawn gate or despawn
  entities past the side walls.

This fixture's committed battery/journey tests exercise the input surface and
journey witness, not long free-play runs, so they do not assert this bug. It
is recorded here so the real-world evidence stays visible; rerunning the
current v0.52 harness on longer runs is still pending (see
[validation status](../validation/README.md#current-release-status)).

## Running

Standard battery tier (same as every fixture):

```sh
cargo test --manifest-path fixtures/Cargo.toml \
  -p fixture_thetawave --features playtest --test playtest \
  -- --test-threads=1
```

`--test-threads=1` is required: `run_scenario` is exclusive per
process. Broken-movement control variant: build the same battery with
`--features playtest,journey_nomove` (only the displacement is
disabled; the clean journey's own scenario must then fail first on
`moved`). Debug a scenario directly with
`BEVY_PLAYTEST_SCENARIO=<scenario> cargo run --features playtest`.

## Maintenance rules

- The vendored source is fetch-script-managed: never hand-edit
  `fixtures/thetawave/` outside the fork — change the fork, cut a
  new pinned SHA, update the script.
- Committed `tests/playtest.rs` is the exception: it is the
  canonical, hand-maintainable assertion file. The fork tree also
  carries a copy (so fresh checkouts get a working test file), and
  regeneration checks the two byte-for-byte: divergence fails loudly
  — the fetch script restores the committed copy and errors out
  (`FETCH_THETAWAVE_ALLOW_TEST_DIVERGENCE=1` is the
  experimentation-only escape hatch). After editing the committed
  copy, sync the same bytes to the fork and re-pin; do the same in
  reverse when changing the fork copy. No silent overwrites in
  either direction.
- Assertions stay honest: no oracle/truth file may ever be added for
  this fixture, and claims must remain scoped to what the report
  data actually shows.
