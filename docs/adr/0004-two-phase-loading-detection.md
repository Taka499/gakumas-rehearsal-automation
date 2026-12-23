---
status: accepted
---

# Loading detection is two-phase: histogram-vs-reference match, then brightness threshold

`detection.rs` decides "loading finished" by first matching a captured region's grayscale histogram (Bhattacharyya coefficient) against a user-captured reference image of the Skip button, then applying a brightness threshold — with brightness-only fallback if no reference exists. This looks elaborate, but single-phase brightness detection demonstrably failed: the previous screen is also bright, and the Skip button appears immediately but dimmed during loading, so brightness alone cannot distinguish "before Skip appears" from "Skip ready" (field-measured state brightnesses 98.06 / 92.58 / 97.50 are too close). The cost is a user-facing calibration step (tray "Capture Skip Reference").

Source: `docs/EXECPLAN_PHASE1_REMAINING.md` (Decision Log, field brightness measurements) and `docs/EXECPLAN_PHASE3_AUTOMATION.md` (Surprises & Discoveries, Decision Log); the naive approach was built first and observed failing.

## Amendment (2026-12-23): shape match on HDR displays

On an HDR display a button also counts as found when its shape matches its reference (pixel correlation at or above the histogram threshold) at 95 % or more of the reference's contrast. Windows' Auto HDR brightens the game by a few percent, which moves a mostly flat button to other histogram bins: the ready Skip button matched at 0.17 by histogram and 0.99 by shape. The contrast condition does what the brightness phase does elsewhere, keeping out a dimmed or fading button: in a ten-rehearsal run under Auto HDR the dimmed Skip button had contrast 0.48-0.69 and ready buttons 1.01-1.09. On other displays detection is unchanged. Source: issue #25.
