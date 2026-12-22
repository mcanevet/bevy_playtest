# Exploration targets: how "explores better" is measured

The bot's exploration is judged against **committed, falsifiable
targets** on the fixture games, never against the bot's own claims. A
change to the bot only counts as an improvement if it moves these
numbers. (The input-surface discovery feature was removed partly
because it never had such a yardstick.)

## How a target is decided

- Every playtest report carries a **state trace**
  (`report.state_trace`, see `src/discovery/state_trace.rs`), recorded
  independently of the bot:
  - the **state schedules that ran** — every `OnEnter(..)`,
    `OnExit(..)` and `OnTransition { .. }` the game registered gets a
    recorder system, logged by its `Debug` label (e.g.
    `OnEnter(SettingsSound)`), plus the ones that **never ran**;
  - the **game resources that changed**, from change ticks — no
    `Reflect` needed, so it works for plain `#[derive(Resource)]`
    types. It says *when* a resource was written, never its value.
- Each fixture has a targets file, `eval/targets/<fixture>.json`. A
  target's `check` is one of: `entered` (all listed schedules ran),
  `entered_times`, `resource_changed_any`, `resource_changed_times`,
  `all` (a conjunction of nested checks), `ordered` (nested checks with
  witness frames that must be non-decreasing), or `unmeasurable` with
  the reason it cannot be decided generically today. Witness frames are
  collected for repeated checks and nested `all`/`ordered` composites
  too, so a later occurrence — such as re-entering `Game` after changing
  a setting — counts. Resource change history keeps the first 64 change
  frames per resource; checks needing a change beyond that window use
  `last_frame` as the honest witness/upper bound. A nested `unmeasurable`
  check makes the enclosing ordered check unmeasurable. Unmeasurable targets
  stay in the file so the gap stays visible.
- `bevy_playtest_eval` (built from `bevy_playtest_tooling`) runs the fixture's battery once per seed with a
  fixed frame budget and reports, per target, how many seeds reached it
  and the median frame of first reach.

## Protocol

- **Evaluation:** 5,000 frames (~83 s of game time at 60 tps) × 20
  seeds per fixture, run on demand with the `Exploration evaluation`
  workflow (Actions → Run workflow; the dispatch input defaults to 20)
  before claiming an improvement. 20 seeds because 5-seed medians moved
  ±50% on luck. PRs that touch the harness, targets or dependencies get
  a quick run automatically (2 seeds × 5,000 frames): its median frames
  compare with the baseline, its hit counts out of 2 do not (use the
  full run for the hit-count criterion). It is never a required check and
  has no schedule; because results can also drift with the environment (see
  "Determinism"), compare against a freshly measured baseline when it
  matters.
- **Hit:** a target counts as reached when ≥ 80% of seeds reach it
  (4 of 5 in the old 5-seed baseline; 16 of 20 in the current one).
- **Locally:** build the fixtures with `--features playtest`, then
  `cargo run -p bevy_playtest_tooling --bin bevy_playtest_eval -- --targets eval/targets/<fixture>.json
  --binary target/debug/fixture_<fixture> [--seeds N] [--frames N]`.

## Baseline (explorer v2 default bot)

Measured by the `Exploration evaluation` workflow on GitHub runners
(run 50249721023, commit `7d10a75`: after #256 made explorer v2 the
default and deleted the old chaos/explore bot; 5,000 frames × 20 seeds,
all runs completed); results in `eval/baseline/*.json` (raw traces
omitted). Compare explorer runs against it on the same kind of machine:
see "Determinism" below.

| Fixture | Target | Hits | Median frame |
|---|---|---|---|
| game_menu | G1 both settings sub-menus | 20/20 | 2,745 |
| | G2 change a setting | 20/20 | 2,695 |
| | G3 start the game | 20/20 | 80 |
| | G4 every screen in one run | 20/20 | 2,745 |
| mines | M1 start a game | 20/20 | 33 |
| | M2 reveal ~10 tiles | 20/20 | 2,405 |
| | M3 reveal a tile | 20/20 | 50 |
| | M4 back to the menu after playing | 20/20 | 1,924 |
| | M5 start three games | 20/20 | 2,473 |
| thetawave | T0 main menu (passive) | 20/20 | 7 |
| | T1 character selection | 20/20 | 17 |
| | T2 in game (stretch) | 20/20 | 87 |
| | T3 Victory (expected never) | 0/20 | — |
| loading_screen | L1 load levels (passive) | 20/20 | 129 |
| alien_cake_addict | A2 game over (passive) | 20/20 | 901 |
| | A3 restart with Space | 20/20 | 2,296 |
| breakout | B1 score (passive) | 20/20 | 112 |
| demon_stack | D1 world keeps evolving | 20/20 | 4,999 |

