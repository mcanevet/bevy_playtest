# slay-the-crypt held-out validation (in progress)

Status: **integration + smoke done; full evaluation TODO.**

This is the fourth held-out integration for the validation item: an external
game integrated strictly by following the project's own documentation
([tutorial](../tutorial/README.md)), with no prior harness knowledge on the
integrator side and no game-code changes beyond the documented entry points.

- **Upstream project**: [manuelmauro/slay-the-crypt](https://github.com/manuelmauro/slay-the-crypt)
  — "the rhythm deckbuilder demo", dual-licensed MIT OR Apache-2.0.
- **Commit integrated**: `afeddd14df0e4737b691cd5db16a9fe3660336de` (upstream
  `main`, shallow clone, dated 2026-12-01).
- **Bevy version**: 0.20.1 (game uses `bevy = "0.20.1"` default features +
  `wav`; harness release 0.42.0, also Bevy 0.20 — versions match, no override
  needed). Edition-2024 workspace with a logic/render split: the whole game
  core (combat, cards, encounters, enemies, timing, RNG) lives in the
  `crypt-core` member crate; `src/` is presentation (art, audio synth, HUD,
  menus, screens).
- **Input stack**: plain Bevy `ButtonInput<KeyCode>` +
  `KeyboardInput` messages + a keyboard→gamepad-button alias table —
  keyboard-first (arrows, Enter, Space, Escape, R, color keys J/F/K/D),
  gamepad mirror. No third-party input crate. Menus are text choices driven
  by keys; the harness's `ui_surface` scan found **zero interactables**
  (the game builds its UI from text, not clickable widgets) — the first
  held-out whose surface is essentially all keys.
- **Game surface**: a rhythm deckbuilder — title menu (Start / How to Play /
  Calibrate / Tempo / Display / Quit), a multi-page How-to-Play guide, a
  calibration screen, and the run itself: card notes (colors J/F/K/D) and
  parries (Space) must land inside a ±100 ms beat window (±40 ms Perfect),
  judged against a song clock derived from the music **audio sink's playback
  position**, smoothed by frame time, never moving backwards
  (`crypt-core::timing::SongClock`; "audio-playback-is-the-beat-clock").
  Fully procedural art and audio (no asset files at all in the repo), fully
  procedural rng (crate-local, deck shuffles and card rewards only).

## Selection rationale

Chosen as a held-out fixture because it differs from every vendored fixture
and all three prior held-outs along the axes the battery cares about:

- **beat/rhythm timing driven by an audio clock**: the task brief explicitly
  flagged rhythm mechanics as flaky-under-headless candidates. This is the
  first held-out whose central mechanic is judged against wall-derived audio
  playback time rather than sim time — the harshest possible probe of the
  harness's headless environment (see the beat-timing note below: the
  verdict is that the sink does not exist under takeover).
- **keyboard-only menu navigation**: the explorer's key candidates get their
  first held-out workout on a game where clicks are near-inert (menus ignore
  them entirely), inverting the chess fixture's drag-heavy pointer surface.
- **zero ambient animation**: pure static UI text screens — the exact
  inverse of the chess atelier's always-moving backdrop, i.e. the frozen-
  world oracle's hardest false-alarm environment. Where chess camouflages a
  real stall inside ambient motion, this game makes a healthy idle menu look
  identical to a soft-lock. Both extremes now exercised.
- cleanly separated logic crate (`crypt-core`) with its own unit tests —
  a good future anchor for in-process/reflected-progress declaration work;
- NOT vendored: integrated from a fresh shallow clone in `/tmp`, exactly the
  path a new user takes, so the docs themselves are under test.

## Integration recipe (exactly what was done)

Followed `docs/tutorial/README.md` steps 1–4 on a shallow clone of the game
at `/tmp/opencode/heldout/slay-the-crypt`:

1. `cargo add bevy_playtest --optional` — picked the latest release
   (0.42.0), same version as this repo's checkout.
2. Manual `Cargo.toml` fix-up after `cargo add`: renamed the auto-generated
   `bevy_playtest` feature to the documented `playtest` feature and added the
   self-dev-dependency:
   ```toml
   [dev-dependencies]
   # Self-dependency: activates our own `playtest` feature only for
   # test builds. Normal & release builds stay clean.
   slay-the-crypt = { path = "." }

   [features]
   playtest = ["dep:bevy_playtest", "bevy_playtest/takeover"]
   ```
