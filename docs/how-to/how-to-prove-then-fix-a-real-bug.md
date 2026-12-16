# Prove a bug before fixing it: the RED → fix → flip loop

This page is for you if you already have a green battery (see the
[tutorial](../tutorial/)) and just watched a playtest fail — or heard a
rumor about a bug you suspect is real. It teaches the loop we use to
turn "I think this is broken" into a fixed bug with a permanent
regression guard, without ever fixing something that wasn't proven.

It does not teach scenario authoring (see the
[scenario reference](../reference/scenario-schema.md)) or oracle tuning.
And it is not about bugs the battery already pins — this is about the
gap between suspicion and proof.

The core rule costs one sentence:

> **No fix lands ahead of its flip-proof.** First prove the defect
> fires on demand, then fix it, then prove the same scenario now passes.

The artifact that makes "on demand" checkable is a RED pin — a committed
scenario that reliably *fails* while the defect is live (the testing
usage of RED, as in red/green/refactor).

Everything below is that rule, worked out.

## Why the order matters

A fix without a proof is a guess — you can't tell whether you fixed the
bug, fixed a symptom, or fixed nothing. A proof without a flip is a
debt — a failing pin sits in your suite telling the next contributor
your game is broken when it isn't. The loop retires both:

```mermaid
flowchart TD
    S["Suspect: behavior that looks wrong"] --> P{"Can a scenario make it fire on demand?"}
    P -- no --> X["Unproven. Author the proof first. No fix ahead of its flip-proof."]
    P -- yes --> R["Pin it: RED scenario, committed with evidence"]
    R --> F["Apply the fix"]
    F --> SIB{"Do all your OTHER pins still hold?"}
    SIB -- no --> STOP["Stop. The fix broke a sibling fixture's world. Reshape it. That call may not be yours."]
    STOP --> F
    SIB -- yes --> V["Flip: same scenario byte-identical, fails before, passes after"]
    V --> G["Convert the RED into a permanent regression guard"]
```

Two branches are easy to skip and load-bearing. The *no* branch:
"suspicious but can't fire on demand" is a status, not a verdict —
either author the witness scenario or file it honestly as unproven.
The *sibling* check: a fix can break another fixture's world state
without touching its finding (a real example below).

## A full loop, with real numbers

From a contributing game's tree (commit `1cec5ca`) — the player could
walk through solid enemies.

