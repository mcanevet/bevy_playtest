# bevy-solitaire held-out validation (in progress)

Status: **integration + smoke done; full evaluation TODO.**

This is the second held-out integration for the validation item: an external
game integrated strictly by following the project's own documentation
([tutorial](../tutorial/README.md)), with no prior harness knowledge on the
integrator side and no game-code changes beyond the documented entry points.

- **Upstream project**: [2bndy5/bevy-solitaire](https://github.com/2bndy5/bevy-solitaire)
  — "Card & solitaire game", MIT.
- **Commit integrated**: `850746bcd8320883748787e64d1868a1334494a5` (upstream
  `main`, 2026-11-29).
- **Bevy version**: 0.20 (game uses `bevy = "0.20.0"`, resolving to 0.20.1;
  harness release 0.42.0, also Bevy 0.20 — versions match, no override needed).
- **Input stack**: plain Bevy UI + picking (`Interaction`, `MouseButton`,
  `KeyCode` over `bevy::prelude`) — no Leafwing, no enhanced-input; exercises
  the built-in UI/picking reader path the vendor fixtures don't cover.
- **Game surface**: main menu, per-game tables (Klondike, FreeCell, Spider,
  TriPeaks, Pyramid, Golf, Rows), settings screen, stats, donation/repo link
  buttons; drag-or-click card moves.

## Selection rationale

Chosen as a held-out fixture because it differs from every vendored fixture
along the axes the battery cares about:

- pointer-drag-centric gameplay: the core mechanic is dragging cards between
  piles via Bevy picking, exercising the mouse-move/press/release path far
  harder than the click-driven vendored fixtures;
- seven distinct mini-game modes plus menu/settings navigation reached through
  real UI buttons — wide screen-graph traversal for the explorer;
- state persistence to disk (`storage.rs`, save/resume per game mode) — the
  smoke runs already exercised "Resuming <game> after N moves" round-trips;
- NOT vendored: integrated from a fresh shallow clone in `/tmp`, exactly the
  path a new user takes, so the docs themselves are under test.

## Integration recipe (exactly what was done)

Followed `docs/tutorial/README.md` steps 1–4 verbatim on a shallow clone of
the game at `/tmp/opencode/heldout/bevy-solitaire`:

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
   bevy-solitaire = { path = "." }
   ```
3. `src/main.rs`: the two cfg-gated helper pairs from the tutorial verbatim
   (`default_plugins()` / `playtest_plugins()`), then
   `default_plugins().set(WindowPlugin { ... })` where `DefaultPlugins` was,
   and `.add_plugins(playtest_plugins())` after the game's own plugins,
   immediately before `.run()`.
4. `tests/playtest.rs`:
   ```rust
   #[test]
   fn playtest_battery() {
       bevy_playtest::battery::run_and_expect_clean(
           env!("CARGO_BIN_EXE_bevy_solitaire"),
           bevy_playtest::battery::BUILTIN_BATTERY,
       );
   }
   ```

The tutorial's claim of a three-file integration held: `Cargo.toml`,
`src/main.rs`, `tests/playtest.rs` and nothing else (plus the `cargo
add`-regenerated `Cargo.lock` and the smoke scenario per tutorial step 6).
No deviation from the
documented steps; the `cargo add` auto-feature rename is the same docs
improvement opportunity recorded in the [sokoban report](sokoban-rs.md).

## Integration log

- **Minutes spent (docs read + integration + build + smoke + this report)**:
  ~15 total. Docs ~2 (tutorial already loaded), integration edits ~4
  (including the `cargo add` feature fix-up), builds ~2.5 (wall), smoke runs
  and triage ~5.
- **Files touched in the game** (all documented entry points):
  - `Cargo.toml` (optional dep, `playtest` feature, self-dev-dependency)
  - `src/main.rs` (cfg'd helper pairs, two call sites)
  - `tests/playtest.rs` (new, tutorial boilerplate)
  - `playtests/smoke.json` (smoke scenario, not part of the documented
    integration — authoring is documented as step 6)
- **Files touched in bevy_playtest**: this report only
  (`docs/validation/bevy-solitaire.md`). The game is *not* vendored; nothing
  under `fixtures/` was changed.
- **Deviations from the environment, not the docs**:
  - Assets are resolved from the executable directory by default (Bevy falls
    back to `current_exe`/../assets when `CARGO_MANIFEST_DIR` is unset at
    runtime), so running the binary directly from `CARGO_TARGET_DIR`
    produced ~60 `bevy_asset::server: Path not found` ERRORs per deal and a
    FAIL verdict on the log-capture oracle. Fixed by running with
    `BEVY_ASSET_ROOT=<game clone>`. Environment setup, not a doc gap: the
    tutorial's `cargo test` path builds with the manifest dir ambient, where
    assets resolve naturally; only the manual binary-invocation shortcut
    needs the env var.
  - `/tmp` on this host is a 2.7 GiB volume at 94% capacity; built with
    `CARGO_TARGET_DIR=~/.cache/claude-build-tmp/heldout-solitaire-target` and
    wrote reports via `BEVY_PLAYTEST_REPORT` on the home volume. The
    un-rooted report path attempt failed with `No such file or directory`
    (parent dir absent), and the very first direct run before
    `BEVY_ASSET_ROOT` exited 3 with only the asset ERRORs gating. Neither
    issue is harness-specific.
- **Obstacles**:
  - None beyond the two environment notes above. The whole integration
    matched the docs; `cargo add`'s auto-generated feature name is the
    pre-existing docs nit.

## Quality gates (verbatim results)

- `cargo check`: **pass**, 40.2 s wall (clean dep build of the game tree).
- `cargo check --features playtest`: **pass**, 25.5 s wall (incremental deps).
- `cargo build --features playtest`: **pass**, 1 m 36 s wall.
- No compile errors of any kind in the playtest wiring.

## Smoke run results

Scenario `playtests/smoke.json` (explorer bot, `duration_s: 25.0` →
1500 frames at the default 60 tps), game binary run directly with
`BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` (the documented manual
single-member path) plus `BEVY_ASSET_ROOT` as above. 2 seeds.

| seed | verdict | frames | wall | findings (gating) |
|---|---|---|---|---|
| 42 | PASS | 1500 | 27.3 s | 1 × `log_warn` (informational), 1 × `frozen_world_idle` (informational), 1 × `stalled_progress_advisory` (informational) |
| 43 | PASS | 1500 | 28.9 s | same trio as seed 42 |

Findings verbatim (identical on both seeds):

```
log_warn bevy_core_pipeline::tonemapping | Camera 462v0 has `Tonemapping::None` with `DebandDither::Enabled`, so dithering has no effect. Use `Tonemapping::Linear` to keep dithering, or set `DebandDither::Disabled`. (x1)
frozen_world_idle world | phantom transform writes for 150 frames — idle with 24 untried candidate(s) — waiting for input?
stalled_progress_advisory run | no verifiable progress surface: 2 channels ('entity_count', ...) matched the progress configuration (mode Auto); register game state types with BOTH the reflect trait and their ECS role (components: #[derive(Reflect)] with #[reflect(Component)]; resources: #[derive(Reflect)] with #[reflect(Resource)] — plus app.register_type in both cases), or declare markers/include_paths naming the game's observab
```

Bot activity observed (log INFO lines, no tuning applied): across the two
seeds the explorer dealt or resumed Klondike, Golf, Spider (2 suits),
TriPeaks, Pyramid and FreeCell, drove save/resume round-trips
("Resuming TriPeaks after 1 moves"), and on both seeds clicked the
donation/repo link buttons.

Interesting-not-yet-adjudicated observations, candidates for the full pass:

- **External process side effect**: `src/links.rs` `open()` spawns
  `xdg-open <url>` as a real subprocess on native builds, so the bot's link
  clicks ("Opening https://paypal.me/Brendan884", github.com, itch.io, ...)
  open actual browser tabs on the host machine during headless playtests.
  Logged at INFO by the game itself; the harness only sees benign INFO logs.
  A full sweep should either stub `xdg-open`/`BROWSER` in the environment or
  accept the tab storm as documented behavior — not a game bug, but an
  unavoidable side effect of pointer-driven playtesting of this game.
- Explorer coverage was strong (seed 42: 73/198 candidates tried, 8 places
  reached; seed 43: 79/190 tried, 9 places reached), with >100 untried
  candidates left — drag-heavy surfaces (card pile drags) remain largely
  untried by the scheduler.
- The game persists saves per game mode; smoke runs started with prior-save
  state resumptions on the second deal of each mode. Determinism note: bot
  input is seed-driven, but save-file state read at startup is a game-side
  filesystem effect outside the bot seed's control — a caveat for the
  20-seed sweep's replay expectations.

### Smoke triage

No gating findings on either seed, so no true/false-alarm adjudication was
needed. The informational trio is expected shape: a menu/idle-bound turn by
the explorer waiting for input (`frozen_world_idle` with 24 untried
candidates, matching the sokoban report's pinned advisory pair), and the
`stalled_progress_advisory` is the battery's honest "no declared progress
surface" note for a game that registers no reflected game-state types. The
`log_warn` tonemapping warning is engine-level (camera config, not game
logic) and upstream Bevy guidance, not a defect signal.

False-alarm tally: **0 confirmed oracle false alarms**; **0 candidate real
bugs found in smoke** (two seeds, 25 s each).

## TODO

- [ ] Full 20-seed evaluation (default sweep seed set, full battery duration)
      via `run_sweep_and_gate`, adjudicating anything the explorer trips over
      in drag interactions (the untried candidate pool is large), and
      collecting the verbatim findings into an issues file.
- [ ] Decide an environment policy for the `xdg-open` side effect before the
      sweep (stub `BROWSER`, or run in a profile).
- [ ] 2 planted bugs in a scratch fork (game logic untouched in this tree).
- [ ] Decide whether a vendored fixture or a fetch-script entry is warranted,
      or whether this stays a documentation-driven external validation only.
- [ ] Doc feedback upstream in this repo (shared with the sokoban item): the
      `cargo add` auto-generated feature name vs the tutorial's `playtest`
      feature; a note that running the binary directly needs
      `BEVY_ASSET_ROOT` when assets live in the game tree (sokoban's sibling
      observation), and that report paths must have their parent directory
      pre-created.
