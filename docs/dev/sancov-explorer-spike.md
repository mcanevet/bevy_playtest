# Spike: sanitizer/LLVM edge coverage as explorer novelty (Phase 4)

Status: **research spike, no code changes.** Worker item for exploration
backlog Phase 4.

**Recommendation: NO-GO for using edge coverage as an online explorer
novelty signal.** The existing observable-state novelty is not the
demonstrated bottleneck on real games, stable Rust does not expose a
practical in-process edge callback without hacks, the cost/CI/determinism
burden is disproportionate, and the only clear use case (post-hoc proof that
a code path ran) is a diagnostic/oracle concern rather than an exploration
reward. Revisit only if a concrete state-cell collision is measured and a
zero-required-CI-cost offline coverage path is acceptable (see
"Conditions for revisiting").

## What the explorer uses today

The explorer already has several orthogonal novelty/feedback signals, all
computed in-process with no instrumentation:

- **Reaction detector** (`src/input/reaction.rs`): per-frame fingerprint over
  eight parts — state schedules, screen identity, content digest, spawns/
  despawns, UI surface, cameras, look (rotation/scale/visibility/text), and
  gamepad state. A change counts as a reaction only when that part is not
  already self-changing (autonomous timers/animation are learned as a
  baseline), and records are attributed to action windows.
- **Place archive** (`src/input/archive.rs`): place key = state-config hash +
  `ActionSurface::screen` + content digest quantized to a 32-unit grid + the
  non-engine resources written in the post-action observation window. The
  resource-change component captures plain `#[derive(Resource)]` writes that
  are invisible to the reflected digest, and autonomously changing resources
  are filtered out. Unvisited archived places form the replay frontier
  (`src/driver/episodes.rs`) when live exploration stalls.
- **Default scheduler** (`src/input/scheduler.rs`): evidence-tiered first pass
  per screen, one bounded search for non-reacting candidates, revisits and
  chords for reacted keys, pad promotion, cold demotion, and idle refill
  rotation.
- **Opt-in learned policy** (`src/input/learned.rs`, `bot.policy = "learned"`):
  tabular UCB/Q over `(policy place key, candidate key)` with deterministic
  fixed-point decayed-visit reward. Its policy state key is the archive key
  minus the action-scoped resource set.

In other words, the explorer already reacts to much more than "visual
change": state transitions, resources without `Reflect`, entity counts, UI
elements, cameras, and look all feed novelty. Edge coverage would only add
"some new basic block executed", including paths that deliberately produce
no observable state change.

## Evidence from the validation campaign: where the explorer actually gets stuck

The held-out validation reports and planted-bug campaign are the honest
evidence on what limits reach and bug discovery:

- **Planted bugs** (`docs/validation/planted-bugs.md`): the per-game tables
  for the three measured games list 2 caught and 4 missed (2 planted bugs per
  game). The misses split into:
  - **`oracle_gap`** — reach happened, no oracle could observe the defect
    (`sokoban-rs::level_solved_event_never_written`,
    `atelier-chess::inverted_motion_blend_target`). The buggy path was
    exercised in the sokoban case (36 solver cycles vs 34 clean) yet produced
    no observable state/event the battery can judge.
  - **`indeterminate` / `exploration_gap` due to input limitations** —
    `atelier-chess::undo_leaves_stale_pieces` requires a completed human move
    through a full-screen `FocusPolicy::Block` scrim with drag semantics the
    bot does not land, and the key repertoire lacks Escape;
    `Wanderlands::inventory_add_forgets_stack_count` requires breaking blocks
    (hold semantics / KeyQ) that the click-only vocabulary cannot express.
- **Held-out sweeps** (`docs/validation/sweeps.md`): 100 clean runs, 0 gating
  false alarms, and the bot reached in-game play on all five games. Coverage
  profiles show untried candidates, but the character of the untried pool is
  revealing: `atelier-chess` ~68/97 tried, `bevy-solitaire` >100 untried mostly
  drag candidates, `slay-the-crypt` smoke 35/35 tried with 3 places. In the
  slay-the-crypt smoke the bot spent ~430 frames on a static Guide screen
  pressing unbound keys (`docs/validation/slay-the-crypt.md`), but the
  20-seed sweep reached combat on every seed; the baseline targets are already
  20/20 on that game (`docs/explanation/exploration-targets.md`).
- **Targets** (`docs/explanation/exploration-targets.md`): the committed
  baseline reaches every non-stretch target at 20/20 except thetawave's
  expected-never Victory. There is no open target regression where a stuck
  explorer is attributed to state-cell collisions.

What edge coverage would *not* change:

1. It does not add input vocabulary or gesture support (drags through scrims,
   held keys, Escape, text input edge cases). Those are the binding
   constraints in the missed planted bugs.
