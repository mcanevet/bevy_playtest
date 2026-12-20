# Sokoban-rs held-out validation (in progress)

Status: **integration + smoke done; full evaluation TODO.**

This is the first held-out integration for the validation item: an external
game integrated strictly by following the project's own documentation
([tutorial](../tutorial/README.md)), with no prior harness knowledge on the
integrator side and no game-code changes beyond the documented entry points.

- **Upstream project**: [ShenMian/sokoban-rs](https://github.com/ShenMian/sokoban-rs)
  — "A sokoban with solver.", Apache-2.0.
- **Commit integrated**: `6e78f6e661100e833d7440ad9ccc4c0503fea7ee` (upstream
  `main`, 2026-12-08).
- **Bevy version**: 0.20 (game uses `bevy = "0.20"` with a hand-picked
  default-features=false feature list; harness release 0.42.0, also
  Bevy 0.20 — versions match, no override needed).
- **Input stack**: `bevy_enhanced_input` 0.27 (BEI contexts, not Leafwing) —
  exercises the BEI reader tier rather than the Leafwing one.

## Selection rationale

Chosen as a held-out fixture because it differs from every vendored fixture
along the axes the battery cares about:

- turn-based grid gameplay (movement is discrete grid steps with smooth tile
  interpolation, not continuous physics), so frozen-world/liveness semantics
  get exercised from the quiet-game side rather than the always-moving side;
- `bevy_enhanced_input` (the BEI reader tier) — all current vendored
  third-party coverage is Leafwing (`fixtures/thetawave`);
- heavy UI surface (level import/export, settings, solver toggles) giving the
  explorer a wide clickable surface;
- it writes to a real SQLite database (`rusqlite`, bundled) at runtime — a
  filesystem side effect no other fixture exercises;
- NOT vendored: integrated from a fresh shallow clone in `/tmp`, exactly the
  path a new user takes, so the docs themselves are under test.

## Integration recipe (exactly what was done)

Followed `docs/tutorial/README.md` steps 1–4 verbatim on a shallow clone of
the game at `/tmp/opencode/heldout/sokoban-rs`:

1. `cargo add bevy_playtest --optional` — picked the latest release
   (0.42.0), same version as this repo's checkout.
2. Manual `Cargo.toml` fix-up after `cargo add`: renamed the auto-generated
   `bevy_playtest` feature to the documented `playtest` feature and added the
   self-dev-dependency:
   ```toml
   [features]
   playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]

   [dev-dependencies]
   # Self-dependency: activates our own `playtest` feature only for
   # test builds. Normal & release builds stay clean.
   sokoban-rs = { path = "." }
   ```
3. `src/main.rs`: the two cfg-gated helper pairs from the tutorial verbatim
   (`default_plugins()` / `playtest_plugins()`), then
   `default_plugins().set(WindowPlugin { ... })` where `DefaultPlugins` was,
   and `app.add_plugins(playtest_plugins());` after the game's own plugins,
   immediately before `app.run()`.
4. `tests/playtest.rs`:
   ```rust
   #[test]
   fn playtest_battery() {
       bevy_playtest::battery::run_and_expect_clean(
           env!("CARGO_BIN_EXE_sokoban_rs"),
           bevy_playtest::battery::BUILTIN_BATTERY,
       );
   }
   ```

The tutorial's claim of a three-file integration held: `Cargo.toml`,
`src/main.rs`, `tests/playtest.rs` and nothing else (plus the `cargo
add`-regenerated `Cargo.lock` and the smoke scenario per tutorial step 6).
No deviation from the
documented steps; the `cargo add` auto-feature rename is arguably a doc
improvement opportunity (see obstacles).

## Integration log

- **Minutes spent (docs read + integration + build + smoke + this report)**:
  ~30 total. Docs ~10, integration edits ~10 (including the `cargo add`
  feature fix-up), builds ~15 (overlaps with reading), smoke runs ~3.
- **Files touched in the game** (all documented entry points):
  - `Cargo.toml` (optional dep, `playtest` feature, self-dev-dependency)
  - `src/main.rs` (cfg'd helper pairs, two call sites)
  - `tests/playtest.rs` (new, tutorial boilerplate)
  - `playtests/smoke.json` (smoke scenario, not part of the documented
    integration — authoring is documented as step 6)
- **Files touched in bevy_playtest**: this report only (`docs/validation/sokoban-rs.md`).
  The game is *not* vendored; nothing under `fixtures/` was changed.
- **Deviations from the environment, not the docs**:
  - The game clone lives in `/tmp`, whose volume is only 2.7 GiB and was at
    100% capacity. The first `cargo check` failed with
    `rustc-LLVM ERROR: IO failure on output stream: No space left on device`
    on `syn`; fixed by building with `CARGO_TARGET_DIR=~/.cache/claude-build-tmp/sokoban-target`
    (on the 380-GiB-free home volume) and writing reports with
    `BEVY_PLAYTEST_REPORT` pointed there too. A first smoke run printed
    `bevy_playtest: cannot write report 'playtests/smoke.json.report.json':
    No space left on device (os error 28)` and exited 0 with no report —
    re-run with the override. Neither issue is harness-specific.
  - The prescribed `ulimit -v 8000000` (8 GiB) aborted compilation of
    `bevy_pbr` at the game's `opt-level = 3` debug-deps profile with
    `rustc-LLVM ERROR: out of memory / Allocation failed` (SIGABRT). Retried
    with `-v 16000000` (16 GiB) and the build succeeded. Not harness-specific.
- **Obstacles**:
  - `cargo add bevy_playtest --optional` auto-generates a feature named
    after the dependency (`bevy_playtest = ["dep:bevy_playtest"]`) instead of
    the documented `playtest` feature, so the tutorial's manual step silently
    differs from what the tool produces. A user pasting the tutorial feature
    block alongside `cargo add`'s output gets *both* features; harmless but
    worth a docs note.
  - Nothing else. The whole integration matched the docs.

## Quality gates (verbatim results)

- `cargo check` (game unchanged path): **pass**, 2m26s wall.
- `cargo check --features playtest`: **pass**, 1m02s wall (incremental deps).
- `cargo build --features playtest`: **pass**, 2m12s wall.
- No compile errors of any kind in the playtest wiring; the only failures
  were the two environment issues quoted above.

## Smoke run results

Scenario `playtests/smoke.json` (explorer bot, `duration_s: 25.0` →
1500 frames at the default 60 tps), game binary run directly with
`BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` (the documented manual
single-member path). 2 seeds.

| seed | verdict | frames | wall | findings (gating) |
|---|---|---|---|---|
| 42 | PASS | 1500 | 4.9 s | none |
| 43 | FAIL | 1500 | 4.0 s | 4 × `nodes_in_bounds`, 1 × `frozen_world_idle` (informational), 1 × `stalled_progress_advisory` (informational) |

Findings verbatim (seed 43, first frame 1124; four entities 128 px apart on
y, all at x = 1152 — level-list/panel tiles pushed past the right screen
edge after bot clicks, consistent with the level-import UI spawning a row of
sprites off-screen):

```
nodes_in_bounds 774v1 | entity 774v1 out of bounds and still moving away after 30 frames: (1152.00, 384.00, 1.00)
nodes_in_bounds 784v1 | entity 784v1 out of bounds and still moving away after 30 frames: (1152.00, 512.00, 1.00)
nodes_in_bounds 797v1 | entity 797v1 out of bounds and still moving away after 30 frames: (1152.00, 640.00, 1.00)
nodes_in_bounds 807v1 | entity 807v1 out of bounds and still moving away after 30 frames: (1152.00, 768.00, 1.00)
frozen_world_idle world | phantom transform writes for 150 frames — idle with 17 untried candidate(s) — waiting for input?
stalled_progress_advisory run | no verifiable progress surface: 2 channels ('entity_count', ...) matched the progress configuration (mode Auto); register game state types with BOTH the reflect...
```

Both seeds also showed the `frozen_world_idle` / `stalled_progress_advisory`
informational pair (idle turn-based menu waiting for input; the battery
declares no progress surface), which is the expected shape for a turn-based
game and matches the thetawave fixture's pinned advisory.

Interesting-not-yet-adjudicated observations, candidates for the full pass:

- A bot click at frame ~13 started the built-in auto-solver ("Solver: Solved
  (0 sec) … Solution: dllUdrruLLUluurDDlDRddlUrrruL…") and the level was
  marked solved — the explorer can finish levels by driving the solver UI.
- On seed 43 the solver logged `Solver: No solution (0 sec)` twice — playing
  imported/malformed levels may reach unsolvable states reachable by a player
  (count reconstructed from the state trace's five `AutoSolve` entries, since
  raw stdout logs were not persisted).
- The game logs `Loading levels from files` and reads its bundled `assets/`
  relative to the executable directory (worked from the cargo target dir;
  `cargo package`-style relocation is untested).

### Smoke seed 43 triage

The four gating `nodes_in_bounds` findings (entities 774v1/784v1/797v1/807v1
at x = 1152, stepping y by 128 px, first frame 1124) are judged **TRUE
POSITIVES** — a candidate real bug, not oracle false alarms.

Evidence from read-only inspection of the unmodified game source
(`ShenMian/sokoban-rs` @ `6e78f6e`):

- In `src/plugins/auto_solve.rs`, `update_tile_grid_position` assigns box
  `GridPositions` by zipping the `GridPosition` query items with
  `map.box_positions()` iterator order (around lines 186–199). The zip pairing
  between entity order and board order is not guaranteed to correspond, so a
  box can be assigned a grid cell that marches away from the board (column 9
  = x 1152), drifting the sprite offscreen during solver-search playback.
- `update_solver` replaces the board with solver `best_state` actions each
  tick while `AutoSolve` is active, and `smooth_tile_motion`
  (`src/systems/render.rs`) lerps every `(Transform, GridPosition)` entity
  toward its (changing) grid target.
- Seed 43 logged `Solver: No solution` twice (count reconstructed from the
  state trace's five `AutoSolve` entries; raw stdout logs were not
  persisted), i.e. the game entered `AutoSolve` repeatedly — matching the
  frame-1124 onset after the frame-13 click.

Severity: visual/progress-display bug during auto-solve playback
(cosmetic-leaning but on the unmodified game's real code path); flagged for
the game author, not a harness false alarm.

Caveat: this analysis is static; a human-visible reproduction (enter
AutoSolve on a level with multiple boxes, watch marks drift) should confirm
before reporting upstream.

False-alarm tally: **0 confirmed oracle false alarms on seed 43** — the
bounds findings are attributed to the game.

## TODO

- [ ] Full 20-seed evaluation (default sweep seed set, full battery duration)
      via `run_sweep_and_gate`, adjudicating the nodes_in_bounds cluster and
      collecting the verbatim findings into an issues file.
- [x] 2 planted bugs — **done, see
      [planted-bugs.md](planted-bugs.md)**: `spawn_board_skips_despawn`
      caught at frame 1 by panic+`system_error` on both seeds;
      `level_solved_event_never_written` missed, classified `oracle_gap`
      (suppressed `LevelSolved` path proven exercised via runtime-log
      equivalence: 36 solver cycles vs 34 clean, zero `#N Solved!` vs 4).
- [ ] Decide whether a vendored fixture or a fetch-script entry is warranted,
      or whether this stays a documentation-driven external validation only.
- [ ] Doc feedback upstream in this repo: the `cargo add` auto-generated
      feature name vs the tutorial's `playtest` feature; possibly a note on
      report paths resolving relative to the game's CWD.