(The union-selector variant of the same trick: when several distinct
marker types name the SAME interesting bodies — players AND enemies —
a `with_component_any` selector picks the combined set in one rule
instead of one pairwise rule per pairing; see
[union selectors](../reference/scenario-schema.md#union-selectors-with_component_any).)

1. **PROVE.** A `pairwise_separation` scenario fired on the unfixed tree
   with verbatim evidence committed: the closest pair among the selected
   bodies within 0.940 of each other (minimum 1.15), 363 violating
   frames, 6.033s sustained. Numbers, not adjectives — a pin that says
   "sometimes overlaps" can't be re-checked; a pin that says 363
   frames can.
2. **FIX.** Circle-vs-circle push-out, chained after the existing
   pillar resolver. Smallest change that plausibly flips the pin; no
   drive-by reformatting (noise dilutes the diff the flip is judged on).
3. **VERIFY THE FLIP.** The *same scenario, byte-identical*: finding
   gone, 1500/1500 frames matched, 31,500 pair judgments, zero
   violations — the new closest approach 1.127, the resolver's floor:
   a never-sustained transient below the 1.15 requirement that the
   episode soak correctly discards.
4. **GUARD.** The RED fixture now asserts the finding's *absence* with
   its held trace — 1500/1500 frames matched prove the pin watched
   enough of the run to be trusted; the harness gates a selector that
   watched nothing (vacuous), but it can't judge one that resolved on
   only 3 frames of 1500 — a thin witness is a nearly blind pin, and
   the floor is what makes the green falsifiable.

The RED exists to make the flip mean something. Post-fix, the pin
exists to make sure the bug can't come back unnoticed.

## The same loop, opposite verdicts

Two suspects in one skateboarding game (`6688cac`, `a66e966`), examined
with the same loop weeks apart:

- **The dead wire.** A special-trick input suspected of being unwired.
  The proof: `specials_fired` (a counter incremented only in the arm
  that spends the meter) as an unfakeable witness. A GREEN pin showed
  the wire moves the world; a control pin showed the gate refuses an
  empty meter; and a severed-arm mutation fired the failure verbatim —
  proving the GREEN pin would catch the defect if it appeared.
  **Verdict: not a bug.** No fix shipped. The pair is now a permanent
  guard for a wire that was merely suspected of being dead.
- **The double rotation.** The deck composed its flip and shove-it
  rotations as `Rz(flip) · Ry(shuv)`. The author first *wrote down the
  ground truth* — what the combined trick should look like as a
  designer (flip about the deck's own long axis, plane-locked) — because
  without a declared target, "looks wrong" is unfalsifiable. The
  composition violated it: roll about the *pre-shove* axis lifts the
  deck out of plane by `sin(flip)·sin(shuv)`, nose vertical at the
  synced quarter-trick. **Verdict: a real bug.** Same loop, fix
  shipped, flip verified, guard converted.

The loop doesn't care what you hope. It measures — and the verdict
flips on ground truth, not on suspicion strength.

## Two traps, both real

**The near-miss that lies.** An input-mapping bug (pressing Up walked
the player sideways) produced a plausible-looking near-miss score of
0.168 on the *buggy* tree — and an honest 0.000 on the *fixed* tree.
The 0.168 wasn't evidence; the transposed input accidentally swept the
avatar through control range, an artifact *of* the bug. The catch:
comparing pre-press history across both trees showed the "signal"
existed only where the bug did. Motion proximity is not causation; a
favorable number on a defective tree can be the defect advertising
itself.

**The fix that starves a sibling.** Reject-only validation of "buildings
must found outside a clearance ring" flipped its own RED — and silently
starved an unrelated live-ability fixture into *vacuity*: it could
never see its world state again. The chosen fix shape moved violating
foundings to the nearest compliant spot instead, preserving every
pinned steady-state. When your cheap fix greens its own pin and breaks
a sibling's *world*, stop and reshape — or escalate, if the shape is a
design decision.

## Evidence norms, compressed

Lessons from five games' worth of this loop, each earned the hard way:

- **Mutate to prove the pin would catch it.** Sever the guarded wire,
  restore the old code, break the flag — watch the pin go RED with the
  failure you expect, then restore. A guard that has never seen its
  fault is a rumor. This applies to the pin's *own machinery*: strip
  `verify_replay` from a determinism pin's scenario and watch the pin
  stay green — that's a pin whose protection you never tested.
- **Assert the two-tier determinism rule.** `replay_verified == Some(true)`
  attests the two-pass compare *ran*; the verdict lives in
  `status`/`violations`. Assert both, or a divergent run can pass as
  "verified".
- **Measure episode duration before choosing the rule form.** A real
  0.117s clip episode is *shorter* than the 0.25s soak its sibling pin
  uses — the soak form discards it as a transient fly-by and stays
  green while the bullet clips. Form selection is part of pin
  correctness; cite the measurement in the pin.
- **Manufacture reachability instead of hoping for it.** If the defect
  needs a world state ordinary exploration never reliably reaches (four guests
  seated at a bench), pre-load it deterministically. Traffic luck is not
  a flip-proof.
- **Re-sweep after substantive fixes.** One game's recall fix removed
  the shielding that had made an old defect *unreachable* — the drones
  that now moved freely marched straight into it. A fix changes which
  old bugs are reachable; "real but unreachable" is not a permanent
  classification.
- **State a witness floor.** Every pin should say what it watched
  (frames matched, judgments made, samples taken). Silence can be
  vacuous; a floor makes a green falsifiable.

## The checklist

Before fixing a suspect:

1. Can a scenario make it fire on demand? If not, it's unproven — that's
   a status, not a verdict.
2. Commit the RED with verbatim readings (counts, frames, hashes).

After the fix:

3. Re-run the *byte-identical* scenario. It must fail before and pass
   after — anything else is not a flip.
4. Re-run your whole battery. Sibling fixtures must still hold.
5. Convert the RED to a guard, and mutate once to prove the guard bites.
6. Say the numbers in the commit message. Future-you re-verifies from
   git alone.
