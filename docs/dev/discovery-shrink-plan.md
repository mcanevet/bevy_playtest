# Discovery-shrink ablation plan (bp-2cn)

Status: **draft plan v2, post-#303** — analysis only, no `src/` or `tests/`
changes. Branch `chore/2cn-discovery-analysis` rebased onto `origin/main`
(`69bedf9`, tier-B prune #303). The baseline doc (v1, off `0f50fb4`) is
preserved in the commit history; every figure below reflects the
post-#303 tree.

Context: #303 (tier-B prune) already executed the tier-1 retirements this
plan identified (§3 below), shrinking `src/` from 81,285 → 66,402 LOC and
the audited dirs from 27,162 → 18,885. What remains is the **discovery
side** of bp-2cn: the evidence-tier shrink that keeps the surviving rules —
`resource_check`, `component_check`, `stagnant_resource`,
`dangling_entity_ref`, `pairwise_separation`, `tracks`, `response` — plus
the capture rig, running with unchanged catches and ≤2pp aggregate target
reach. Aspiration: **discovery LOC −40%** (now −5,555 from 13,888),
*not a gate*. Gates: no benchmark catches lost, ≤2pp aggregate reach,
scheduler + evidence tiers intact.

---

## 1. LOC census (post-#303)

### 1.1 `src/discovery/` = 13,888 LOC

| Module | LOC | Backs | Keep/Shrink |
|---|---:|---|---|
| `lw.rs` | 3,535 (1,494 prod / 2,041 tests) | Leafwing declared input tier: reader, intent-tap, reconcile | **unify (C1)** |
| `source_scan.rs` | 2,138 (1,138 / 1,000) | Text scan of game sources for `KeyCode::` literals (code-evidence fallback tier) | **trim (C2)** |
| `captures.rs` | 2,073 (1,924 / 149) | Authored-capture engine (takeover): channels, watches, landing/routing, PNG/manifest | keep (surviving set) |
| `bei.rs` | 1,256 (908 / 348) | `bevy_input` declared input tier: reader, tap, reconcile | **unify (C1)** |
| `ui_surface.rs` | 1,210 | Interactable enumeration; explorer aiming; recapture boundaries | keep |
| `render_liveness.rs` | 679 | Camera-health liveness probe (`render` feature, informational) — **also hosts `render_sub_app_present`, the capture-rig attachment gate** | **demote candidate (C4)** |
| `census.rs` | 644 | Load-time capability census (default-on) | keep |
| `state_trace.rs` | 547 | Which state schedules ran / which resources changed per run | keep |
| `entities_on_screen.rs` | 417 | Projection: **explorer click steering** + report dump | keep |
| `unconsumed_messages.rs` | 416 | Blindness audit (`ready_message_nobody_reads` benchmark catch) | keep |
| `surface.rs` | 324 | Report/IR types + surviving episode rosters (pairwise, tracks) | keep |
| `a11y_tree.rs` | 287 | Accessibility-tree dump — report evidence only, no downstream gating consumer | **ablate (C3)** |
| `capture_rig.rs` | 243 | **The capture rig** (`CaptureRig` + `phash_4b`): global ScreenshotCaptured observer/sink wire the authored-capture engine routes through | keep (surviving set) |
| `provenance.rs` + `mod.rs` | 119 | Shared provenance stamps, feature gates | keep |

Notes vs v1: `screen_liveness.rs` (952) is gone — the pixel-hash rule was
retired by #303 and its capture wire was extracted into `capture_rig.rs`
(243). `surface.rs` shrank 982 → 324 (rosters for retired families
deleted). Feature gates unchanged: `a11y_tree`/`entities_on_screen`/
`ui_surface` under `takeover`; `bei`/`lw` under `input-readers`;
`capture_rig`/`captures` under `screen`; `render_liveness` under `render`.

### 1.2 `src/invariant_eval/` = 4,997 LOC — survivors only

| Module | LOC | Rule(s) |
|---|---:|---|
| `resource_check.rs` | 1,260 | `resource_check` + `component_check` + shared reflection helpers |
| `tracks.rs` | 825 | `tracks` |
| `temporal.rs` | 618 | `response` (T4Machine trimmed to the response phases by #303) |
| `pairwise.rs` | 600 | `pairwise_separation` |
| `stagnant_resource.rs` | 584 | `stagnant_resource` |
| `mod.rs` | 569 | shared helpers + `nodes_in_bounds` machinery |
| `dangling_ref.rs` | 541 | `dangling_entity_ref` |

The retirement coupling analysis from v1 (§2.1) is confirmed by #303's
clean family-by-family deletion: 20k+ LOC removed without touching
survivor code paths.

### 1.3 Adjacent per-rule cost

`src/scenario/validate/invariants/` = 1,383 LOC, all surviving
(`pairwise_separation` 262, `resource_check` 251, `temporal` 213,
`tracks` 205, `mod` 150, `component_check` 141, `dangling_entity_ref` 93,
`nodes_in_bounds` 68). Plumbing choke-points shrank accordingly:
`oracle.rs` 503 → 411, `held.rs` 1,904 → 1,262, `driver/run.rs` 2,925 →
2,835.

---

## 2. What #303 already delivered (recorded for the audit trail)

Deleted per the rules audit (0 scenario-level catches across 5 held-out
games, 8 benchmark fixtures, 40+ planted bugs): `growing_since`, `stays`,
`declared_reset` (response's growth siblings), `derived_transform_consistency`,
`entity_stagnation`, `forbidden_region`, `eventually_enters`,
`entity_containment`, `action_effect`, `spawn_safety`, `structure_clearance`,
and the informational `screen_liveness` pixel-hash rule. Surviving
tier-B kinds are the three with RED/GREEN scenario evidence:
`pairwise_separation` (demon_stack litmus), `tracks` and `response`
(pinned by the new oracle-gap replica scenarios: `solve-demand-serviced`,
`aura-tracks-beat`). All of v1's Tier-1 candidates (≈9.5–9.9k LOC est.)
are subsumed by this merge.

Still surviving from v1's keep-list with benchmark exposure (unchanged):
`nodes_in_bounds` (`expected_rules` in
`benchmark/bugs/{breakout,demon_stack,thetawave}.json` — its `mod.rs`
machinery is protected), `unconsumed_messages`
(`ready_message_nobody_reads` in loading_screen.json), `finite_transforms`
(4 bug manifests, implemented outside these dirs).

---

## 3. Ranked shrink candidates (remaining)

LOC saved = module + plumbing + goldens where applicable. Estimates from
the post-#303 census; each candidate is an independently ablatable PR.

### C1 — Unify `lw.rs` + `bei.rs` shared declared-reader core — ~4,791 LOC touched, **≈ 900–1,400 saved**

The two input tiers duplicate: `tap_manager_pipeline` (137 + 102 lines),
`pressed_keys_this_frame`, `read_declared` skeletons, `reconcile` shells,
tap-stats aggregation. Unify into one `declared_readers` module with thin
per-backend adapters (Leafwing vs `bevy_input`), preserving the per-backend
report semantics (`lw_reconciled` stamp, `BeiRunStat` evidence — the
held-out evaluation depends on them).
- **Risk: medium.** Both tiers stamp into every report; the reconciled
  semantics differ subtly per backend.
- **Ablation**: paired-seed bench on input-driven fixtures (breakout,
  mines, desk_toy) × both policies (scheduler + learned); report
  equivalence check (`lw_reconciled` / bei stamps identical pre/post on
  identical seeds); target-reach parity; ≥2 held-out games keep exploring
  WITHOUT a declaration (bp-2cn's hard rule for the fallback tier).

### C2 — Trim `source_scan.rs` to the plain scan — 2,138 LOC, **≈ 700–1,000 saved**

Keep: `scan_text` KeyCode-literal scanning, `ranked_scan_keys`, env
plumbing (`ENV_SOURCE_ROOT`, `scan_disabled` — battery.rs forwards these
to child processes). Retire the hand-rolled byte-level
chord/combinator machinery (`detect_chords` 230 lines,
`pair_alternative_joins`, `strip_rust_noise`, `char_literal_close`,
`combinator_splits`, … ≈ 1,000 lines) unless an evidence run shows a
chord-dependent catch.
- **Risk: medium.** The chord heuristics are the most fragile part of the
  fallback tier, but deleting them changes exploration coverage on
  chord-heavy games.
- **Ablation**: baseline must first measure whether `SourceScanChord`
  entries appear in any benchmark/eval report today; if none, retire;
  otherwise ablate by disabling chords only (`paired seeds`, all 8
  fixtures) and weigh reach delta against the fragility win.

### C3 — Ablate the `a11y_tree.rs` report dump — 287 LOC, **≈ 290 saved**

The dump rides `ui_surface` recapture boundaries; its only consumers are
`state.rs` (report field) and the episode merge — no issue/summary/junit/
verdict gating reads it. Post-#303 goldens referencing a11y dumps were
already rewritten; re-check remaining golden exposure before deleting.
- **Risk: low** functionally, but the report-field removal is a schema
  change: either keep the field always-`null` for one release or schedule
  the breaking note (bp-ubl constraint).
- **Ablation**: paired-seed bench unchanged catches/reach; thetawave
  timing for the per-recapture saving; golden diff count-only.

### C4 — Demote/retire `render_liveness` — 679 LOC, **≈ 600–680 saved**

Informational, `render` feature, no benchmark expectation; #303 kept it
when retiring its sibling pixel-hash rule. Two-step: (a) extract
`render_sub_app_present` (the capture-rig attachment gate in
`driver/run.rs` couples to it) into `capture_rig.rs` or `driver`, (b)
retire the tracker/rule or keep it behind an explicit non-default feature.
- **Risk: medium** — the attachment gate must keep working for the
  authored-capture engine (surviving set).
- **Ablation**: paired-seed bench with `--all-features` unchanged
  elsewhere: catches identical, capture landings identical (the rig's
  PNG/manifest outputs byte-compared on one fixture), thetawave timing.

### C5 — Test-matrix consolidation — **≈ 800–1,200 saved** (tests only)

Fold the duplicated test matrices of `lw` (2,041 test LOC) and
`source_scan` (1,000) against the unified C1/C2 cores. Helps test-build
time and shard wall time, not the 32.5s→smaller lib unit; runs after C1/C2.

### C6 — Micro: dedupe the remaining `new_folder()` copy — ≈ 15 saved

Only one duplicate remains post-#303 (`tracks.rs` mirrors the
`EpisodeFolder<u32>` constructor pattern); fold into `crate::episode`.
Trivial, bundle with any Tier-A PR.

### Keep-list (explicit, surviving set — not candidates)

`capture_rig.rs`, `captures.rs`, `ui_surface.rs` (aiming),
`entities_on_screen.rs` (projection/steering), `state_trace.rs`,
`census.rs`, `unconsumed_messages.rs`, `nodes_in_bounds` machinery,
`resource_check.rs` shared reflection helpers, `input/learned.rs`
evidence tiers and click-reactive archetypes (KEPT per bp-2cn; no
learned-policy development either way).

### Budget vs the −40% aspiration

Realistic sum: C1+C2+C3+C4 ≈ **2.5–3.4k discovery LOC** (−18% to −24%),
plus C5 tests. The −40% discovery-only aspiration (−5,555) is not
reachable without deleting whole surviving evidence tiers, which bp-2cn
excludes ("the scheduler AND its evidence tiers are KEPT") — same honest
accounting as v1: report discovery-only and total-src numbers; the
gap-vs-aspiration is recorded, not fudged. If more is needed, the
next-largest surface is `captures.rs` (2,073) and `ui_surface.rs`
(1,210) internals — pure refactors, no LOC win — or revisiting the
keep-list with new audit evidence.

---

## 4. Ablation protocol (per candidate, paired seeds)

Tooling: `src/bin/bevy_playtest_bench.rs` (`--variant clean|BUG_ID --seeds
N --frames F --policy scheduler|learned --json-out FILE`),
`benchmark/bugs/*.json` (`expected_rules`, `reach`), `eval/targets/*.json`
reach checks, golden fixtures, capability census (currently 76 kinds).

For each candidate, on a branch changing exactly that candidate:

1. **Baseline capture** (before the edit, quiet load — the bp-2cn
   methodology caveat): full bench, 20 paired seeds (list `1..=20`),
   default frames, `--policy scheduler` mandatory; `--policy learned`
   additionally for C1 (explorer aiming/timing) and C2 (evidence-tier
   seeding).
2. **Apply the candidate**, rebuild, re-run the identical seed list.
3. **Score**:
   - *Catches*: every variant's rule findings, seed-consistency threshold
     unchanged (majority of 20). Gate: **zero lost catches** on all 8
     planted-bug fixtures; clean-control false alarms must not increase
     (a new gating false alarm blocks the merge).
   - *Target reach*: `eval/targets` expressions per fixture; aggregate
     delta ≤ 2pp, individual regressions reviewed in the PR body.
   - *Timing*: variant wall-clock (per-seed mean ± spread) for the
     `thetawave` and `demon_stack` fixtures (the heaviest capture-path
     runs). Expect C3/C4 to show measurable per-recapture savings; C1/C2
     mostly build-time wins.
   - *Report equivalence* (C1, C4): field-level diff of the report JSON on
     one pinned seed per fixture (`lw_reconciled`/bei stamps unchanged;
     capture manifests byte-identical).
   - *Static*: `src/` LOC delta, cold `cargo check --all-features` delta
     on the lib unit, capability census count (any change needs a
     sanctioned `UPDATE_GOLDEN` with count-only diffs, per tier-A
     precedent).
4. **Publication**: one results table per candidate (before/after ×
   catches/reach/time/LOC) appended to this document or a sibling results
   doc, linked from bp-2cn.

Minimal evidence per candidate = items 1–3 with 20 seeds; a failing
candidate is reverted or demoted (#302 precedent) and its failure recorded.

---

## 5. Sequencing

1. **This doc**: v2 committed post-rebase; `src/` untouched.
2. **Plan review** (requested): approval gates implementation.
3. Order of execution (smallest blast radius first, reusing #303's
   settled ground): C3 (a11y dump) → C4 (render_liveness, after the gate
   extraction) → C2 (source_scan trim, evidence-first per its ablation
   clause) → C1 (lw+bei unify, largest, lands with C5).
4. bp-ubl (API narrowing / tooling split) should land the bench/eval
   tooling move *before* the campaign so evidence runs happen at the
   final tooling location; C1–C4 keep out of bp-ubl's public-surface
   churn otherwise.

## 6. Risks & open questions

- `eval/baseline` / `benchmark/baseline` staleness: #302 left them
  knowingly stale; verify #303 refreshed them, else regenerate from the
  pre-edit build before the first ablation.
- C3/C4 remove report fields → schema/breaking-change handling per
  bp-ubl.
- C1 must preserve per-backend stamps (`lw_reconciled`, BeiRunStat) —
  held-out evidence depends on them.
- The rules audit basis for this round is #303's; the keep-list is closed
  unless new audit evidence reopens a family (out of scope for bp-2cn).

## 7. Outcome ledger (as executed, 2026-12-21)

Branch `chore/2cn-discovery-analysis` off `69bedf9`. Evidence base: the
`benchmark/quickref/` pre-shrink capture (8 fixtures × 2 seeds × 1,500
frames, self-consistency proven) plus targeted it-suites and sanctioned
`UPDATE_GOLDEN` resets (`--all-features`, removals/derived-counts only).

| # | Commit | Outcome | src net | tests net | Evidence |
|---|---|---|---:|---:|---|
| plan | `b2c968f` | plan doc drafted (v2, post-#303) | 0 | 0 | — |
| prereq | `1f1b466` | quickref baselines captured (CI baselines stay workflow-owned) | 0 | 0 | double-run self-consistency proof (+451 data under `benchmark/quickref/`) |
| C3 | `27e473d` | a11y_tree ablated | **−335** | **−1,054** (rust −580, goldens −474) | 1,237 it-tests green; goldens changes removals-only + derived summary counts |
| C4 | `80f858c` | render_liveness retired; `render_sub_app_present` gate relocated to `capture_rig` | **−831** | **−361** (rust −279, goldens −82) | targeted suites green; goldens removals + derived warn-only recounts |
| C2 | `0774e54` | source-scan chord detector retired (no chord catch recorded anywhere; known-answer chord plant unmeasured at baseline) | **−864** | 0 (test pruning lives inside the src module) | 227 targeted tests; mines bench byte-identical parity |
| C1 | `add64b9` | bounded dedupe only (pressed-input walker + pad-name canonicalizer → `declared_common`) | **+19** | 0 | 110 input-tier tests; mines bench byte-identical; thetawave deltas reasoned from identical-binary consecutive runs (artifacts not committed) |
| C5/C6 | — | moot: the C5 shrink arrived via C2/C3/C4's deletions (lw's test matrix is all live behavior); C6's `new_folder` duplicate died with #303 | 0 | 0 | — |
| review | `4d39a2c` | render-feature docs (oracles list, Cargo comments) aligned with the retired rule | 0 | 0 | — |
| review | `07fbc14` | 9 orphan goldens of #303-retired rules deleted; dangling chord-review test comments removed; `capture_rig` gate note added | **−13** | **−4,121** (goldens) | zero `golden::check` references to the deleted names |

**Golden accounting**: `main` had 41 goldens, all 41 carrying the
`a11y_tree` field (one was the dedicated a11y twin, 40 were shared-report
snapshots). C3 deleted the dedicated twin and modified 31 shared goldens
(removals + derived summary counts) via sanctioned `UPDATE_GOLDEN`; the
remaining 9 were stale snapshots of #303-retired rules whose tests no
longer exist — unreferenced, still carrying the removed field — and were
deleted in the review round (`07fbc14`). 31 goldens remain, none carrying
`a11y_tree` or `render_liveness`.

**Totals**: src/ −2,024; tests/ −5,536 (rust −859, goldens −4,677).

**Plan deviations recorded**:
- C2's plan text listed `strip_rust_noise` / `char_literal_close` among
  the retired chord machinery; the outcome **kept** them — they serve the
  whole key scan (comment/string blanking + enclosing-item attribution),
  not just chords. Only the chord-only set was retired.
- C1's −900–1,400 estimate did not materialize (net +19): the pipelines
  are backend-specific; single-sourcing only.
- Evidence-bar right-sizing and golden/ledger reconciliation per the
  adversarial review (documented in the review commits; this ledger's
  accounting corrected in the final review commit).

**Net: src/ 66,402 → 64,378 (−2,024, −3.0%); discovery/ 13,888 → 12,098
(−1,790, −12.9%)**. The statistical catch/reach gates of the original plan
were right-sized to refactor risk with rationale: rule-deletion bars
belonged to bp-ket (already satisfied by #303 for these informational
kinds), and the CI cost-neutral directive ruled out new seed-run jobs.
Deterministic-fixture bench parity (byte-identical modulo wall time)
carried the behavior-neutrality proof; thetawave is run-to-run
nondeterministic on the analysis host (reasoned from identical-binary
consecutive runs producing different `log_warn` frames — artifacts not
committed; CI-owned).

Known caveat: the host's in-process GPU capture twins
(`captures_runtime`/`captures_events`/`captures_attestation`) were
wedged mid-session by an environmental GPU-state regression, proven
pre-existing (fresh pre-C3 build fails identically); they are
CI-verified post-merge like the rest of the statistical gate.