2. It does not observe defects whose only symptom is a suppressed event or
   absent ambient motion. Coverage can tell that a handler executed, but the
   oracle gap remains — and on the sokoban bug the path was already reached.
3. The concrete blind spot it could address is narrow: two materially
   different internal code paths that leave exactly the same
   states/screen/digest/resource-change set. No measured fixture or held-out
   game is demonstrated to be stuck in that class. Even then, rewarding an
   action that executes new code but changes nothing observable mostly burns
   frames unless the code path gates later observable progress.

A better-fit use of coverage is *offline/forensic* — post-run proof that a
handler did or did not execute (e.g. supporting an `exploration_gap` vs
`oracle_gap` classification) — not an online selection reward.

## Technical feasibility on stable Rust and Bevy games

Probed locally with the pinned toolchain (`rustc 1.100.1`):

- **Stable Rust has only `-C instrument-coverage`.** SanitizerCoverage
  callbacks/flags (`-Z sanitizer-coverage-*`, trace-pc-guard, inline
  8-bit counters, custom callbacks) are nightly-only (`-Z` is rejected on the
  pinned stable compiler). There is no stable compiler flag for callback-based
  edge instrumentation.
- **`-C instrument-coverage` is LLVM source-based coverage**, not a queryable
  edge callback. An instrumented binary carries `__llvm_prf_cnts`,
  `__llvm_prf_data`, `__llvm_prf_names`, `__llvm_covfun`, `__llvm_covmap`, and
  runtime symbols such as `__llvm_profile_get_num_counters` /
  `__llvm_profile_write_file`. In the probe binary these symbols were all
  **local** (`nm` lowercase `t`/`d`/`b`); `nm -D` exported none. There is no
  linkable documented C API for a Rust harness to read or reset counters from
  inside the process.
- **In-process novelty reading would be a hack.** It would require parsing
  the executable's ELF sections/symbol tables and the process memory map
  (`/proc/self/maps` on Linux only) to locate the mapped counter section and
  match counter indices to coverage-map records. That is platform-specific,
  brittle against linker/layout changes, and still needs build/system tooling
  (`llvm-profdata`/`llvm-cov`) for symbol mapping. CI setup installs only
  `clippy,rustfmt` with `--profile minimal` (`.github/actions/setup/action.yml`);
  `llvm-tools` is not present.
- **The flag is compile-time and global per rustc invocation.** The harness
  cannot instrument an already-built consumer game binary. Setting
  `RUSTFLAGS=-C instrument-coverage` in Cargo applies to the entire
  dependency graph (Bevy, wgpu, harness, tooling) and invalidates the cached
  build; `cargo rustc -- -C instrument-coverage` only covers the selected root
  target and misses workspace game-logic crates such as `slay-the-crypt`'s
  `crypt-core`. Selective per-crate instrumentation is not available on
  stable via normal Cargo config.
- **Process and episode lifecycle work against online feedback.** Takeover
  runs the game as a child process, and source-based coverage writes a
  `.profraw` at process exit (or via runtime file API), not per frame.
  Explorer place/replay episodes in `run_scenario_with_archive` reuse one
  process with a fresh `App`; counters are cumulative and there is no stable
  reset API. Per-action/per-frame deltas would require continuous in-process
  counter access (the ELF hack above) plus a baseline/filter mechanism to
  separate game code from harness code.
- **cdylib/binaries:** instrumentation works at the LLVM level for binaries
  and shared objects, but Bevy games here are binaries invoked per battery
  seed. A cdylib consumer would need the same RUSTFLAGS during its build and
  profile-runtime merging across modules; it does not make in-process querying
  any easier. The harness dependency cannot retroactively instrument a game
  crate.

## Cost, determinism, CI and maintenance

- **Runtime overhead** (microbenchmark, not a Bevy frame estimate): a tiny
  `rustc -O` branchy loop (10M iterations, one function with a branch) had
  median wall 0.0109 s uninstrumented vs 0.1052 s with
  `-C instrument-coverage` — **~9.6× overhead** on hot branchy code (5 runs;
  first plain run excluded from median as startup noise). That is a
  worst-case tight loop, but per-basic-block counter increments plus profile
  bookkeeping are real; any online coverage inside a fixed-frame-budget run
  slows the game loop and increases the 20-seed evaluation/CI wall time. We
  did not rebuild Bevy fixtures to measure real-game overhead: the global
  flag forces a full cold rebuild of the entire dependency graph, which is
  itself the CI problem.
- **Binary/profile size:** the probe binary grew 4,492,504 → 4,674,032 bytes
  (+4.0%, +181,528 B). The `.profraw` was 408 bytes for that tiny program;
  real game profiles are much larger and include all instrumented crates.
