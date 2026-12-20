# atelier-chess held-out validation (in progress)

Status: **integration + smoke done; full evaluation TODO.**

This is the third held-out integration for the validation item: an external
game integrated strictly by following the project's own documentation
([tutorial](../tutorial/README.md)), with no prior harness knowledge on the
integrator side and no game-code changes beyond the documented entry points.

- **Upstream project**: [gjmoyer/atelier-chess](https://github.com/gjmoyer/atelier-chess)
  — "A cinematic, handcrafted chess atelier built with Bevy", MIT.
- **Commit integrated**: `e228b76ac56389412292f92d729a5f4cb4fd7d76` (upstream
  `main`, shallow clone; commit dated 2026-12-12, integrated 2026-12-19).
- **Bevy version**: 0.20.1 (game uses `bevy = "0.20.1"`, default features +
  `wav`/`dds`; harness release 0.42.0, also Bevy 0.20 — versions match, no
  override needed). Also a path workspace member (`engine/`, the chess +
  AI engine crate).
- **Input stack**: plain Bevy picking/UI (`ButtonInput<MouseButton>`,
  `Interaction`, `Pressed`, `Hovered`, custom `PointerState` synthesised
  from pointer + hover) — click-or-drag piece movement. Exercises the
  built-in pointer/drag path (the solitaire fixture's family), no third-party
  input crate.
- **Game surface**: a render-heavy 3D chess atelier — animated atmosphere
  backdrop with multiple scenes, orbit camera rig, full chess rules + built-in
  "Atelier" AI opponent (default settings: player White vs AI at Club level),
  labelled HUD buttons (Overhead, Sound, Settings), Undo / New Game,
  settings/design-studio panel, promotion and game-over overlays.

## Selection rationale

Chosen as a held-out fixture because it differs from every vendored fixture
and both prior held-outs along the axes the battery cares about:

- turn-based competitive game with a **built-in AI opponent**: the game makes
  its own moves between player turns, so state changes arise from a source
  the bot seed does not control — a new liveness/determinism shape neither
  the vendored fixtures nor solitaire/sokoban exercise;
- drag-or-click interaction where **drags are a first-class mechanic**
  (piece movement), plus an orbit camera rig (pitch/zoom/yaw driven by mouse
  drags) — the heaviest pointer-gesture surface so far;
- render-heavy: dynamic atmosphere (`bevy_atmosphere`-style sky scenes),
  screen-space effects, audio queue, high-resolution window (1680×1050,
  min-constrained 1360×900) — stresses headless render + takeover under a
  real scene graph, unlike the sprite-scale fixtures;
- multi-overlay UI graph (settings panel, promotion picker, game-over,
  confirm-new-game dialog) reachable through labelled buttons — good
  labelled-UI-surface traversal coverage;
- NOT vendored: integrated from a fresh shallow clone in `/tmp`, exactly the
  path a new user takes, so the docs themselves are under test.

## Integration recipe (exactly what was done)

Followed `docs/tutorial/README.md` steps 1–4 on a shallow clone of the game
at `/tmp/opencode/heldout/atelier-chess`:

1. `cargo add bevy_playtest --optional` — picked the latest release
   (0.42.0), same version as this repo's checkout.
2. Manual `Cargo.toml` fix-up after `cargo add`: renamed the auto-generated
   `bevy_playtest` feature to the documented `playtest` feature and added the
   self-dev-dependency:
   ```toml
   [dev-dependencies]
   # Self-dependency: activates our own `playtest` feature only for
   # test builds. Normal & release builds stay clean.
   atelier-chess = { path = "." }

   [features]
   playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
   ```
3. `src/main.rs`: the two cfg-gated helper pairs from the tutorial verbatim
   (`default_plugins()` / `playtest_plugins()`), then
   `default_plugins().set(WindowPlugin { ... }).set(AssetPlugin { ... })`
   where `DefaultPlugins` chained its two `.set()` calls, and
   `app.add_plugins(playtest_plugins());` once before the game's env-var
   branching (see deviations — the game has **two** `app.run()` sites).
4. `tests/playtest.rs`:
   ```rust
   #[test]
   fn playtest_battery() {
       bevy_playtest::battery::run_and_expect_clean(
           env!("CARGO_BIN_EXE_atelier_chess"),
           bevy_playtest::battery::BUILTIN_BATTERY,
       );
   }
   ```

The tutorial's claim of a three-file integration held: `Cargo.toml`,
`src/main.rs`, `tests/playtest.rs` and nothing else (plus the `cargo
add`-regenerated `Cargo.lock` and the smoke scenario per tutorial step 6).
One in-game placement
choice counted as a (logged, documented) deviation — see below. The
`cargo add` auto-feature rename is the same docs improvement opportunity
recorded in both prior held-out reports.

## Integration log

- **Minutes spent (docs read + integration + build + smoke + this report)**:
  ~35 total. Docs ~4 (tutorial + both prior reports loaded for structure),
  clone + code inspection ~6, integration edits ~4 (including the `cargo add`
  feature fix-up), builds ~9 wall (serial, not overlapped), smoke authoring +
  2 runs + report mining ~8, this report ~8.
- **Files touched in the game** (all documented entry points):
  - `Cargo.toml` (optional dep, `playtest` feature, self-dev-dependency)
  - `src/main.rs` (cfg'd helper pairs, plugin-group swap at the one
    `DefaultPlugins` site, one `playtest_plugins()` insertion)
  - `tests/playtest.rs` (new, tutorial boilerplate)
  - `playtests/smoke.json` (smoke scenario, not part of the documented
    integration — authoring is documented as step 6)
- **Files touched in bevy_playtest**: this report only
  (`docs/validation/atelier-chess.md`). The game is *not* vendored; nothing
  under `fixtures/` was changed.
- **Deviations (game-shape, not docs-failures), each logged**:
  - `main()` has **two `app.run()` call sites**: an `ATELIER_SCENES`
    survey/storyboard branch adds a subset of plugins, calls `app.run()` and
    `return`s before the main plugin graph. The tutorial's "add
    `playtest_plugins()` immediately before `.run()`" maps onto one site
    here; placing it *after* the main plugin batch would leave the
    `ATELIER_SCENES` branch without the harness. Chose one insertion
    *before* the env-var branch (right after `ClearColor`), which covers
    both run sites with a single documented-pattern line. In a scenario
    run `ATELIER_SCENES` is unset so the main path is the one taken — the
    choice matters for correctness of *other* environments, not for the
    smoke itself.
  - The game overrides `AssetPlugin::file_path` with its own `asset_root()`
    (bundled-resources probe, then a CWD-relative `"assets"` canonicalised
    if present). Consequence: the `BEVY_ASSET_ROOT` workaround needed in
    the solitaire report is **not applicable** here; instead the smoke
    binaries were simply run with the game clone as working directory, and
    asset loading produced zero errors.
  - `cargo add` again auto-generated a feature named `bevy_playtest`
    instead of the documented `playtest` (renamed manually, as above) —
    third occurrence of the known docs nit.
- **Obstacles**:
  - None during integration: no feature/API mismatch with Bevy 0.20.1, the
    two-`.set()` chain passes through `PlaytestDefaultPlugins` unchanged
    (it is a `PluginGroup` pass-through), and the first `cargo check`
    already compiled clean.

## Quality gates (verbatim results)

Under `TMPDIR=~/.cache/claude-build-tmp`, `ulimit -v 16000000` (16 GiB),
`CARGO_TARGET_DIR=~/.cache/claude-build-tmp/heldout-chess-target` (home
volume; `/tmp` at 96%):

- `cargo check`: **pass**, 1 m 30 s wall (clean dep build of the game tree).
- `cargo check --features playtest`: **pass**, 27.8 s wall (incremental deps).
- `cargo build --features playtest`: **pass**, 7 m 19 s wall.
- No compile errors of any kind in the playtest wiring. Despite the game's
  heavier render/audio feature set (double-precision deps: `bevy_atmosphere`-
  style backdrop, audio, dds textures), the 16 GiB virtual-memory ulimit held
  on all three gates — no retry at the escalated 24 GiB ceiling was needed
  (the escalation headroom existed because a lower ulimit had SIGABRT'd
  `bevy_pbr` LLVM compilation on a prior held-out game — sokoban-rs, at the
  prescribed 8 GiB; chess itself stayed within 16 GiB).

## Smoke run results

Scenario `playtests/smoke.json` (explorer bot, `duration_s: 25.0` →
1500 frames at the default 60 tps), game binary run directly with
`BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` (the documented manual
single-member path), working directory = the game clone (per the
`AssetPlugin::file_path` note above). 2 seeds.

| seed | verdict | frames | wall | findings (gating) |
|---|---|---|---|---|
| 42 | PASS | 1500 | 7.0 s | 1 × `stalled_progress_advisory` (informational) |
| 43 | PASS | 1500 | 7.2 s | 1 × `stalled_progress_advisory` (informational) |

Findings verbatim (identical on both seeds, `first_frame 0 … last_frame
1485`):

```
stalled_progress_advisory run | no verifiable progress surface: 2 channels ('entity_count', ...) matched the progress configuration (mode Auto); register game state types with BOTH the reflect trait and their ECS role (components: #[derive(Reflect)] with #[reflect(Component)]; resources: #[derive(Reflect)] with #[reflect(Resource)] — plus app.register_type in both cases), or declare markers/include_paths naming the game's observable state; advisory: the scenario does not declare what progress means
```

Coverage from the reports: seed 42 reached 14 places, tried 31 of 95
candidates (11 reacted, 64 never tried); seed 43 reached 13 places, tried
31 of 92 (11 reacted, 61 never tried). 88 pointer actions each, all clicks
(`hold=1`, no drags landed this smoke — the drag candidates stayed in the
untried pool).

Bot activity observed (via report state-trace + labelled UI surface, no
tuning applied): the explorer clicked the labelled HUD buttons (Overhead,
Sound, Settings, Undo, New Game) repeatedly, cycled the settings panel open
and closed, and clicked lower-half areas consistent with HUD/bottom-panel
widgets. Resource-change trace confirms real game-side reactions:
`game::Game` mutated at frames 152/561/629/969/1343 (undo / new-game resets
— consistent with the Undo/New Game click pattern), `GameSettings` +
`ConfigCache` toggled (frames 32, 219), and `audio::SfxQueue` enqueued 19
change events across the run.

Interesting-not-yet-adjudicated observations, candidates for the full pass:

- **Non-hermetic host side effect — player preferences & match records**:
  the game's `ConfigPlugin` (active in playtest runs; the game only skips it
  under its own `ATELIER_CAPTURE` env var) reads *and writes* real player
  preferences at `$HOME/Library/Application Support/Atelier Chess/
  settings.conf`, and `record.rs` maintains `record.conf` beside it (the
  macOS-style path is a game quirk — it is also used on Linux). Both files
  appeared fresh on this host during the smoke runs. Not a crash risk, but a
  20-seed sweep would overwrite a real player's saved prefs/records: the
  sweep should run with a scratch `HOME` (the game derives the directory
  from `std::env::var_os("HOME")`, so a sandboxed `HOME` fully contains it)
  — cheaper than the solitaire report's `xdg-open` problem to neutralise.
- **No `frozen_world_idle` advisory at all** — unlike both prior held-outs,
  which always paired the progress advisory with the idle-note. The animated
  atmosphere/cloud layer keeps transforming entities every frame, so the
  liveness watcher never sees a quiet world; a genuinely stuck chess game
  would be camouflaged inside that ambient motion. The 20-seed sweep should
  not rely on `frozen_world_idle` for this fixture; a declared
  progress surface (reflected `game::Game` turn/state fields) would be the
  honest signal.
- **Wall-clock ≪ simulated time** (≈7 s wall for 25 s simulated): the
  headless run-loop under the takeover runner is not pinned to real time for
  this game, so 1500 frames complete in ~⅓ wall of a real minute. Matches
  the sokoban report's pace, not solitaire's; irrelevant to correctness, but
  cheap sweeps.
- The AI opponent's own moves (if any completed inside 25 s) are invisible
  in the state trace's `Game` change frames because they coalesce with
  reset-driven changes; determining whether the bot ever completed a legal
  player move vs. AI reply cycle needs the full-duration sweep, not smoke.

### Smoke triage

No gating findings on either seed, so no true/false-alarm adjudication was
needed. The single `stalled_progress_advisory` is the battery's honest
"no declared progress surface" note (mode Auto, nothing registered) and
matches the pinned advisory from both prior reports — a known informational
shape, not a defect signal. Zero WARN/ERROR lines surfaced on either run
(log capture active, game logs silent apart from benign engine INFO).

False-alarm tally: **0 confirmed oracle false alarms**; **0 candidate real
bugs found in smoke** (two seeds, 25 s each).

## TODO

- [ ] Full 20-seed evaluation (default sweep seed set, full battery duration)
      via `run_sweep_and_gate`, adjudicating anything the explorer trips over
      in drag interactions (the untried candidate pool includes all drag
      gestures), and collecting the verbatim findings into an issues file.
- [ ] Sandbox the sweep with a scratch `HOME` before running (player-prefs /
      match-record side effect above), and decide policy for the game's own
      `ConfigPlugin` reads/writes.
- [ ] Declare a real progress surface for the sweep (`game::Game` turn /
      status fields registered as reflected types, or scenario
      `markers`/`include_paths`) so progress is verifiable and the
      ambient-motion camouflage noted above cannot mask a true stall.
- [x] 2 planted bugs — **done, see
      [planted-bugs.md](planted-bugs.md)**: both missed —
      `undo_leaves_stale_pieces` classified `indeterminate` (reach provably
      unsatisfiable headless: undo gated behind `can_undo` and the bot
      completes zero chess moves — drag-input limitation, no Escape key,
      `FocusPolicy::Block` scrim); `inverted_motion_blend_target` classified
      `oracle_gap` (reach satisfied from frame 0, but `frozen_world` is
      structurally unreachable as a gate — untried candidates + UI churn
      reset the stillness streak).
- [ ] Decide whether a vendored fixture or a fetch-script entry is warranted,
      or whether this stays a documentation-driven external validation only.
- [ ] Doc feedback upstream in this repo (shared with the sokoban/solitaire
      items): the `cargo add` auto-generated feature name vs the tutorial's
      `playtest` feature (now three occurrences); a note that games overriding
      `AssetPlugin::file_path` bypass the `BEVY_ASSET_ROOT` mechanism entirely
      (this game resolves its own asset root from the CWD), and a note that
      multi-entry `main()`s with early-returning secondary `run()` sites need
      the `playtest_plugins()` insertion placed before the branch.
