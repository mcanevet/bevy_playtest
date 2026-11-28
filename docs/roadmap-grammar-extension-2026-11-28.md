# Grammar-extension roadmap — dogfooding steering vote, 2026-11-28

Date: 2026-11-28, immediately after the judgement-layer family
shipped in full (v0.14–v0.23: episode-fold engine, the spatial
family, `derived_transform_consistency`, `entity_stagnation`,
held-trace parity, authoring completions). Every dogfooding seat
was asked the same question as the 2026-11-23 round — *as the
dogfooder of your game, what does the harness need next, ranked by
real defect-catching added to YOUR suite?* — and answered in
writing (local-only ballots, consolidated here genre-labeled). The
prior record (`docs/roadmap-judgement-layer-2026-11-23.md`)
funded the judgement layer; this round funds the follow-ons.

## The ballots

Top-3 per seat (genres, not identities):

| Seat (genre) | #1 | #2 | #3 |
|---|---|---|---|
| Sports sim | parameterized scenarios (params/preset/bot_overrides) | `region_occupancy_cap` | — |
| Park/tycoon sim | parameterized scenarios | `eventually_enters` | posture (escalation) |
| RTS | `eventually_enters` | parameterized scenarios | `region_occupancy_cap` |
| FPS | parameterized scenarios | proposal-queue unification | `eventually_enters` |
| Thriller | menu/UI-driving tier | group-lifetime tier | targeting tier |

(Points 3/2/1 per rank; "— " marks an abstention or fourth-place
ranking below the cutoff.)

## What the vote says

1. **Parameterized scenarios won on breadth** — four of five
   seats, spread across all ranks, the only item every authoring
   seat touched. The verdict is not a proxy for ambition: each
   seat mapped it to concrete authoring throughput in their own
   tree (copy-and-swap scenario variants without scenario-file
   sprawl; sweeping a ladder axis with one document; restaging an
   authored bot without forking the file).

2. **`eventually_enters` rode in as the companion** — two
   first-place votes, both backed by preserved RED fixtures: a
   never-arriving-courier miss (an order dispatched, the
   obligation it created never discharged — no existing rule
   family sees the negative of "it never got there") and a
   fly-over false-confidence case (a drift-through legitimately
   satisfying a collective obligation — the anti-false-confidence
   complement the liveness oracles already taught the seats to
   demand). Both sponsors attached binding requirements, honored
   in the shipped semantics: the DECLARED window (never implicit
   scenario end), absolute anti-vacuity inheritance (zero-match
   selectors and never-matching order targets fail LOUD — one
   seat's round produced fifty thousand vacuous HELD judgments
   reading as green before this doctrine), the order clause
   OPTIONAL and order-scoped (drift-in without an order must not
   discharge an order-scoped obligation; one entity's entry
   discharges only its own), warn-only default posture mirroring
   the occupancy rule until a per-invariant escalation knob
   ships, and the miss carrying the entity's last observed
   position and nearest-approach distance in the finding evidence
   (triage cost: ten calibration runs was the sponsor's number).
   These requirements made the shipped rule a strict superset of
   both sponsors' sketches — the agreement round converged them
   in writing before a line of the walker was written.

3. **The three new-tier candidates each drew exactly one
   backer.** Each complied with the named-bug
   doctrine (preserved, in-tree RED fixtures predating the vote).
   The vote is comparative, not additive: a tier ships when the
   seats collectively fund it, and none cleared the bar this
   round. Dispositions recorded below.

4. **Dispositions, explicit:**
   - **Proposal-queue unification** (the code half of unified
     selector resolution): LOST its class on demand — one seat
     had already paid the reflection-registration wall off
     one-time and the docs matrix now covers the friction — but
     the coherence argument stands: every new walker adopted the
     unified resolution path where semantics overlapped, so the
     debt does not grow. Full unification stays queued behind
     explicit seat demand.
   - **`region_occupancy_cap`**: cheapest unfunded grammar
     extension with a sponsored fixture; recorded as the next
     slice slot's default occupant, pending the next vote round.
   - **Menu/UI-driving tier**: strongest sketch of the three
     (live in-tree fixture, dual-blindness proof — the sprite-pile
     incident where even a flatter oracle passes flattering) but
     the highest CI cost (renderer-dependent capture); the
     second seat holding a bug in the same class abstained on
     that cost, honestly recorded. Waits for broader support or
     a cheaper capture rig.
   - **Group-lifetime tier and targeting tier**: single-sponsor,
     compliant bugs, weaker sketch strength. Waits.

## Build order (what the vote funded)

One slice, two feature halves: parameterized scenarios first
(authoring breadth), `eventually_enters` second (a new walker —
new semantics, the stricter review burden). Both ship before the
next vote round so the seats re-weigh with the new grammar in
hand.

Shipped as v0.24.0 (`params`/`preset` substitution +
`bot_overrides`; `eventually_enters` with order-scoping, declared
windows, vacuity inheritance, advisory downgrade, and the
nearest-approach evidence roster). A second adversarial review
round on the `eventually_enters` wire hardened the all-NaN corner
(absent evidence fields, never null-serialized infinities) and
total, process-independent roster ordering.

## What ships next

The three tier candidates return to the queue until a seat shows
a live miss their suite cannot pin; the grammar extension
(`region_occupancy_cap`) holds the next slice slot; a fresh vote
round follows the release so the seats re-derive priorities with
the shipped grammar in hand. The record's evidence appendix
carries each named bug in generic form for any future tier
sponsor to claim.
