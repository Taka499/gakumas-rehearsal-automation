---
status: accepted
---

# The score-recovery solver: exhaustive search, total-only checksum, corruption-aware cost

`src/ocr/reconcile.rs` reconstructs overlap-corrupted scores with three deliberate, coupled choices. (1) An exhaustive brute-force search over candidate repairs (≤ 21³ ≈ 9,261 combinations) rather than per-junction heuristics, because the two-simultaneous-overlaps case leaves two unknown units digits that a single checksum equation cannot pin. (2) The checksum is total-only — `total = c1+c2+c3+floor(max/5)` — with the on-screen bonus demoted to an optional cross-check, because the bonus is mathematically redundant (`bonus = floor(max/5)`) and its badge is the least reliable OCR read; a wrong bonus can at most flag a stage, never corrupt one. (3) Candidate selection uses an asymmetric corruption-aware cost, not a plain edit count: a units-digit edit on the left neighbour of a restored slot costs +1, elsewhere +3, encoding the physics of the overlap (only that digit is plausibly corrupted); a plain edit count provably ties on real data (sample 003). Related corrected bound: per-character scores have exceeded 1.8M, so "leading digit is always 1" is false — the regex accepts leading `[1-9]` and `MAX_SCORE` is a soft 3,000,000 cap (older statements in the overlap plan's top section are stale).

Source: `docs/EXECPLAN_OVERLAP_SCORE_RECOVERY.md` Decision Log and Surprises & Discoveries (bonus identity supplied by the user; tie example sample 003; MAX_SCORE correction verified by a 100-screenshot replay with 0 diffs); enforced by unit + e2e tests.

## Amendment (2026-11-27)

The bonus badge is no longer read at all: the OCR models read only the score row and the stage total (`docs/adr/0016`), and the production callers in `src/ocr/model.rs` pass `bonus = None` to `reconcile_stage` / `reconstruct_from_digits`, so the bonus cross-check and `bonus_driven_repair` are dormant (the optional parameter remains, covered by the solver's unit tests). The exhaustive search, total-only checksum and corruption-aware cost stand unchanged. Source: `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` decision D2 (user-approved 2026-11-18).

## Amendment (2026-12-23)

A stage whose total is unreadable or rejected is always `Flagged`, with the scores kept as read. Before, a plausible-looking read without a total was accepted as `Ok` when no bonus contradicted it; once the bonus was no longer read, nothing checked such a stage, and a v0.13.0 session recorded `[9, 782, 186081]` for 907,352 / 67,821 / 186,081 as `Ok`. Measured cost: none of the 18,546 stages in the 6,182-row replay set and none of 36,045 stages logged by live model-only runs lacked a total, so no correct row is newly flagged there. Source: issue #23.

## Amendment (2026-12-24)

A stage with one score or none is also `Flagged` when its total was read but no candidate satisfies it. Before, it was accepted as `Ok` when no bonus contradicted it, which since the bonus is no longer read meant always. Measured cost: none of the 18,546 replay stages and none of the 36,045 live-logged stages fails its total, so no correct row there is newly flagged. Source: issue #28.
