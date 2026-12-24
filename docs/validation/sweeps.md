# Held-out sweeps: 20 seeds × 5,000 frames per game

> **Historical evidence — v0.42.x, pre-rework.** Every result on this page was
> produced on **harness main 58a5817 (v0.42.x)**, before the later rework and
> current v0.52.x line. The current-release rerun (100/100 clean runs, zero
> gating findings) is recorded in
> [v0.52-results.md](v0.52-results.md); the tables below are not rewritten.

Consolidated evidence report for the five 20-seed clean-control sweeps that
extend the [integration + smoke campaign](README.md). Every sweep ran on
**harness main 58a5817 (v0.42.x)** against **unmodified external games**, with
a clean-variant protocol that plants zero bugs and zero scenarios — this is
the campaign's false-alarm measurement, not a bug hunt.

The raw aggregates were recorded in a transient scratch directory
(`*-sweep.json` per game, `*-clean-manifest.json` for the bench-CLI games);
they are historical provenance, not durable artifacts.

## Protocol

Common to all five: 20 seeds (1–20) × 5,000 frames per seed (83.33 s @ 60
tps), battery-derived scenario (explorer bot, all oracles, liveness timeout
15 s), default system audio path. Per-seed data-dir/config wipes wherever the
game persists state; scratch directories only, nothing written into the
games' real profiles.

| Game | Runner | State isolation | Notes |
|---|---|---|---|
| sokoban-rs | `bevy_playtest_bench --variant clean` + clean-variant manifest (`sokoban-clean-manifest.json`: zero scenarios, zero bugs) | game keeps no persistent state; harness child-HOME sandbox active | documented batch path |
| bevy-solitaire | **manual per-seed protocol** — one child per seed, `BEVY_PLAYTEST_SCENARIO` + `BEVY_PLAYTEST_SEED` | fresh empty `XDG_CONFIG_HOME` wiped per seed before each run (game writes `$XDG_CONFIG_HOME/bevy-solitaire/<name>.txt`, `src/storage.rs`) | `BROWSER=/bin/true` **plus** a PATH-first `xdg-open` no-op shim (the game spawns `xdg-open` directly, `src/links.rs`); shim confirmed by `Opening <url>` log lines with zero browser windows |
| atelier-chess | `bevy_playtest_bench --variant clean` + clean-variant manifest | game writes preferences/match records under a macOS-style `$HOME/Library/Application Support/` path — contained by the harness's native child-HOME sandbox, zero config | coverage sourced from surviving per-run reports |
| slay-the-crypt | `bevy_playtest_bench --variant clean` + clean-variant manifest | per-seed config wipe; game ships a `SongClock` whose drift checks depend on audio timing | default pipewire path kept for measurement (see below) |
| Wanderlands | **manual per-seed protocol** — documented deviation: the bench CLI runs the seed loop in one process, so it cannot honor the per-seed `WANDERLANDS_DATA_DIR` wipe this game relies on | fresh empty `WANDERLANDS_DATA_DIR` per seed, wipe logged per seed; post-run residual is 1 entry — the empty `worlds/` dir the game creates at startup | game reads wall-clock inputs (`chrono::Local::now()` day/night, `getrandom` world seeds), so same-seed re-runs are not guaranteed verdict-identical; reported as measured |

Containment and infrastructure notes:

- **Audio (slay-the-crypt)**: with the system default audio (pipewire) the
  headless run passes with **zero song-clock warnings** — no override needed.
  A null/ALSA-forced diagnostic probe distorted the virtual clock ~30× (4,519
  `song_clock_jump` warnings, up to +3,588 ms beyond a single frame); it is
  kept as diagnostic evidence only and never used as a measurement.
- **Seed independence (crypt)**: 20/20 seeds produced distinct wall times
  (two coinciding at recording precision) and identical Pass verdicts with
  identical advisory findings — sample independence is adequate for the
  clean-control claim.
- **Infra**: one infra retry (racing cargo locks on a shared target dir)
  recovered without code changes; a lost crypt session artifact was
  regenerated solely from the surviving source JSONs. No measurement depended
  on either.

## Results

