# Held-out game validation

> **Mixed-era evidence.** The per-game reports and the tabulated sweeps on this
> page are historical v0.42.0 / main 58a5817 evidence. The current v0.52.x
> rerun is recorded separately in
> [v0.52-results.md](v0.52-results.md); historical tables are not rewritten.

Index of the held-out integration campaign: external Bevy games integrated
strictly by following the [tutorial](../tutorial/README.md), with no prior
harness knowledge on the integrator side, no game-code changes beyond the
documented entry points, and no vendoring — each game came from a fresh
shallow clone outside the repository, exactly the path a new user takes, so
the docs themselves are under test.

## Reports

| Game | Genre | Upstream | License | Report |
|---|---|---|---|---|
| sokoban-rs | puzzle (grid, solver) | [ShenMian/sokoban-rs](https://github.com/ShenMian/sokoban-rs) | Apache-2.0 | [sokoban-rs.md](sokoban-rs.md) |
| bevy-solitaire | card (drag-driven) | [2bndy5/bevy-solitaire](https://github.com/2bndy5/bevy-solitaire) | MIT | [bevy-solitaire.md](bevy-solitaire.md) |
| atelier-chess | board (AI opponent, 3D) | [gjmoyer/atelier-chess](https://github.com/gjmoyer/atelier-chess) | MIT | [atelier-chess.md](atelier-chess.md) |
| slay-the-crypt | rhythm deckbuilder | [manuelmauro/slay-the-crypt](https://github.com/manuelmauro/slay-the-crypt) | MIT OR Apache-2.0 | [slay-the-crypt.md](slay-the-crypt.md) |
| Wanderlands | voxel sandbox | [jherrma/Wanderlands](https://github.com/jherrma/Wanderlands) | GPL-3.0-only | [wanderlands.md](wanderlands.md) |

The consolidated 20-seed held-out sweeps for all five games are covered in
[sweeps.md](sweeps.md).

## Current-release status

The five external games were rerun on **v0.52.x** on 2026-12-23 using the
existing recorded-commit clones and their documented integration wiring, with
only the `bevy_playtest` dependency repointed at the current checkout. Results
are recorded in [v0.52-results.md](v0.52-results.md):

- **Smoke**: all 10 runs (two seeds × five games) `pass`, 0 gating findings.
  sokoban-rs' historical `nodes_in_bounds` candidate and slay-the-crypt's
  historical `frozen_world` finding did not reproduce.
- **20-seed clean sweeps**: **100/100 `pass`, 0 gating findings**. Only
  informational findings remained: bevy-solitaire `log_warn` 20/20,
  slay-the-crypt `log_warn` 4/20, Wanderlands
  `unconsumed_messages_blind` 20/20 and `log_warn` 6/20.
- This rerun reused the old integration wiring rather than recreating fresh
  clones through the tutorial; provenance, the exact scenario, environment
  isolation, and the timeout/retry notes are documented in
  [v0.52-results.md](v0.52-results.md).

## Historical real upstream bug finding: thetawave arena escape

The thetawave fixture's longer evaluation runs surfaced a **real upstream game
bug**, not a harness false alarm (recorded 2026-12-14, before the v0.52 line):

- On a longer gameplay run (seed 2), `nodes_in_bounds` flagged entities
  `589v39` at `(782.62, -1260.44, 20)` and `644v37` at
  `(598.54, -1260.44, 20)`, still moving away after 30 frames.
- Triage found the arena's side barriers at `x = ±500` (`arena/barrier.rs`),
  while the despawn gate at `y = -600` is only 1000 units wide
  (`arena/gate.rs:20`). Entities that escape past a side wall fall forever
  without ever reaching the gate. The oracle is correct.
- The 20 × 1200-frame audit runs did not reproduce it because those runs were
  too short; the first 20-seed audit flagged `nodes_in_bounds` on 3/20 seeds,
  and the post-fix audit on 1/20 (that audit had 2/20 total gating failures;
  the other was a `log_warn` case).
- No upstream report was filed (the follow-up was dropped); a proper upstream
  fix is to widen the despawn gate or despawn entities once they pass the side
  walls. See the
  [thetawave fixture reference](../reference/thetawave-fixture.md#known-historical-upstream-gameplay-bug).

This finding also shows why the current v0.52 release still needs fresh
external-game validation rather than inheriting the 0.42 tables above.

## Frozen selection rationale

The five games were chosen before any integration work began, from a
candidate pool of **16 games researched**, using these criteria:

- **Independent authors** — no game written by anyone involved with the
  harness; the docs must be tested on a stranger's code.
- **Bevy 0.20.x verified from each game's `Cargo.toml`** — matching the
  harness's Bevy version, so integrations exercise the documentation rather
  than version-migration workarounds.
- **Genre spread across puzzle / card / board / rhythm / sandbox** — disjoint
  gameplay and render shapes from every vendored fixture (continuous-physics
  thetawave is currently the only third-party vendored surface).
- **Keyboard + mouse input** — exercisable by the seeded explorer bot.
- **Offline** — no server, account, or network dependency at run time.
- **Permissive licenses** — inspected and recorded per game (Wanderlands is
  GPL-3.0-only; its report documents integration, nothing is redistributed).

Two further candidates — **yinguobing/paidazi** and **maxnoller/citysim** —
were identified as holdouts and remain **untouched** so they are available
as unseen fixtures for the final evaluation.

## Summary table (integration + smoke, day one)

All games used harness release 0.42.0, integration via tutorial steps 1–4,
two smoke seeds (42, 43), explorer bot, 25 s / 1500 frames per seed.

| Game | Minutes to integrate | Documented entry points (3)¹ | Deviations from the docs | Smoke verdicts (seed 42 / 43) | Gating findings |
|---|---|---|---|---|---|
| sokoban-rs | ~30 | 3 (`Cargo.toml`, `src/main.rs`, `tests/playtest.rs`) | none; `cargo add` auto-feature rename nit only | PASS / FAIL | 4 × `nodes_in_bounds` (seed 43) → true positive |
| bevy-solitaire | ~15 | 3 (`Cargo.toml`, `src/main.rs`, `tests/playtest.rs`) | none; auto-feature rename nit only | PASS / PASS | 0 |
| atelier-chess | ~35 | 3 (`Cargo.toml`, `src/main.rs`, `tests/playtest.rs`) | one documented judgment call: single `playtest_plugins()` insertion before the env-var branch, because `main()` has two `app.run()` sites; game's own `AssetPlugin::file_path` override bypasses `BEVY_ASSET_ROOT` | PASS / PASS | 0 |
| slay-the-crypt | ~50 | 3 (`Cargo.toml`, `src/main.rs`, `tests/playtest.rs`) | zero game-shape deviations; one self-inflicted duplicate `[features]` key during fix-up (~1 min) | FAIL / FAIL (byte-identical) | 1 × `frozen_world` per seed → false-alarm candidate |
| Wanderlands | ~55 | 3 (`Cargo.toml`, `src/app.rs` — the `DefaultPlugins` wiring lives there, not the one-line `main.rs` shim — and `tests/playtest.rs`), plus the `cargo add` side-effect `Cargo.lock` bump it chose to flag | structural, not doc conflicts: helper pair placement moved to `src/app.rs`; game offers its own `WANDERLANDS_DATA_DIR` override for data-folder containment | PASS / PASS | 0 gating; 29–30 warn-only |

¹ The column counts the 3 documented entry points; every game's working tree
also gained `playtests/smoke.json` and a regenerated `Cargo.lock` from
`cargo add` — 4 files created (Wanderlands' report discloses the `Cargo.lock`
bump; the other integrations' logs list `playtests/smoke.json` too).

## Findings across the five

### True-positive bug candidates

- **sokoban-rs — `auto_solve` zip-ordering drift** (seed 43, 4 gating
  `nodes_in_bounds` findings). In `src/plugins/auto_solve.rs`,
  `update_tile_grid_position` zips `GridPosition` query items with
  `map.box_positions()` iterator order; the pairing between entity order and
  board order is not guaranteed to correspond, so a box can be assigned a
  grid cell that marches away from the board (column 9 = x 1152), drifting
  its sprite off-screen during solver-search playback. Judged a candidate
  real game bug on the unmodified game's real code path (visual/progress
  display, cosmetic-leaning), pending a human-visible reproduction. See
  [sokoban-rs.md](sokoban-rs.md#smoke-seed-43-triage).

### False-alarm adjudications

- **slay-the-crypt — `frozen_world` on both seeds**: the 430-frame silent
  window sits entirely on the Guide screen, which changes only on
  Left/Right/Enter/Escape; the bot sent only unbound input during the
  window. A game with zero ambient animation turns any healthy
  wait-for-valid-input into a `frozen_world` — the mirror image of
  atelier-chess, where the always-moving atmosphere backdrop camouflages
  real stalls. See [slay-the-crypt.md](slay-the-crypt.md#smoke-triage).
- **Wanderlands — `resource_world_mismatch` (retired)**: fired 20/20
  seeds pairing per-tick resources (`PlayTime`, `PointedAt`, `Water`, …)
  against burstily-(de)spawning chunk-mesh components (`WorldMesh<_>`,
  `CaveLayer`) whose lifecycle is the game's designed asynchronous chunk
  streaming — pure noise, never a game bug. The rule caught nothing
  across the whole campaign, so it was deleted outright rather than
  given a new exclusion feature (see
  [wanderlands.md](wanderlands.md#smoke-triage-notes)).

The solo gating-findings tally: 0 gating findings on three games, sokoban's
four are the true positive above, crypt's pair are the false-alarm
adjudication above.

## Cross-cutting environment lessons

Recurring environment facts, gathered so future integrations don't rediscover
them (none are harness bugs):

- **Asset roots**: games resolve assets relative to the executable directory
  by default, so running a smoke binary directly from `CARGO_TARGET_DIR`
  needs `BEVY_ASSET_ROOT=<game clone>` (bevy-solitaire: ~60 asset errors and
  a FAIL verdict without it). Games that override `AssetPlugin::file_path`
  (atelier-chess) bypass `BEVY_ASSET_ROOT` entirely and instead need the
  game clone as working directory.
- **Scratch `HOME` for preference-writing games**: atelier-chess writes real
  player preferences and match records under a (macOS-style, even on Linux)
  `$HOME/Library/Application Support/` path — superseded by the sweep finding
  below: the harness' child-`HOME` sandbox already covers this (integration
  smokes predate the discovery, which is why the scratch-`HOME` advice
  existed at all).
- **Use data-dir overrides when the game offers them**: Wanderlands documents
  `WANDERLANDS_DATA_DIR`, the neat escape hatch — one scratch dir per seed,
  no scratch `HOME` needed.
- **Scratch-volume disk pressure**: building on a small scratch volume caused
  `No space left on device` rustc-LLVM and report-write failures
  (sokoban-rs); pointing `CARGO_TARGET_DIR`, `TMPDIR`, and
  `BEVY_PLAYTEST_REPORT` at a roomier volume fixed it.
- **`ulimit -v 16000000` (16 GiB), not the prescribed 8 GiB**: the 8 GiB
  virtual-memory limit SIGABRTs `bevy_pbr` LLVM compilation at the game's
  `opt-level = 3` debug-deps profile (sokoban-rs); 16 GiB held on every
  subsequent build across all five games.
- **The `cargo add` auto-feature-rename nit, every time**: `cargo add
  bevy_playtest --optional` generates a feature named after the dependency
  (`bevy_playtest = ["dep:bevy_playtest"]`) instead of the documented
  `playtest` feature, so the tutorial's manual step silently differs from
  what the tool produces (four recorded occurrences; every integration did
  the same manual rename). The README and tutorial now document this.
- **Child `HOME` is already sandboxed by the harness** (at validation time:
  fresh cwd/HOME/XDG plus a read-through cwd mirror in `battery.rs`; the
  current battery runs in the caller's worktree with fresh HOME/XDG), so
  preference-writing games are contained with zero config —
  atelier-chess' `$HOME/Library/Application Support/` writes never touched the
  real profile across the 20-seed sweep.
- **Pipewire default works headless for cpAL-based games** (slay-the-crypt's
  SongClock validated clean), but a dummy/zero-latency audio backend knob is a
  legitimate feature request for reproducible audio-derived timings — forcing
  null-ALSA distorts the virtual clock ~30× and is unusable for measurement.
- **The bench CLI's one-process seed loop prevents per-seed external state
  management** — any game needing a between-seeds wipe (Wanderlands' data dir,
  solitaire's config dir) must fall back to a manual per-seed protocol.
  Feature-request candidate: per-seed hooks, or a supported multi-seed manual
  runner.

## Bottom line

Quick-start-only integration met the 30-minute integration guideline from
the plan on 2 of 5 games (~15 / ~30 / ~35 / ~50 / ~55 — solitaire ~15 and
sokoban-rs ~30 met it; atelier-chess ~35 was just over; crypt ~50 and
Wanderlands ~55 were well over), **zero harness changes were
needed on any game**, and day one surfaced **1 real bug candidate**
(sokoban-rs' `auto_solve` zip-ordering drift). All five reports remain at
status *integration + smoke done* from the day-one round; the 20-seed clean
sweeps are recorded in [sweeps.md](sweeps.md) (historical) and the
current-release rerun in [v0.52-results.md](v0.52-results.md). Planted-bug
rounds are recorded for three of five games in
[planted-bugs.md](planted-bugs.md); the remaining two games' planted-bug
rounds and the two holdout games remain final-evaluation work.
