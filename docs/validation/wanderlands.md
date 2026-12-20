# Wanderlands held-out validation (in progress)

Status: **integration + smoke done; full evaluation TODO.**

Third held-out integration for the validation item: an external game
integrated strictly by following the project's own documentation
([tutorial](../tutorial/README.md)), with no prior harness knowledge on the
integrator side and no game-code changes beyond the documented entry points.

- **Upstream project**: [jherrma/Wanderlands](https://github.com/jherrma/Wanderlands)
  — "a voxel sandbox game", GPL-3.0-only.
- **Commit integrated**: `4341fd3581468c770b3cb509ccbe0bd8b352f0db` (upstream
  `main`, 2026-12-19).
- **Bevy version**: pinned exactly (`bevy = "=0.20.1"`, plus `libm`/`wav`
  features); harness release 0.42.0, also Bevy 0.20 — versions match, no
  override needed. Toolchain pinned to 1.100.1 via `rust-toolchain.toml`
  (matched the local default install).
- **Architecture note**: lib + thin bin. `src/main.rs` is a one-line shim
  (`wanderlands::app::run()`); the `DefaultPlugins` wiring lives in
  `src/app.rs`, so the tutorial's "src/main.rs" step landed there instead
  (see integration log).

## Selection rationale

Chosen as a held-out fixture because it differs from every vendored fixture
and every previous held-out game along the axes the battery cares about:

- 3D voxel sandbox with **streaming world generation** — chunk meshes
  (`WorldMesh`, `CaveLayer`) spawn/despawn in bursts as the world streams in,
  exercising liveness/bounds semantics against bursty-churn geometry rather
  than continuous physics or discrete grid steps;
- heavy deterministic world-gen discipline (AGENTS.md rule 27: seeded
  generators only, `libm` float functions for cross-target determinism) —
  the opposite of fixture randomness noise;
- **persistent state the harness didn't create**: settings and world saves
  in a platform data folder, read at startup (determinism caveat, below);
- wall-clock coupling in shipped game code (`chrono::Local::now()` for the
  day/night cycle, `getrandom` for new-world seeds) — a source of uncontrolled
  run-to-run divergence no other fixture exercises;
- NOT vendored: integrated from a fresh shallow clone in `/tmp`, exactly the
  path a new user takes, so the docs themselves are under test.

## Integration recipe (exactly what was done)

Followed `docs/tutorial/README.md` steps 1–4 on a shallow clone of the game
at `/tmp/opencode/heldout/wanderlands`:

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
   wanderlands = { path = ".", features = ["playtest"] }
   ```
3. `src/app.rs`: the two cfg-gated helper pairs from the tutorial verbatim
   (`default_plugins()` / `playtest_plugins()`), then
   `default_plugins().set(WindowPlugin { ... })` where `DefaultPlugins` was,
   and `.add_plugins(playtest_plugins())` after the game's own `GamePlugins`
   group, immediately before `.run()`.
4. `tests/playtest.rs`:
   ```rust
   #[test]
   fn playtest_battery() {
       bevy_playtest::battery::run_and_expect_clean(
           env!("CARGO_BIN_EXE_wanderlands"),
           bevy_playtest::battery::BUILTIN_BATTERY,
       );
   }
   ```

The tutorial's claim of a three-file integration held: `Cargo.toml`,
`src/app.rs` (in place of `src/main.rs`, because that is where this game's
plugin wiring lives — a one-line `main.rs` shim is not an integration
surface), `tests/playtest.rs` and nothing else. `cargo add` again
auto-generated the dependency-named feature (third occurrence of the same
doc-improvement nit).

## Integration log

- **Minutes spent (docs read + integration + build + smoke + this report)**:
  ~55 total. Repo/game orientation ~12, integration edits ~10, build gates
  ~13 wall (overlaps with reading), smoke runs ~1 wall (2 seeds × ~10 s +
  containment setup), report writing ~20.
- **Files touched in the game** (all documented entry points):
  - `Cargo.toml` (optional dep, `playtest` feature, self-dev-dependency);
    `Cargo.lock` updated by `cargo add` as a side effect (3 `tracing` crates
    bumped within semver) — unavoidable with the tool-based step, flagged
    because the game pins its engine exactly but not its lockfile edges.
  - `src/app.rs` (cfg'd helper pairs, two call sites)
  - `tests/playtest.rs` (new, tutorial boilerplate)
  - `playtests/smoke.json` (smoke scenario, not part of the documented
    integration — authoring is documented as step 6)
- **Files touched in bevy_playtest**: this report only
  (`docs/validation/wanderlands.md`). The game is *not* vendored; nothing
  under `fixtures/` was changed.
- **Deviations from the environment, not the docs**:
  - Shared-box hygiene: builds used `CARGO_TARGET_DIR=
    ~/claude-build-tmp/target-wanderlands`, reports
    `BEVY_PLAYTEST_REPORT=$HOME/claude-build-tmp/wanderlands-reports/<seed>.json`,
    and `TMPDIR=~/.cache/claude-build-tmp` (with `ulimit -v 16000000`) —
    `/tmp` is near-full and other integrations run concurrently. No build
    failure occurred; unlike the sokoban run, nothing had to be retried.
  - Data-folder containment: the game writes (and at startup reads) a
    platform data folder — `$XDG_DATA_HOME/wanderlands` or
    `$HOME/.local/share/wanderlands` on Linux, or `dev-data/` next to the
    executable for debug builds (`src/storage/location.rs`). Both leak
    outside the game directory and would share state across runs/seeds.
    Mitigation used the game's own documented override,
    `WANDERLANDS_DATA_DIR=<scratch>/seed<N>` (highest-priority fallback after
    `--data-dir`), one scratch dir per seed — no scratch `HOME` needed.
- **Obstacles**:
  - `cargo add bevy_playtest --optional` auto-generates a feature named
    after the dependency instead of the documented `playtest` feature
    (recurring nit, now seen on three integrations).
  - Nothing else. The whole integration matched the docs; the only
    per-game judgment call was placing the helper pair in `src/app.rs`
    instead of `src/main.rs` (structural, not a doc conflict: the docs say
    "replace your `DefaultPlugins` wiring", wherever it lives).

## Quality gates (verbatim results)

- `cargo check`: **pass**, 3m12s wall.
- `cargo check --features playtest`: **pass**, 1m45s wall (incremental deps).
- `cargo build --features playtest`: **pass**, 7m40s wall.
- No compile errors of any kind in the playtest wiring. Notably the game's
  strict lint posture (`unsafe_code = deny`, `unwrap_used/expect_used/panic
  = deny` in `[lints.clippy]`) coexists with the harness wiring untouched.

## Smoke run results

Scenario `playtests/smoke.json` (explorer bot, `duration_s: 25.0` →
1500 frames at the default 60 tps), game binary run directly with
`BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` (the documented manual
single-member path). 2 seeds.

| seed | verdict | frames | wall | findings (gating) |
|---|---|---|---|---|
| 42 | PASS | 1500 | 10.3 s | 0 gating; 29 warn-only |
| 43 | PASS | 1500 | 10.1 s | 0 gating; 30 warn-only |

The bot walked the real game flow on both seeds: `MainMenu → NewWorld →
InGame` (seed 42 entered the game at frame 271, seed 43 at 203; seed 42 also
opened the `Inventory` screen at frame 889 and seed 43 at frame 1300) —
i.e. the explorer generated a
new world from the menu and played inside a streamed voxel world, including
world-gen mesh churn, day/night, fluids and crop growth.

Warn-only findings verbatim shape (seed 42; seed 43 identical modulo frames):

```
resource_world_mismatch wanderlands::hud::debug_overlay::FrameRateMeter <-> wanderlands::render::caves::CaveLayer | f 299 n 1201
resource_world_mismatch wanderlands::player::pointing::PointedAt <-> wanderlands::render::caves::CaveLayer | f 299 n 1201
resource_world_mismatch wanderlands::blocks::crop_growth::CropGrowth <-> wanderlands::render::caves::CaveLayer | f 300 n 400
... (per-tick resources ↔ burstily-(de)spawning chunk-mesh components; 27 of 29 findings this shape)
unconsumed_messages_blind message_channels | f 1500 n 1
  the unconsumed_messages audit withheld its findings: a non-engine observer is present ...; a read-all system is present — candidate channels that may be dead wiring: [wanderlands::inventory::pointer::DropHeldStack]
stalled_progress_advisory run | f 0 n 1
  no verifiable progress surface: 2 channels ('entity_count', ...) matched the progress configuration (mode Auto); register game state types with BOTH the reflect trait and their ECS role ...
```

### Smoke triage notes

- **`resource_world_mismatch` (27–28 of the findings): harness heuristic
  false alarms, confidently judged.** These pair frequently-changing
  per-tick resources (`PlayTime`, `Water`, `Lava`, `PointedAt`,
  `FrameRateMeter`, `BreakProgress`, `ChunkStore`, …) against the game's
  chunk-mesh components (`WorldMesh<_>`, `CaveLayer`) whose lifecycle is
  deliberately bursty: chunks stream in/out as the player moves
  (`src/world/streaming.rs`), so spawn/despawn deltas land in bursts and
  coincide with a per-tick resource change only by chance. The learned
  associations sit just under the 100% confidence bar (80%–99%), which is
  the signature of a heuristic stretched across two genuinely decoupled
  update disciplines, not of a game bug. Confirmed by read-only inspection:
  chunk streaming is the game's designed asynchronous path, and nothing in
  the pairs' game code couples them (no game code reads `PointedAt` to
  spawn `CaveLayer`). Pure-oracle side candidate: the rule may deserve a
  low-frequency-resource exclusion or a higher bar when the paired
  component's lifecycle is known-bursty.
- **`stalled_progress_advisory`: expected informational.** The game derives
  none of its state with `Reflect` (capability census:
  `reflected_gameplay_types` 0), so the battery has no progress surface; a
  scenario declaring the game's own progress resources (e.g. `PlayTime`,
  `ChunksUnderWay`) would silence it — a scenario-authoring TODO, not a
  game or harness defect.
- **`unconsumed_messages_blind`: informational, withheld.** The audit names
  `wanderlands::inventory::pointer::DropHeldStack` as a candidate dead
  channel but explicitly withheld the verdict (private observer access sets
  in bevy 0.20 + exclusive/read-all systems). Worth a look in the full
  pass; not adjudicable from this smoke.
- **False-alarm tally: 0 gating findings; all warn-only findings accounted
  for above.** No true-positive bug surfaced in the smoke.
- **Determinism caveats (recorded, unadjudicated)**: the game reads
  `chrono::Local::now()` for the day/night cycle (`src/day_night/mod.rs`)
  and `getrandom::u64()` for new-world seeds (`src/worldgen/seed.rs`),
  neither controlled by the bot seed (the battery's OS-randomness shim may
  cover the `getrandom` call; the clock read is not). Two same-seed re-runs
  are therefore not guaranteed to be verdict-identical; the determinism
  how-to is the place to quantify this in the full pass.

## TODO

- [ ] Full 20-seed evaluation (default sweep seed set, full battery duration)
      via `run_sweep_and_gate`, adjudicating the `resource_world_mismatch`
      family at scale and collecting verbatim findings into an issues file.
- [x] 2 planted bugs — **done, see
      [planted-bugs.md](planted-bugs.md)**: `ground_collision_eaten_on_move_axis`
      caught 2/2 at frame 1114 via `nodes_in_bounds`;
      `inventory_add_forgets_stack_count` missed, classified
      `exploration_gap` (out-of-band panic confirmation via 29 failing
      in-tree `cargo test --lib inventory::` unit tests, but the pickup
      path is unreachable headless — the click-only bot cannot break
      blocks, bounding item-economy coverage).
- [ ] Decide whether a vendored fixture or a fetch-script entry is warranted,
      or whether this stays a documentation-driven external validation only.
- [ ] Doc feedback upstream in this repo: the `cargo add` auto-generated
      feature name vs the tutorial's `playtest` feature (third strike); a
      note that the tutorial's "src/main.rs" means "wherever the game wires
      `DefaultPlugins`" (lib+bin games put it elsewhere); possibly a note on
      games whose platform data folder leaks outside the game directory
      (Wanderlands documents `WANDERLANDS_DATA_DIR`, the neat escape hatch).