3. `src/main.rs`: the two cfg-gated helper pairs from the tutorial verbatim
   (`default_plugins()` / `playtest_plugins()`), then
   `default_plugins().set(WindowPlugin { ... }).set(logging::plugin())`
   where `DefaultPlugins` chained its two `.set()` calls, and
   `app.add_plugins(playtest_plugins());` once after the game's plugin batch
   (the game has a single `app.run()` site — the tutorial's default shape,
   no placement dilemma this time).
4. `tests/playtest.rs`:
   ```rust
   #[test]
   fn playtest_battery() {
       bevy_playtest::battery::run_and_expect_clean(
           env!("CARGO_BIN_EXE_slay_the_crypt"),
           bevy_playtest::battery::BUILTIN_BATTERY,
       );
   }
   ```

The tutorial's claim of a three-file integration held: `Cargo.toml`,
`src/main.rs`, `tests/playtest.rs` and nothing else (plus the `cargo
add`-regenerated `Cargo.lock` and the smoke scenario per tutorial step 6).
**Zero game-shape
deviations** — single `run()` site, the two-`.set()` chain passes through
`PlaytestDefaultPlugins` unchanged, no `AssetPlugin::file_path` override
(the game ships no assets), no build-script or workspace quirks. The
`cargo add` auto-feature rename is the same docs improvement opportunity
recorded in all three prior held-out reports (fourth occurrence).

## Integration log

- **Minutes spent (docs read + integration + build + smoke + this report)**:
  ~50 total. Docs + prior reports ~8, clone + code inspection ~8, integration
  edits ~10 (including the `cargo add` feature fix-up and my own fix-up
  mistake below), builds ~13 wall serial (1 m 32 s + 28 s + 11 m, partly
  overlapped with scenario authoring), smoke runs + report mining + the
  headless-audio diagnostic ~8, this report ~12.
- **Files touched in the game** (all documented entry points):
  - `Cargo.toml` (optional dep, `playtest` feature, self-dev-dependency)
  - `src/main.rs` (cfg'd helper pairs, plugin-group swap at the one
    `DefaultPlugins` site, one `playtest_plugins()` insertion)
  - `tests/playtest.rs` (new, tutorial boilerplate)
  - `playtests/smoke.json` (smoke scenario, not part of the documented
    integration — authoring is documented as step 6)
- **Files touched in bevy_playtest**: this report only
  (`docs/validation/slay-the-crypt.md`). The game is *not* vendored; nothing
  under `fixtures/` was changed.
- **Deviations (game-shape): none.** The first held-out that needed no
  documented-pattern judgment calls at all.
- **Self-inflicted fix-up obstacle (logged honestly, not a docs failure)**:
  my textual insertion of the `[dev-dependencies]` / `[features]` block left
  the auto-generated empty `[features]` header in place, so the first
  `cargo check` failed instantly with `error: duplicate key` on
  `Cargo.toml:29`. Removing the leftover header fixed it (~1 minute). A
  future tutorial tweak could forestall this by showing the replacement of
  the whole auto-generated feature entry.
- **Obstacles**:
  - None during integration: no feature/API mismatch with Bevy 0.20.1, the
    first `cargo check` after the fix-up compiled clean, and the 16 GiB
    virtual-memory ulimit held on all three gates.
  - Environment (same as prior reports): the game clone lives on `/tmp`
    (near-full), so `CARGO_TARGET_DIR` and `BEVY_PLAYTEST_REPORT` were
    pointed at the home volume (`~/.cache/claude-build-tmp/heldout-crypt-*`).

## Quality gates (verbatim results)

Under `TMPDIR=~/.cache/claude-build-tmp`, `ulimit -v 16000000` (16 GiB),
`CARGO_TARGET_DIR=~/.cache/claude-build-tmp/heldout-crypt-target`:

- `cargo check`: **pass**, 1 m 32 s wall (clean dep build of the game tree).
- `cargo check --features playtest`: **pass**, 28.2 s wall (incremental deps).
- `cargo build --features playtest`: **pass**, 10 m 59.6 s wall.
- No compile errors of any kind in the playtest wiring. Despite the game's
  `opt-level = 3` debug-deps profile and edition 2024, no retry at an
  escalated memory ceiling was needed.

## Smoke run results

Scenario `playtests/smoke.json` (explorer bot, `duration_s: 25.0` →
1500 frames at the default 60 tps), game binary run directly with
`BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` (the documented manual
single-member path), report path on the home volume. 2 seeds.

| seed | verdict | frames | run-loop wall¹ | findings (gating) |
|---|---|---|---|---|
| 42 | FAIL | 1500 | 8.44 s | 1 × `frozen_world` (gating), 1 × `frozen_world_idle` (informational), 1 × `stalled_progress_advisory` (informational) |
| 43 | FAIL | 1500 | 4.03 s | 1 × `frozen_world` (gating), 1 × `frozen_world_idle` (informational), 1 × `stalled_progress_advisory` (informational) |

¹ Run-loop wall (the simulation loop only, excluding game boot): seed 42's
boot-inclusive figure was 11.7 s and seed 43's 4.2 s. Basis kept consistent
with the wall-vs-simulated-time note below.

Both seeds produced **byte-identical verdicts, findings, and bot schedules**
(same 72 actions at the same frames, 187 inputs, 35 candidates all tried,
6 reacted): the explorer's input sequence is authored by the candidate
surface, which did not differ, and neither seed's world reaction diverged.
Both runs: `OnEnter(Title)` at frame 0, `OnEnter(Guide)` at frame 337,
`OnEnter(Calibration)`/`OnEnter(Results)`/`OnEnter(Run)` **never** fired.

Findings verbatim (identical on both seeds):

```
frozen_world world 834 | no Transform or UI change for 430 frames — soft-lock?
frozen_world_idle world 249..1298 | no Transform or UI change for 121 frames — idle with 17 untried candidate(s) — waiting for input?
stalled_progress_advisory run 0..1485 | no verifiable progress surface: 2 channels ('entity_count', ...) matched the progress configuration (mode Auto); register game state types with BOTH the reflect trait and their ECS role (components: #[derive(Reflect)] with #[reflect(Component)]; resources: #[derive(Reflect)] with #[reflect(Resource)] — plus app.register_type in both cases), or declare markers/include_paths naming the game's observable state; advisory: the scenario does not declare what progress means
```

Coverage from the reports: 3 places reached, 35 of 35 candidates tried
(6 reacted, 0 never tried); 5 hittable candidates all failed to react
(mouse candidates — the game's menus ignore clicks entirely, confirming the
key-only surface). Metrics: `worst_frame_ms 16.67` (locked 60 tps), no
crash.

### Smoke triage

**`frozen_world` (gating) — false-alarm candidate, with unusually strong
evidence.** The 430-frame silent window (frames ~404–833) sits entirely on
the Guide screen, which changes only on Left/Right/Enter/Escape
(`guide_screen.rs::turn`). During the window the bot sent only **unbound**
input: Backspace, Shift, Ctrl, Alt, E, F, R, WASD holds, and clicks at
assorted positions — none of which the guide is bound to. Immediately after
the window, bound keys produced instant page changes: `Guide` resource
changed at frame 975 (ArrowLeft pressed at 974) and frame 1176 (ArrowRight
at 1175). So the world was not soft-locked; a static instructional page was
correctly ignoring unbound input. Inspected before claiming false alarm:
`src/guide_screen.rs` (page-turn function and footer keys), the report's
action log and `Guide` change frames. Structural cause: a game with **zero
ambient animation** turns any healthy wait-for-valid-input into a
`frozen_world` whenever the explorer cycles through its unbound-key phase —
the mirror image of the chess fixture's ambient-motion camouflage. Sweep
remedy is a declared progress surface (reflect `Guide::page`,
`RunState`, `Conductor::song_time`) or a muted issue with this evidence —
not a game change.

**No true-positive candidates in smoke**: zero WARN/ERROR log lines, no
crash, no non-finite/bounds violations.

### Beat-timing finding (the one the brief warned about)