Previous baseline (old chaos bot, explore off; run 44776521936, commit
`85ed12e`, 5 seeds) for comparison: game_menu G1 3/5, G2 4/5, G3 5/5,
G4 3/5; mines M1 5/5, M2 3/5, M3 5/5, M4 4/5, M5 0/5; thetawave T1 5/5,
T2 5/5; all hit counts unchanged. Explorer v2 lost no target; A3
(restart after game over) is reached on every seed but later (2,296 vs
920 — the bot no longer mashes Space as fast as random input did), and
L1's median frame moved 114 -> 129 (software-renderer loading speed).

Several targets are reachable without input (a timer, the ball, or the
source scan already aiming the bot); there is no current passive/random
control, so they are regression checks, not exploration goals. Before the cursor fix the random bot never
left thetawave's main menu; it now reaches the game on every seed, so T1
and T2 move to the speed criterion.

## Success criteria for the explorer (phase 1)

The explorer v2 bot (`bot.type: "explorer"`) is now the default of the
built-in battery the evaluation workflow runs.

Two measures per target, both compared against the committed baseline
(same seeds and budget):

- **Reach:** G1–G4 (game_menu), M1–M4 (mines) and T1 (thetawave)
  reached on ≥ 16/20 seeds (the baseline's ≥ 4/5 threshold). Every
  target the old baseline missed must be reached more often than in it
  (M5 and T2 are tracked but not required); no target may be reached
  less often, passive ones included.
- **Speed:** on every target the old baseline already reaches on ≥ 4/5
  seeds (G2, G3, M1, M3, M4, T1, T2), the median frame of first reach must be at
  most **half** the old baseline's (the new baseline measures what the
  default bot does today). Random input already clears much of a
  simple menu given enough frames, so reach alone is too low a bar;
  frames not spent wandering menus are frames spent deeper in the game.
- **Honesty**, on every fixture: nothing reported as reached that the
  state trace does not confirm; the report's coverage block states
  candidates seen/tried/reacted/never-tried (including never-tried
  inputs) and places reached states the visited milestone screens.
- **Cost:** the per-PR smoke adds ≤ 5 minutes to CI.

T2 (thetawave in-game) and K4 (chord/debounce plants) are stretch
goals.

## Determinism

The same evaluation run locally and on GitHub runners matched exactly on
7 of 9 fixtures. The two exceptions show the two ways a run can depend
on more than its seed:

- **OS-seeded randomness** (mines): the minefield is shuffled with
  `rand::rng()`, seeded from the operating system, so every process
  gets a different board, so mines targets M2 and M4 varied from run to
  run in this baseline. On Linux the battery can make this repeatable
  per seed when the opt-in preloaded `getrandom()` shim is enabled (off
  by default; see the README), so later baselines can avoid this noise.
  (alien_cake_addict only seeds its RNG when `GITHUB_ACTIONS=true`;
  its targets are passive, so it matched anyway.)
- **Background loading** (loading_screen): a level is ready once its
  assets and GPU pipelines finish loading, which takes wall-clock time.
  On CI's software renderer that spans more frames (median 144 vs 91
  locally), so frame-based timings shift with machine speed.

Both had to be addressed before replay-based exploration could work.
The first is done for Linux when the opt-in `getrandom()` shim is
enabled; the second is the settle step that does not advance frames
while assets or pipelines are still loading.

## Caveats

- Names come from Bevy's `debug` feature, which is off by default;
  `bevy_playtest` enables it for test builds (`bevy_ecs/debug`), so
  release builds are unaffected.
- Only states with at least one enter/exit system have a schedule;
  other states are invisible to the trace (opt-in state tracking is a
  later step).
- A resource written every frame (timers) changes every frame; targets
  only use resources that are written on events.