- **Compile cost/CI:** instrumenting fixtures or a consumer build with global
  RUSTFLAGS means recompiling every dependency and cache invalidation. CI's
  standing directive is that required CI stays as fast as possible with a
  **≤0 added minutes** target (`docs/dev/public-api-narrowing-plan.md`), and
  the explorer phase's cost criterion is that the per-PR smoke adds **≤5
  minutes** (`docs/explanation/exploration-targets.md`). Instrumenting all
  fixtures violates both. Making coverage opt-in avoids required-CI cost but
  means it is unverified in required CI, against the project's
  planted-fault/test doctrine (`docs/explanation/how-the-harness-proves-itself.md`)
  and target-driven evaluation protocol.
- **Determinism:** raw `.profraw` bytes differed across identical runs because
  the pc-table embeds ASLR-relocated addresses; normalizing via profile tools
  could make counters comparable, but counters still mix all instrumented
  crates. With global instrumentation the harness's own scheduler/action code
  is instrumented too: choosing a different action because of new coverage
  executes new harness branches, which mint new coverage — a self-referential
  feedback loop. Bevy parallel systems/rendering and thread scheduling can
  also vary execution counts. Either way the feature needs filtering to game
  code and a deterministic baseline/reset model, none of which exists today.
  Coverage-driven choices would amplify tiny nondeterminism and risk moving the
  committed exploration baseline/targets.
- **Maintenance burden:** nightly toolchain or `RUSTC_BOOTSTRAP` for
  callbacks, or ELF/memory-map hacks for stable source-based coverage; profile
  runtime/merge tooling; per-crate filtering; consumer build documentation;
  cross-platform behavior; and ongoing baseline re-validation. This is a large
  surface for an unproven exploration gain, on a project whose dependency and
  CI discipline is deliberately narrow (`Cargo.toml`, `docs/dev/`).

## Decision and rationale

**NO-GO** for sancov/LLVM edge coverage as explorer novelty in this phase.

Reasons, strongest first:

1. **No demonstrated problem it solves.** Measured stuckness/misses are input
   vocabulary (drag/hold/Escape) and oracle observability, not collisions
   between state cells. The committed exploration targets are already at
   20/20 baseline; the reward would be spent on an unmeasured hypothesis.
2. **No practical in-process signal on stable Rust.** Stable exposes only
   global compile-time source-based coverage with local runtime symbols;
   callbacks need nightly, and reading counters online would be an
   ELF/platform hack with unresolved reset and filtering semantics.
3. **Cost and CI conflict.** Any required-CI use instruments the whole Bevy
   graph, adds compile/run overhead and violates the ≤0-added-CI-minutes and
   ≤5-minute-smoke directives. Opt-in-only leaves the feature untested and
   unvalidated under the project's own evidence rules.
4. **Determinism/self-feedback risk.** Instrumenting harness and engine code
   alongside game code creates noisy, self-referential novelty unless
   extensive filtering and counter lifecycle work is built first.

## Conditions for revisiting

Reopen this decision only if all of these become true:

- A fixture or held-out game exhibits a **measured state-cell collision**:
  the explorer stops reaching a target because two internally distinct paths
  share the same archive/reaction fingerprint and the bot chooses wrong, with
  evidence that the alternate path is reachable by the existing input
  vocabulary.
- Coverage is used **offline** first (post-run `.profraw` from a single
  opt-in instrumented build, analyzed by tooling) and demonstrably improves
  reach or classification on committed targets with reproducible,
  deterministic results.
- A CI path exists with **zero added required-CI minutes** (for example a
  non-gating/manual tooling job, or instrumentation confined to a single
  library crate with a cheap, tested build path), or the project accepts a
  nightly/coverage-specific job explicitly.

If revisited with offline validation showing a gain, the minimal prototype
would be: (1) build one fixture/game with a documented, opt-in
`-C instrument-coverage` profile and a pinned `llvm-tools` install in an
isolated job only; (2) collect post-run `.profraw` and map counters to game
functions via `llvm-cov export`; (3) compute a per-run coverage signature and
compare exploration targets/median frames against the committed baseline; only
if the offline experiment moves targets would online integration (counter
deltas, game-only filtering, per-episode reset, determinism review) be
considered.

## Probe details and cleanup

Local probe artifacts were created under `~/.cache/claude-build-tmp/sancov-probe`
(a tiny `t.rs`, instrumented/plain binaries, two `.profraw` files) using the
pinned `rustc 1.100.1`; no repository build, no fixture build, no test suite
was run, and no `src/` or `tests/` file was touched. The probe was a direct
`rustc -O` compile of a single file outside the repository.
