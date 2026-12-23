# Held-out planted-bug campaign: 2 bugs per game

> **Historical evidence — v0.42.x, pre-rework.** The measurements on this page
> used harness main 58a5817 (v0.42.x) and have not been rerun on the current
> v0.52.x line. See [current-release status](README.md#current-release-status).

Consolidated evidence report for the held-out planted-bug rounds — the
campaign's miss-rate measurement, complementing the clean-control sweeps in
[sweeps.md](sweeps.md). Bugs are planted as local uncommitted patches in a
scratch integration clone of each external game; the harness must catch them
with nothing but its built-in battery. This report covers **sokoban-rs**,
**atelier-chess**, and **Wanderlands**; the remaining two games
(bevy-solitaire, slay-the-crypt) still have their planted-bug rounds pending
(their per-game docs' TODO lists say so).

Raw data lives in `/tmp/opencode/heldout-results/`
(`sokoban-bugs.json`, `chess-bugs.json`, `wanderlands-bugs.json`, the
`*.patch` files (`sokoban-bug-*`, `chess-bug-*`, `wanderlands-bug-*`),
`bench-*.json` variants, and the `sokoban-clean-seeds-1-2.*` log evidence);
the Wanderlands bench-variant JSONs live under
`/home/mickael/claude-build-tmp/wanderlands-bugs/` instead of the
heldout-results dir.

## Method

- **2 planted bugs per game**, applied as local uncommitted patches over the
  frozen integration clone (upstream code + the playtest integration diff
  only; game logic otherwise untouched, and the clone is restored to pristine
  after measurement — checksummed).
- **Harness frozen**: bevy_playtest main 58a5817, bench CLI
  `bevy_playtest_bench`, no oracle or bot changes of any kind. Only the
  built-in battery scenario (explorer bot, built-in oracles, 15 s liveness
  timeout) and the default rule set judge each bug.
- **Bench CLI battery runs, 2 seeds per bug, 5,000 frames** per seed, versus
  the committed **20-seed clean control** from the sweep campaign as the
  no-bug baseline (verdicts scored against the pooled control).
- Expected-rule declarations and a reachability probe per bug, exactly as in
  the campaigns' planted-bug design: a caught verdict requires a gating
  finding attributable to the patch; a missed verdict gets an honest
  classification (`oracle_gap` when reach was satisfied but no oracle could
  observe the defect; `indeterminate` when reach itself could not be
  established inside the frozen harness).

## Results

### sokoban-rs

| Bug | Expected rules | Caught | By | First frame | Seeds | Classification |
|---|---|---|---|---|---|---|
| `spawn_board_skips_despawn` | panic, system_error | **CAUGHT** | panic + system_error | 1 | 2/2 | — |
| `level_solved_event_never_written` | — | missed | — | — | 0/2 | `oracle_gap` |

- **`spawn_board_skips_despawn`** (`src/systems/level.rs`): `spawn_board`
  drops the "despawn the previous `Board`" commands, so the old board's
  entity subtree leaks on every level switch; with two `Board` entities
  alive, the next FixedUpdate's `Board::single()` query panics. **Caught at
  frame 1 on both seeds** — reachable from run start, no exploration needed —
  with the identical crash: `Called \`Result::unwrap()\` on an \`Err\` value:
  MultipleEntities(Query<&Board>)` at `src/systems/render.rs:160`
  (`smooth_tile_motion`). Wall time ~0.4 s per run; zero informational noise.
- **`level_solved_event_never_written`** (`src/systems/render.rs`):
  `handle_player_movement` drops the `board.is_solved()` ⇒ `LevelSolved`
  emission, so the game keeps playing on the solved board, never advances,
  and the solution is never recorded. Both seeds **Pass**, zero gating
  findings (only the pre-existing `stalled_progress_advisory`). Classified
  **`oracle_gap`** on strong reach-equivalence evidence: the buggy runs
  complete **36 solver cycles vs 34 clean** (same solution strings), but fire
  **zero `#N Solved!` lines vs 4 in clean** seeds 1–2 — the suppressed path
  was demonstrably exercised, not merely missed. Nothing in the built-in
  battery can see it: the game registers no reflected game state, the trace
  vocabulary cannot witness level solving or the event, the post-solve world
  keeps animating, and flat `entity_count` is indistinguishable from ordinary
  play.

Oracle recall for the game: `panic` and `system_error` at **1.0 each**
(median first finding frame 1), zero false alarms; the 20-seed clean control
shows 0 gating findings.

### atelier-chess

| Bug | Expected rules | Caught | Reach | Seeds | Classification |
|---|---|---|---|---|---|
| `undo_leaves_stale_pieces` | — | missed | **never satisfiable headless** | 0/2 | `indeterminate` |
| `inverted_motion_blend_target` | frozen_world | missed | **satisfied from frame 0** | 0/2 | `oracle_gap` |

- **`undo_leaves_stale_pieces`**: the undo handler rewinds history/stack
  state but forgets to despawn the rendered pieces before respawning them,
  duplicating every piece on the board. Both seeds Pass, zero gating
  findings. Classified **`indeterminate`**: reach is **provably never
  satisfiable headless** in the frozen harness. The undo handler is gated
  client-side behind `Game::can_undo`, which requires a completed human
  move first — and the bot completes **zero chess moves in 5,000 frames**:
  a full-screen `FocusPolicy::Block` scrim swallows board interaction, the
  explorer's key repertoire has **no Escape key**, and the diagnostic probes
  recorded **roughly 265 press events (diagnostic log), only 2 clearing
  `over_ui`**. The buggy branch
  never executes and nothing in the state trace can witness it.
- **`inverted_motion_blend_target`**: the ambience motion blend eases toward
  the wrong target (0 when motion is on), so the idle camera breathing never
  engages and the rendered world settles completely still. Both seeds Pass,
  zero gating findings. Reach is **SATISFIED from frame 0** — the world's
  transforms are static under the patch from the very first frame, no
  exploration prerequisite — yet no oracle observes ambient-motion absence.
  The one candidate rule, `frozen_world`, is **structurally unreachable as
  a gate for this game**: the frozen-world heuristic requires the world to
  have gone still while the explorer keeps interacting, but the chess
  explorer **always leaves untried candidates** (~68 of ~97 tried, 17 places
  reached in every seed) and the UI churn it generates resets the stillness
  streak before any verdict could form.

### Wanderlands

| Bug | Expected rules | Caught | By | First frame | Seeds | Classification |
|---|---|---|---|---|---|---|
| `ground_collision_eaten_on_move_axis` | — | **CAUGHT** | `nodes_in_bounds` | 1114 | 2/2 | — |
| `inventory_add_forgets_stack_count` | — | missed | — | — | 0/2 | `exploration_gap` |

- **`ground_collision_eaten_on_move_axis`** (`src/player/movement.rs`): a
  copy-paste regression drops the `a != 1` conjunct in `move_along`'s
  vertical-overlap guard, so the player body tunnels through terrain and
  bedrock into the void. **Caught at frame 1114 on both seeds** — both runs
  Fail on a gating `nodes_in_bounds` finding, against a clean gating rate
  of 0 — the bounds oracle catching exactly the through-the-floor
  teleportation the patch produces.
- **`inventory_add_forgets_stack_count`** (`src/inventory/mod.rs`): the
  stack-merge arm sets `moved = STACK_LIMIT` uncapped instead of
  `left.min(STACK_LIMIT)`, so the first pickup drives the item count
  negative and subtract-with-overflow panics. The panic is **real** —
  verified out-of-band via **29 failing in-tree
  `cargo test --lib inventory::` unit tests** — but the in-run path was
  **never reached**: both seeds Pass with zero gating findings. Classified
  **`exploration_gap`**: the defect is reachable only through pickup
  interactions the frozen bot never performs.
  - **Honesty note (retracted reach):** a reach candidate
    (`resource_changed_times: Inventory >= 1`, satisfied at frames 186/220)
    was authored and then **retracted** — the diagnostics showed the 34
    `Inventory` changes match hotbar selections, not pickups. It was
    replaced with an honest `unmeasurable` rather than a false reach
    claim.
  - **Headless boundary:** with the frozen click-only bot, all
    drop/pickup/inventory/hunger-from-breaking paths are unreachable
    headlessly (break progress resets on button release, and the key
    repertoire has no KeyQ) — a coverage boundary for any future
    item-economy bug on this game.

## Findings

1. **Panic/`system_error` carries nearly all the fail-power on un-reflected
   external games.** On sokoban-rs — a game that registers no reflected game
   state — the crash family caught its bug at 100% and is the **only oracle
   family with fail-power**: every non-crashing behavioral bug in such a game
   is blind to the built-in battery unless the game registers Reflect state
   or the scenario declares markers/checks. Panic and `system_error` co-fire
   100% of the time on these catches — a merge candidate for the rules
   audit.
2. **Reachability is the binding constraint, ahead of oracle quality.** The
   menu-locked chess game yields exploration-bound misses no matter how good
   the oracles are. The chess reachability diagnosis is itself a major
   validation datapoint for the harness: the explorer cannot produce a
   completed human chess move — a **drag-input limitation** (press/release
   never registers as a move through the full-screen `FocusPolicy::Block`
   scrim), **no Escape key in the key repertoire**, and the scrim's
   `over_ui=true` swallowing of roughly 265 press events (diagnostic log),
   only 2 of them clearing `over_ui`. Until drag interaction
   works on scrimmed UIs, any bug gated behind a first human move is
   unverifiable here, and this should be classified `indeterminate`, not
   charged against oracle recall. Wanderlands extends the same insight from
   the other direction: the frozen click-only bot vocabulary (single-frame
   clicks, one-shot keypresses) **cannot break blocks** — break progress
   resets on button release, and there is no KeyQ — so the inventory
   pickup path was never reachable. On interaction-intensive games, the
   bot's input vocabulary bounds external-game recall **below** oracle
   quality, which is why the Wanderlands inventory bug is classified
   `exploration_gap` rather than charged to oracle recall.
3. **`frozen_world` gating is structurally unreachable on exploration-rich
   games.** The rule's stillness-streak requirement cannot coexist with a
   busy explorer: untried > 0 keeps the bot probing, and the resulting UI
   churn resets the streak. On atelier-chess this held even for a defect
   (ambient motion fully absent from frame 0) that the rule nominally
   targets — an oracle-gap of the harness's own heuristic design, worth a
   rules-audit decision (a settled-world mode for games where the explorer
   idles, or explicit acknowledgment that the rule only gates on quiescent
   stretches).
4. **Campaign tally after three games: 2 caught, 5 missed.** Caught: the
   sokoban despawn leak (frame 1) and the Wanderlands collision tunneling
   (frame 1114) — both panic-family or bounds, confirming finding 1.
   Missed: 1 `oracle_gap` (sokoban), 1 `oracle_gap` (chess), 1
   `exploration_gap` (Wanderlands), and 2 `indeterminate` (chess,
   reach-impossible).

## Caveats

- **2 seeds per bug, not more**: the bench CLI's `--seeds` takes a count and
  derives seeds 1..=N, so seeds 42/43 from the campaign's earlier probes are
  not addressable via the CLI. Seeds 1 and 2 were used — the same seeds
  covered by the committed 20-seed clean control, and the clean seeds-1/2
  stderr shows the same deterministic early-solve pattern reported for the
  earlier probes, so the sokoban reach evidence carries over. The deviation
  is recorded rather than hand-rolling a manual battery loop.
- **Verdicts are scored against the pooled 20-seed clean control**, not a
  per-bug control arm: a "Pass" under a patch is a miss only relative to
  that baseline, and informational-rule firing (e.g. chess'
  `stalled_progress_advisory`, 24 findings across clean + both patched
  variants) is treated as pre-existing, matching the control.
- **Three of five games measured so far**: sokoban-rs, atelier-chess, and
  Wanderlands have completed planted-bug rounds; bevy-solitaire and
  slay-the-crypt are still pending, so the campaign tally above is not yet
  final.
- Sokoban's `level_solved_event_never_written` classification rests on
  runtime stderr-log equivalence (solver-cycle counts and `#N Solved!`
  lines) because the state trace cannot witness the buggy path at all —
  evidence outside the harness's own vocabulary, though corroborated on both
  seeds and against the clean logs.