Verified directly: under the headless takeover runner the game's music sink
does not exist. With `RUST_LOG=slay_the_crypt=debug` on an 8 s diagnostic
run, the conductor logs its own condition:

```
DEBUG slay_the_crypt::conductor: no music sink: the song clock is stopped
```

`Conductor::tick` finds no `AudioSink` with `Music`, `SongClock::update` is
never called, and `Conductor::song_time()` stays frozen at 0. Frames-per-beat
therefore does not shift — it becomes **infinite** (zero beats consumed at
any frame rate). Consequences for the full evaluation:

- the smoke never left Title/Guide, so combat was never exercised; but any
  run that reaches `AppState::Run` would find beat-judging and
  encounter progression (song-time-driven audition windows) unable to
  advance. A `frozen_world` there would be a **true environmental
  positive** — the harness's headless run provides no audio device — and
  would need adjudication as a harness/game contract question (a silent
  clock source under takeover), not a gameplay bug;
- on the flip side, this game is the cleanest motivation yet for a declared
  progress surface: `SongClock::time()` and `RunState` fields would make the
  difference between "menu idling" and "combat stalled" legible to the
  oracles.

**Wall-vs-simulated-time ratio**: seed 42 ran 25 s simulated in 8.44 s of
run-loop wall (~0.34×; 11.7 s including boot ≈ 0.47×), seed 43 in 4.03 s
(~0.16×). The runner is not pinned to real time for this game; identical
frames taking different wall times is the same non-determinism-of-pace the
prior reports noted, and it matters doubly here because a real beat clock
would drift with it — one more reason the missing sink is the deciding
environment fact, not frame pacing.

Other observations, candidates for the full pass:

- **No side effects outside the game tree**: the only file the game writes
  is a CWD-relative `logs/` directory (its own logging subscriber). Unlike
  atelier-chess, no preferences/records escape to `$HOME`; no scratch-HOME
  sandboxing needed. The run writes landed inside the game clone and were
  left there.
- **Identical bot schedules across seeds** (above) mean a seed sweep will
  exercise the same input sequence unless a world reaction steers the
  explorer differently — worth remembering when interpreting "20 seeds" as
  20 independent samples for this fixture.
- The `frozen_world_idle` advisory's "idle with 17 untried candidate(s)" and
  its decay to 1 mirrors the battery's idle-note shape from prior fixtures;
  nothing new to adjudicate.

False-alarm tally: **1 confirmed false-alarm candidate** (`frozen_world`,
evidence above); **0 candidate real bugs found in smoke** (two seeds, 25 s
each — with the caveat that combat, the beat-sensitive core, was never
reached and remains the open risk).

## TODO

- [ ] Full 20-seed evaluation (default sweep seed set, full battery duration)
      via `run_sweep_and_gate`, adjudicating the per-seed `frozen_world`
      fires with the false-alarm evidence above or muting the issue with it.
- [ ] Author a scripted scenario that deliberately reaches `AppState::Run`
      (guide-skip via Escape or Enter-through-pages, then Start) so the
      beat-timed combat actually executes under the harness, and adjudicate
      what the missing music sink does to encounter progression — the
      smoke's most important open question.
- [ ] Decide the contract question the above raises: should the harness's
      headless environment provide a silent-but-advancing audio sink (or the
      game accept a manual clock source — its `Source::Manual` is
      `#[cfg(test)]`-gated today)?
- [ ] Declare a real progress surface for the sweep (`crypt-core`/game state
      registered as reflected types, or scenario `markers`/`include_paths`)
      so menu-idling is distinguishable from a true stall.
- [ ] 2 planted bugs in a scratch fork (game logic untouched in this tree).
- [ ] Decide whether a vendored fixture or a fetch-script entry is warranted,
      or whether this stays a documentation-driven external validation only.
- [ ] Doc feedback upstream in this repo (shared with the prior held-out
      items): the `cargo add` auto-generated feature name vs the tutorial's
      `playtest` feature (now four occurrences); a note that replacing the
      auto-generated `[features]` entry wholesale avoids the duplicate-key
      trap (first occurrence — mine); and a candidate how-to entry on
      audio-clock-driven games under headless takeover (no sink → frozen
      song clock → combat cannot progress), with the `RUST_LOG` diagnostic
      one-liner that reveals it.
