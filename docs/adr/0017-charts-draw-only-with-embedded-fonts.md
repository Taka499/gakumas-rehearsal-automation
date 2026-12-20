---
status: accepted
---

# Charts draw only with fonts embedded in the executable

Every chart and the share card draw their text with fonts compiled into the executable (`src/analysis/fonts.rs`, files in `resources/fonts/`, Git LFS): LINE Seed JP for words and column labels, IBM Plex Sans for standalone score values and axis numbers. plotters uses either system fonts (its `ttf` feature) or registered ones (`ab_glyph`), never both, so this holds for all charts at once; a chart cannot go back to a system font on its own.

Why not system fonts: plotters gives no error for a font that is not installed and silently leaves out every Japanese character, so a chart on another machine could lose its labels unnoticed. Why two fonts: LINE Seed JP's digits have unequal widths and no tabular form, so scores do not line up in it; IBM Plex Sans digits are all equally wide. IBM Plex Sans JP alone was the rejected alternative. The price is about 7.8 MB in the executable and three rules for chart code:

- Add `fonts::drop_px` to the y of every `draw_text`, because the `ab_glyph` backend draws text too high.
- Anchor text by its measured width (`Pos::new(HPos::…)`), never by a guessed one.
- Hand the embedded bytes to another library only after `fonts::register` accepted them: egui panics on a font it cannot read, such as a Git LFS pointer.

The SIL Open Font License requires shipping the licence texts; `scripts/package-release.ps1` copies them.

Source: docs/EXECPLAN_SHARE_COLUMN_CARD.md (M1, M1b, Surprises & Discoveries, Decision Log). Evidence: the M1 spike image showed the silent omission for `sans-serif` and for an uninstalled family; the font pairing is a user decision from rendered samples, 2026-12-20; the startup panic was found by Codex review round R6 and confirmed in the `epaint` 0.29.1 source.