| Game | Status distribution | Gating findings | Median wall s/seed (min–max) | Notable informational |
|---|---|---|---|---|
| sokoban-rs | 20/20 Pass | **0** | 15.06 (10.63–15.94) | `stalled_progress_advisory` 20/20 at frame 0 (battery Auto progress matched only `entity_count`-class channels; advisory-by-design) |
| bevy-solitaire | 20/20 Pass | **0** | ~95.25 (93.53–138.06) | all **6 game families dealt every seed** (FreeCell, Golf, Klondike, Pyramid, Spider 2/4-suit, TriPeaks — incl. resume variants) and states About / Deal / HowToPlay / Menu / Open / Play / Stats reached; `log_warn` (tonemapping+deband) 20/20 is a cosmetic config note per the game's stated intent, not a gameplay defect |
| atelier-chess | 20/20 Pass | **0** | 23.03 (22.2–23.5) | coverage stable across seeds: **17 places reached, ~68 of ~97 candidates tried** every seed (median 17 / 68 / 97; 13–15 reacted) |
| slay-the-crypt | 20/20 Pass | **0** | 13.67 (13.08–13.93) | **combat reached** (`AppState::Run`, `perform turn` turns logged); pipewire audio path headless works — SongClock advances with zero warnings; forcing null-ALSA distorts the virtual clock ~30× (diagnostic only) |
| Wanderlands | 20/20 Pass | **0** | 29.9 (28.93–31.55) | **InGame on all 20 seeds** (15–34 places reached per seed); `unconsumed_messages_blind` 20/20 (audit withheld: candidate dead-wiring channel `inventory::pointer::DropHeldStack`); missing-asset placeholder warn 6/20 |

### Per-game detail highlights

- **sokoban-rs** — the only rule anywhere in the sweep is the
  `stalled_progress_advisory`, fired identically at frame 0 in all 20 seeds
  because the battery scenario declares no progress meaning. Expected
  clean-control behavior, not a game claim.
- **bevy-solitaire** — every seed dealt all six families (plus their
  resume-after-0-moves variants); the ~45 s outlier on seed 1 is startup
  variance, not a verdict difference. The tonemapping warn cluster is the
  game's intentional `Tonemapping::None` (`src/scene.rs:67` — "Show the card
  art's colors as they are") colliding with bevy's deband-dither warning.
- **atelier-chess** — the near-flat per-seed coverage profile (17 places /
  68 tried / 97 seen in virtually every seed) is what a healthy deterministic
  explorer looks like on a turn-based game with an AI opponent.
- **slay-the-crypt** — seeds diverge in wall time but agree in verdict; the
  smoke-phase `frozen_world` worry is gone (see below). The audio finding is
  the useful one: headless runs do not need a dummy audio device for
  correctness, but see the feature-request lesson.
- **Wanderlands** — all 20 seeds reached InGame with meaningful exploration;
  the informational volume is dominated by one mechanism analyzed below.

## False-alarm rate quantification

This is the sweep campaign's key deliverable: how often does the harness cry
wolf on unmodified games?

### Gating level: 0 false alarms in 100 runs

Aggregated across the campaign — 5 games × 20 seeds = **100 clean-control
runs on unmodified games** — **zero gating false alarms**. No gating rule
fired in any seed of any game. Combined with the smoke phase, the only gating
findings ever seen on unmodified games that stood up as true positives remain
sokoban's four, adjudicated a
true-positive bug candidate (crypt's smoke `frozen_world` was also gating on
the unmodified game but is adjudicated a false alarm above).

### Informational level: where the real signal is

The gating tally undersells what the sweeps learned, because the noisy rule
fires informational-only:

- **Wanderlands `resource_world_mismatch` (rule since retired)** fired in **20/20 seeds** with
  **508,558 counted occurrences** (388 distinct finding entries; per-seed min
  86 / median 27,002 / max 59,763) across **42 distinct resource↔component
  target pairs**. All **48 distinct clusters were adjudicated: 45
  `false_alarm` + 3 `false_alarm_noise`** — zero game bugs. Everything traces
  to a **single mechanism**: chunk-mesh component entities
  (`WorldMesh<_>`, `CaveLayer`, `WaterLayer` in `src/render/flat_world.rs`,
  `all_chunks`/`draw_chunk`) are batch-spawned/despawned in bursts driven by
  the budgeted asynchronous chunk streaming (`src/world/streaming.rs`
  MakeBudget / thread pool), while the paired game-state resources
  (`PlayTime`, `Water`, `CropGrowth`, `PointedAt`, …) tick on unrelated
  schedules — the lifecycle→resource association sits at 80–99%, just under
  the confidence bar. This is a **systematic noise generator that scales with
  run length** (27–28 findings in the 1,500-frame smokes → tens of thousands
  of counted occurrences in the 5,000-frame sweeps). The harness's rules
  audit must decide the fix shape: exclusions for known-bursty component
  kinds, or demotion of the rule — a per-game suppress-list will not scale.
- **slay-the-crypt `frozen_world`** (the smoke phase's false-alarm candidate)
  did **NOT reproduce in sweep conditions**: 0 gating findings in 20 seeds.
  Recorded honestly: the smoke's failure mode — a static Guide screen
  receiving only unbound keys for 430+ frames — is **seed/bot-path-dependent,
  not systematic**. That makes it a scenario-shape caution (a game with zero
  ambient animation turns healthy wait-for-valid-input into a freeze verdict),
  not an oracle defect.
- **sokoban-rs `auto_solve` zip-ordering** remains the campaign's one
  real-bug signal. It was **not reproduced in the clean sweep** because the
  sweep's seed set (bot seeds 1–20) did not trigger `AutoSolve` — the smoke
  trigger was the frame-13 explorer click under bot seeds 42/43; it is still
  pending a human-visible reproduction, unchanged from the smoke adjudication.
- Not false alarms of the harness: the solitaire tonemapping warn
  (game-intent cosmetic), `stalled_progress_advisory` on all five games
  (declared-progress-free scenarios), Wanderlands' `unconsumed_messages_blind`
  (the audit withholds rather than accuses), and the missing-asset placeholder
  warn (game's own placeholder path).

## Environment lessons

Appended to the [campaign lessons list](README.md#cross-cutting-environment-lessons):

1. The harness **natively sandboxes child `HOME`** (at validation time: fresh
   cwd/HOME/XDG plus a read-through cwd mirror in `battery.rs`; the current
   battery runs in the caller's worktree with fresh HOME/XDG), so
   preference-writing games are contained with **zero configuration** —
   atelier-chess' `$HOME/Library/Application Support/` writes never touched
   the real profile across 20 seeds.
2. The **pipewire default works headless** for cpAL-based games (crypt's
   SongClock validated clean), but a **dummy/zero-latency audio backend knob
   is a legitimate feature request** for reproducible audio-derived timings —
   the current alternative (forcing null-ALSA) distorts virtual time ~30× and
   is unusable for measurement.
3. The **bench CLI's one-process seed loop prevents per-seed external state
   management** — any game needing a between-seeds wipe (Wanderlands' data
   dir, solitaire's config dir) must fall back to a manual per-seed protocol.
   Feature-request candidate: per-seed hooks, or a supported multi-seed
   manual runner.

## Bottom line (historical v0.42.x result)

Across **100 clean runs** on five unmodified external games the harness
produced **zero gating false alarms**; the seeded explorer bot reached
in-game play on **all five games** (six solitaire families dealt, chess
mid-game coverage, crypt combat, Wanderlands InGame everywhere). Exactly
**one real external bug candidate** exists campaign-wide — sokoban-rs'
`auto_solve` zip-ordering, found during integration smoke and still pending
human repro — and it is absent from sweep conditions only because the
sweep's seed set (bot seeds 1–20) did not trigger `AutoSolve` (the smoke
trigger was the frame-13 explorer click under bot seeds 42/43). The known systemic noise source lived entirely in
the informational channel: `resource_world_mismatch` on streaming games,
quantified above at half a million occurrences over 20 seeds — the
rules audit adjudicated it (zero catches campaign-wide, exclusions would
have been a new feature) and the rule has since been deleted.
