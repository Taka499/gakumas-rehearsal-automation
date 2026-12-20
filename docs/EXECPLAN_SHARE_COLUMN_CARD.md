# Always-visible live statistics and a one-click share card per idol column

This ExecPlan is a living document. The sections `Progress`, `Surprises & Discoveries`, `Decision Log`, and `Outcomes & Retrospective` must be kept up to date as work proceeds.

This document must be maintained in accordance with `docs/PLANS.md` (repository root). Its task is issue #6 on the project's GitHub board.


## Purpose / Big Picture

The app's live panel (the right-hand side panel of the main window, headed 「スコア分布（ライブ）」) shows a nine-box score distribution — one box plot per idol column, S1C1 … S3C3, each labelled with the idol's portrait — and under it a statistics table (Avg, Med, Max, Min, Q1, Q3 per column). Users have started sharing a single idol's results by cropping a screenshot of one column. That works badly today for two reasons.

First, the statistics are not reliably visible. The table sits below the figure inside a scroll area, so at ordinary window heights its last row (Q3) is below the window edge. Users do not realise the panel scrolls, so they never see Q3.

Second, a cropped column says nothing about itself. Whoever receives the screenshot cannot tell that the red line is the median, that the box edges are Q1 and Q3, or that the whiskers end at the minimum and maximum, and the numbers under it carry no row names once cropped.

After this change: (1) the whole statistics table is visible at every window size — the figure shrinks to make room, the table never scrolls away; (2) every idol column reads as one object — hovering anywhere on it (its box, its portrait, its table column) highlights the whole column, and a small copy icon on the portrait's corner, always faintly visible, brightens; (3) clicking the column copies a self-explanatory "share card" image of that one idol to the clipboard — portrait, column label, that column's box plot with 最大 / Q3 / 中央 / Q1 / 最小 written next to the parts they name, 平均, and the run count — which the user pastes straight into X or Discord. The click's feedback (the icon turning into a ✓ and a toast showing a thumbnail of the copied card) teaches what the feature does on first use, without any explanatory text in the UI.

To see it working: build and launch the app, enable the live plot, open a session with data, resize the window as small as it goes and confirm the Q3 row stays on screen; hover a column and see it highlight; click it and paste into any image-accepting app (Paint, Discord) to see the card.


## Progress

- [x] (2026-12-20 09:26Z) Branch `feature/share-column-card` created from up-to-date `main` (f7849a5); plan drafted.
- [x] (2026-12-20 09:43Z) M1 — spike: Japanese text renders in a plotters bitmap. Meiryo / Yu Gothic / MS Gothic draw Japanese by family name (regular and bold); `sans-serif` and any uninstalled family name draw the Latin text only and silently omit Japanese. Font choice for the card is therefore by file existence (see Decision Log). Spike test `analysis::charts::tests::japanese_text_renders_spike` kept (`#[ignore]`) until M4's tests replace it.
- [x] (2026-12-20 12:07Z) M1b — chart fonts embedded (`src/analysis/fonts.rs`, `resources/fonts/`): LINE Seed JP for text, IBM Plex Sans for numbers, in every chart. The M1 spike test is gone; `analysis::fonts::tests` covers Japanese glyphs, digit widths and vertical centring.
- [x] (2026-12-20 12:07Z) M2 — one shared column geometry (`column_x_range`, `live_figure_geometry` in `src/analysis/charts.rs`); portraits and labels centred under their boxes in the live and combined charts.
- [x] (2026-12-20 13:43Z) M3 — the statistics table is always whole (`src/gui/live_layout.rs`, `render::render_live_figure`), in the figure's two fonts; tested on the laid-out texts at five window shapes. The user accepted it in the real app on 2026-12-20 (issue #10).
- [x] (2026-12-20 14:44Z) M4 — the share-card renderer (`src/analysis/card.rs`); the box itself is drawn by `charts::draw_box`, shared with the nine-box charts, whose output stayed byte-identical.
- [x] (2026-12-20 14:44Z) M5 — column highlight, copy mark, click-to-copy, ✓ and thumbnail (`src/gui/column_share.rs`), driven by pointer events in tests and looked at in rendered frames. The clipboard write and the real app are still untested (M6).
- [x] (2026-12-20 16:59Z) M6, user acceptance: the table, the click-to-copy and the share card with its histogram accepted by the user in the release build (issues #10 to #15).
- [x] (2026-12-20 17:15Z) M6, the rest: Codex review of the whole branch (round R6 raised two findings, both fixed; round R7 LGTM), merged into `main` as 92e3714 with the user's go (issue #16) and pushed; issue #6 closed.
- [x] (2026-12-20 17:15Z) Close-out: retrospective, `docs/adr/0017-charts-draw-only-with-embedded-fonts.md`, CLAUDE.md index. Plan complete.


## Surprises & Discoveries

- Observation: table cells drawn as egui labels are selectable text by default, which would take the clicks meant for the column, so they are now `.selectable(false)`.
- Observation: egui gives a pointer in the 6-point gap between figure and table to the nearer of the two, so a pointer moving down a column never leaves it and no extra hit area is needed.
  Evidence: `a_click_anywhere_on_a_column_copies_that_column` passes for a click in the gap with and without one.

- Observation: a resizable `egui::SidePanel` takes its content's width, so without the old `ScrollArea` the live panel shrank to its 380-point minimum before the first result. `render_live_figure` therefore claims the whole area, with or without data. At the smallest window (560 × 450) the panel's minimum width runs past the window, so the layout uses only the visible part (`ui.clip_rect()`).
  Evidence: `panel_keeps_its_width_with_and_without_data` reports 380 without the claim; `whole_table_is_visible_at_every_window_size` finds only 42 of 54 values at 560 × 450 without the clip.

- Observation: plotters uses either system fonts (`ttf` feature) or registered ones (`ab_glyph`), never both, so embedding a font for the card switches all charts. Its `ab_glyph` backend also puts the baseline at half the font size, which draws text too high (about 4 px at size 22): axis numbers sat above their ticks and the column charts' table headings touched the top edge. `fonts::drop_px(family, px)` corrects it; every `draw_text` call and `y_label_offset` must add it, the card's included. Text plotters places itself and offers no vertical offset for (captions, axis descriptions, x-axis numbers) stays uncorrected: it sits 2 to 6 px off in free space and touches nothing.
  Evidence: before/after renders from the ignored test `chart_kinds_preview`; `dropped_text_is_centred_in_its_line_box` fails with the correction set to 0.

- Observation: guessed text widths do not survive a font change. The per-column chart started its run count a fixed 180 px from the right edge, so with the wider LINE Seed JP and `title_size` 40 (a `chart_config.json` setting) 「(n = 1000)」 ran off the canvas; its table headings and values were centred with half the font size per character. All three now anchor by measured width (`Pos::new(HPos::…)`). The card must do the same. Found by the Codex review of the branch.
  Evidence: `column_chart_text_is_whole_and_aligned_horizontally` at sizes 20, 32 and 40 fails on the old code. It compares each text pixel by pixel with the same text drawn alone, which also showed the "g" of "Average" cut off at heading size 40 (fixed with `fonts::text_reach_px`).

- Observation: the portrait drift below is confirmed and fixed; the saved combined chart had it too, since it shares `draw_column_labels`. plotters' own plotting area is 100..1180, as computed.
  Evidence: `column_ranges_tile_the_plotting_area_plotters_uses` compares with `chart.plotting_area().get_pixel_range()` and fails with the old left edge of 80.

- Observation: plotters never errors on text it cannot draw. With `FontFamily::SansSerif`, Japanese characters are simply omitted (no tofu boxes); an uninstalled family name (`"No Such Font Family"`) silently falls back to the same sans-serif and also omits Japanese. Consequence for tests: because missing glyphs leave blank space, an ink-presence check (dark pixels where a Japanese label should be) is a valid test that the font resolved.
  Evidence: spike `GAKUMAS_NO_MANIFEST=1 cargo test --bin gakumas-rehearsal-automation japanese_text_renders_spike -- --ignored --nocapture` printed `drawn` for all seven candidates (no errors); the PNG showed rows `sans-serif:    Q1 Q3 522` and `Not A Font:    Q1 Q3 522` with gaps where 最大 中央値 平均 … 回 should be, while Yu Gothic, Yu Gothic bold, Meiryo, Meiryo bold and MS Gothic rendered the full line.

- Observation: the crate has no library target, so tests are selected with `--bin gakumas-rehearsal-automation` (`cargo test --lib` fails with "no library targets found").
  Evidence: `error: no library targets found in package gakumas-rehearsal-automation`.

- Observation: the portrait/label strip under the live figure is positioned with a hand-written `chart_left = 80`, `chart_width = 1100`, but plotters places the plotting area at x = margin (20) + y-label area (80) = 100 through 1180. The portraits are therefore centred up to ~19 px (canvas pixels) left of their boxes, worst at S1C1 and nearly zero at S3C3. Not yet measured on a rendered image — M2 confirms it.
  Evidence: `src/analysis/charts.rs::render_live_box_plot_rgba` (`let chart_left = 80i32; // Match y_label_area_size`) versus `ChartBuilder::on(&upper).margin(20).y_label_area_size(80)`; `draw_column_labels` computes `center_x = chart_left + idx*chart_width/9 + box_width/2` = 141 for S1C1, while the box centre is 100 + 0.5 × 120 = 160.


- Observation: egui panics on font data it cannot read (`epaint` 0.29.1, `ab_glyph_font_from_font_data`), so a font left as a Git LFS pointer would have crashed the app at startup, before the chart code could report it. The table's fonts are now handed to egui only after `fonts::register` accepted all of them; otherwise the table uses the window's own font and the log says what to do.
  Evidence: Codex round R6; the window tests pass with `IBMPlexSans-Medium.ttf` replaced by its 131-byte pointer.
- Observation: the review window accepts any `u32` as a corrected score, and `10000k` and longer is wider than the room a table column keeps in a small window. `abbrev_k` now writes values from 10 million up in `M` (`4295M` at most), so no cell exceeds five characters.
  Evidence: Codex round R6; `whole_table_is_visible_at_every_window_size` runs with `4294M` in every cell and fails without the change.

## Decision Log

- Decision: beside its box plot the card has a histogram of the column's runs on the same vertical scale, and the plot is 460 px high instead of 320. The box is 60 px wide to make room; bars level with the box (middle between Q1 and Q3) are darker; the number of bars is the square root of the run count, 5 to 26. `LiveChartCache` keeps the included runs for it.
  Rationale: the user found the box plot "squeezed with fixed height, losing the information": each card fits its lowest to highest score into the plot, so in a real 770-run session the box covers only 18 to 26 % of it, and nothing shows where the runs gather. The user chose this from rendered mock-ups over a taller box alone and a histogram above a sideways box (issue #14). Cards still have a scale each, so their shapes do not compare between idols; the numbers do.
  Date/Author: 2026-12-21 / user (layout), agent (bar count, shading).

- Decision: the card's header is the portrait, then the stage in Japanese (`ステージ2`), then `n=…` at the right. The `C` number is not shown, with or without a portrait.
  Rationale: user direction after trying an alternative in the app, the portrait centred above the box with `S2` at the top left (commits 1efe58e and 6416443, undone). Consequence: without a portrait, the three cards of a stage carry nothing that tells them apart.
  Date/Author: 2026-12-21 / user.

- Decision: the card shows the run count as `n=522`, not 「522 回」, all of it in `fonts::NUMBER`. Where an older entry or milestone text says 「回」, this one holds.
  Rationale: user direction after trying the card in the real app (issue #11).
  Date/Author: 2026-12-21 / user.

- Decision: the figure and the table are two click areas, and the column follows from the pointer's position, instead of one click area per column laid over both.
  Rationale: an area over the figure takes its right-clicks, which must keep copying the whole figure; `a_right_click_on_a_column_is_still_the_figures` fails with such an overlay.
  Date/Author: 2026-12-20 / agent.

- Decision: the card has its portrait, label and run count in a header, and the average as the last row of the value column under a rule. It is 640 px wide.
  Rationale: all six values then line up in one column, and the average, which is no part of a box plot, is set apart from the five that are. Portraits are only about 82 × 109 px in a captured start page, so a larger card would show them blurred or tiny.
  Date/Author: 2026-12-20 / agent.

- Decision: the thumbnail stays 2 seconds before it fades, longer than the 0.9 of the plain copy notice.
  Rationale: it is the only explanation of what a click does, so it has to be up long enough to look at.
  Date/Author: 2026-12-20 / agent.

- Decision: the live table uses the figure's fonts, LINE Seed JP Bold for names and IBM Plex Sans Medium for values.
  Rationale: user choice (issue #9): the table sits right under the figure.
  Date/Author: 2026-12-20 / user.

- Decision: below full size the table's font shrinks with its columns, with no lower limit, instead of stopping at 11 points and clipping. The layout solves figure and table together, so `layout_live_panel(avail, figure_px)` takes no table height and returns the font size; there is no `table_font_size`.
  Rationale: a clipped number is the fault this milestone removes. `1199k` needs 3 times the font size in IBM Plex Sans, and 3.5 keeps neighbours apart, so 11 points needs a 39-point column; at 560 × 450 a column is about 24 points and the font about 7. The figure's texture has mipmaps so it stays clean at such sizes.
  Date/Author: 2026-12-20 / agent.

- Decision: the card labels the median 「中央」, not 「中央値」. (The M1 spike evidence below keeps the string it actually drew.)
  Rationale: user direction.
  Date/Author: 2026-12-20 / user.

- Decision: every chart, the card included, is drawn with fonts embedded in the executable: LINE Seed JP (Regular, Bold) for words and column labels, IBM Plex Sans (Medium, Bold) for score values, axis numbers and counts. Text that mixes both, such as `S2C3`, `Q3` or a title with a run count, stays in LINE Seed JP. This replaces the font-file check and the English fallback of the next entry.
  Rationale: the user chose the pairing from rendered samples over IBM Plex Sans JP alone. LINE Seed JP's digits have unequal widths (0.466 em for 1, 0.725 em for 0) and no tabular-figure feature, so scores do not line up in it; IBM Plex Sans digits are all 0.6 em. gkms-memomemo uses the same Plex design (IBM Plex Sans JP). The Latin edition is used because numbers need no Japanese glyphs: 0.2 MB a file against 2.4 MB, about 7.8 MB in all. Both are under the SIL Open Font License 1.1; the release package ships the licence texts in `resources/fonts/`.
  Date/Author: 2026-12-20 / user (pairing), agent (Latin edition).

- Decision (superseded by the previous entry): the card's Japanese font is chosen at render time by checking for the font file, in the order Meiryo (`C:\Windows\Fonts\meiryo.ttc`) → Yu Gothic (`YuGothM.ttc`) → MS Gothic (`msgothic.ttc`), and passed to plotters as `FontFamily::Name("Meiryo" | "Yu Gothic" | "MS Gothic")`. If none exists, the card falls back to English labels (Max, Q3, Med, Q1, Min, Avg, "N runs") with `sans-serif`, so it stays readable rather than losing its labels. The choice lives in a pure function taking a file-exists predicate, so it is unit-testable.
  Rationale: M1 showed plotters (font-kit) silently substitutes `sans-serif` for a missing family name and then silently drops every Japanese glyph — no error, no placeholder box — so "ask for the name and hope" would produce label-less cards on a machine without the font. Meiryo first because its regular weight is the most legible of the three at card sizes (Yu Gothic's regular reads light/thin in the spike image); `src/gui/mod.rs::setup_fonts` checks the same three files.
  Date/Author: 2026-12-20 / agent.

- Decision: share by a visible control (copy icon on the portrait + clickable column), not by right-click alone.
  Rationale: right-click is undiscoverable; users must be able to see that a column can be shared. User decision, 2026-12-20.
  Date/Author: 2026-12-20 / user + agent.

- Decision: no explanatory text line anywhere in the panel (no 「📋 で…コピー」 hint). The interface must explain itself through hover highlight, cursor, a familiar icon, and feedback that shows the result.
  Rationale: user direction — "a good UI should express by themselves how to use that, not by an explanatory text line". Also the global UI-copy rule (no text the layout already says).
  Date/Author: 2026-12-20 / user.

- Decision: keep the table below the figure; make the figure the flexible element that shrinks so the table is always whole.
  Rationale: the user rejected moving the table above the figure ("looks weird") and asked that the table adapt to window size so it is always fully visible.
  Date/Author: 2026-12-20 / user.

- Decision: the copy icon is the generic "two overlapping squares" copy glyph, drawn with egui painter shapes (not an emoji), dim grey at rest, full contrast on column hover.
  Rationale: the overlapping-squares icon is the near-universal "copy" signifier users know from web apps; drawing it as vector shapes avoids depending on whether the loaded Japanese font (Yu Gothic / Meiryo / MS Gothic, `src/gui/mod.rs::setup_fonts`) contains an emoji glyph. 📤 / 「共有」 were rejected because the action copies to the clipboard; it does not open a share sheet.
  Date/Author: 2026-12-20 / agent (user approved the direction).

- Decision: the whole column (its box area, its portrait, its table column) is the click target; the icon marks it but is not the only hit area.
  Rationale: a ~12 px icon is a poor target at small panel widths; the column highlight already shows the target's extent.
  Date/Author: 2026-12-20 / agent.

- Decision: left-click on a column copies that column's card. Right-click on the figure keeps its current behaviour (copy the whole nine-column figure).
  Rationale: the whole-figure right-click copy shipped earlier (`docs/EXECPLAN_IMAGE_COPY_TO_CLIPBOARD.md`) and users may rely on it; if right-click on a column also produced a card, the full figure could no longer be copied at all, because the columns cover the whole plotting area. Confirmed by the user 2026-12-20 ("keep right-click for the full figure").
  Date/Author: 2026-12-20 / agent, confirmed by user.

- Decision: the table's nine data columns are aligned under the figure's nine boxes (same x extents on screen), and its row-label column occupies the width of the figure's y-axis area.
  Rationale: today the table has ten equal columns spanning the panel, so table column k is not under box k. Alignment is what makes "a column" one visual object from box to bottom row, and it lets one hit-test rect per column cover box, portrait and numbers.
  Date/Author: 2026-12-20 / agent.

- Decision: the card uses full numbers with thousands separators (e.g. 1,199,234), not the table's `k` abbreviation; labels are Japanese (最大, Q3, 中央, Q1, 最小, 平均) and the run count reads 「{n} 回」.
  Rationale: the card has room, and its purpose is to be informative to someone without the app. The app's user base reads Japanese; Q1/Q3 are kept in Latin because that is how the game community writes them.
  Date/Author: 2026-12-20 / agent.

- Decision: the table's row order and row names stay as they are (Avg, Med, Max, Min, Q1, Q3). Mode is not shown anywhere.
  Rationale: the user said the current design is fine apart from visibility and asked not to add mode.
  Date/Author: 2026-12-20 / user.

- Decision: out of scope — copying the whole table, a legend on the nine-column figure, mode.
  Rationale: user decisions, 2026-12-20.
  Date/Author: 2026-12-20 / user.


## Outcomes & Retrospective

Achieved. The statistics table is whole at every window size down to 560 × 450, under the figure it belongs to, and a click on any column copies a card that explains itself: portrait, stage, run count, box plot with a histogram of the runs, and the six values by name. No text in the window explains the click. The user accepted the table, the click-to-copy and the card in the release build (issues #10 to #15). 228 tests pass.

Changed on the way. The card's Japanese labels led to embedding the fonts, which changed every chart's text. The card's look changed several times after the user tried it, the histogram last.

Not confirmed one by one. The user accepted the build as a whole; the manual steps listed under Validation and Acceptance, such as a session without `start_page.png`, were not reported separately. They are covered by tests and by rendered frames the agent looked at. The clipboard write itself is only checked by the user's use of it.

Left as it is. Captions and axis titles sit 2 to 6 px high, because plotters has no setting for them. Without a portrait, the three cards of a stage carry nothing that tells them apart (user decision). The CHANGELOG text in Artifacts and Notes waits for the next release.

Lessons.

- Rendered mock-ups made from the user's own data settled the card's layout in one answer; the layouts described in words before them were tried and undone.
- A plot that fits its whole range into a fixed height says little when a few runs lie far out. Looking at real data first (the box covered 18 to 26 % of the range) would have shown that before the first card was built.
- A test that draws text alone and compares it pixel by pixel with the chart found faults that a check for "some ink here" had passed.

## Context and Orientation

This is a Windows desktop app written in Rust. Its GUI uses egui (an immediate-mode GUI library: the whole UI is re-described every frame by plain function calls; a widget call returns a `Response` that says whether it was hovered or clicked this frame) via `eframe` 0.29. Charts are drawn with plotters 0.3 (a Rust plotting library) into an in-memory RGB buffer and uploaded to egui as a texture (a GPU image egui can draw).

The files involved:

`src/gui/mod.rs` — `GuiApp`, the app state, and `update()`, which lays out the window every frame. Around line 1296 it builds the live panel: `egui::SidePanel::right("live_plot_panel")` (resizable, default width 760, minimum 380) containing an `egui::ScrollArea::vertical()` with the heading 「スコア分布（ライブ）」, a small count line 「N 件（除外フラグ M 件）」, the figure image scaled to the panel width with its aspect kept, and then `render::render_live_stats_table`. The scroll area is why Q3 can be off screen. The figure image is built with `.sense(egui::Sense::click())` and passed to `copyable::copy_on_right_click`, which copies the whole figure on right-click. Window sizes: minimum inner size 560 × 450; the expanded default is 1380 × 760.

`src/gui/live_chart.rs` — `LiveChartCache`: holds the figure texture, the `DataSetStats` behind it, the portraits (`ColumnIcons`), and the included/excluded counts. Accessors: `texture()`, `stats()`, `icons()`, `counts()`.

`src/gui/render.rs` — `render_live_stats_table(ui, stats)`: an `egui::Grid` of ten equal-width columns (a label column + nine data columns) filling the panel width, font size `STAT_TABLE_FONT` = 16, values formatted by `abbrev_k` (e.g. 414k). Rows: Avg, Med, Max, Min, Q1, Q3.

`src/gui/copyable.rs` — `copy_on_right_click(ui, response, site, toast, provide)`: on right-click calls `provide()` for `(width, height, rgba)` pixels, writes them to the clipboard through `src/gui/clipboard.rs::copy_rgba_image`, and paints a fading 「📋 コピーしました」 pill over the image. The toast lives in a single `Option<CopyToast>` slot on `GuiApp` (`self.copy_toast`). Clipboard rules are in `docs/adr/0010` (arboard is write-only; never read back with arboard).

`src/analysis/charts.rs` — `render_live_box_plot_rgba(stats, icons) -> (w, h, rgba)`: a 1200-px-wide canvas. The upper 550 px hold the plotters chart, built with `.margin(20).x_label_area_size(10).y_label_area_size(80)` over x range 0.0..9.0 (column k spans k..k+1, box centred at k+0.5, half-width `BOX_HALF_WIDTH` = 0.35). Below the split is the label strip drawn by `draw_column_labels`: each portrait, then the text `S1C1` etc. Boxes are drawn by `draw_nine_boxes` with stage colours `STAGE_COLORS` (stage 1 red, 2 green, 3 blue), median `MEDIAN_COLOR` red, whiskers `WHISKER_COLOR` grey. `ColumnIcons(pub [ColumnIcon; 9])` with `ColumnIcon = (w, h, rgb_bytes)`; raw RGB because plotters links `image` 0.24 while the app uses 0.25.

`src/analysis/statistics.rs` — `DataSetStats { columns: Vec<ColumnStats> }` (nine entries, S1C1 … S3C3) and `ColumnStats { stage, criterion, count, mean, median, mode, min, max, quartile_1, quartile_3, … }`.

Terms used below. A "column" is one of the nine idol slots S1C1 … S3C3 (stage 1–3, criterion 1–3). A "share card" is the single-column image this plan creates. "Hit-testing" means deciding which column the mouse pointer is over from its screen position. "Plotting area" is the rectangle inside a plotters chart where data coordinates map to pixels (excluding margins and axis-label areas).

Build and test (from the repository root, PowerShell or Git Bash):

    GAKUMAS_NO_MANIFEST=1 cargo test        # unit tests, unelevated (see CLAUDE.md § Design Constraints)
    powershell -ExecutionPolicy Bypass -File scripts/build.ps1     # release build; aborts fast if the app is running

The build emits ~30 known warnings; only `error` lines are failures. The app must be tested manually by the user (agent shells have no clipboard access and cannot drive the GUI meaningfully).


## Plan of Work

### Milestone 1 — spike: Japanese text in a plotters bitmap

The card draws Japanese labels with plotters, and today plotters only ever draws Latin text ("Score", "S1C1"). plotters 0.3 with default features renders text through font-kit, which looks fonts up by family name; it does not fall back to another font for missing glyphs, so `"sans-serif"` may resolve to a font without kana/kanji. (Result, see Surprises: such glyphs are silently omitted, not drawn as boxes.) This milestone proves which font specification works before any card code exists.

Add an `#[ignore]`d test in `src/analysis/charts.rs` (`japanese_text_renders_spike`) that draws 「最大 中央値 平均 522 回」 into a small `BitMapBackend` buffer once with `("sans-serif", 24)` and once with `(FontFamily::Name("Yu Gothic"), 24)` (then "Meiryo", "MS Gothic"), saves each to `$TMPDIR`, and asserts that the text area has dark pixels. Look at the PNGs. Record the working family name in the Decision Log. If no family name works, the fallback is plotters' `ab_glyph` feature with `plotters::style::register_font` fed the same `.ttc` bytes `setup_fonts` loads (`C:\Windows\Fonts\YuGothM.ttc`, `meiryo.ttc`, `msgothic.ttc`) — record that switch as a decision too. Result: a known-good way to draw Japanese in a bitmap, with evidence. Delete the spike test once M4's real tests cover Japanese rendering.

### Milestone 1b — embedded chart fonts (done)

Added after M1, when the user chose the fonts. `Cargo.toml` enables plotters' `ab_glyph` in place of `ttf`; `src/analysis/fonts.rs` embeds the four files of `resources/fonts/` (Git LFS) and registers them once per process; each public renderer calls `fonts::register()` first. Use `fonts::TEXT` and `fonts::NUMBER` as the family, never a literal name, and add `fonts::drop_px` to the y of any `draw_text`.

### Milestone 2 — one shared column geometry

Rendering and hit-testing must agree exactly on where each column is, so the geometry must have one source. In `src/analysis/charts.rs` add a pure struct `LiveFigureGeometry` describing, in canvas pixels, the plotting area's x range (left, right), the label-strip top, each portrait's rect, and the canvas size, built by `live_figure_geometry(icons: Option<&ColumnIcons>) -> LiveFigureGeometry` from the same constants `render_live_box_plot_rgba` uses (`LIVE_PLOT_W`, `LIVE_PLOT_SPLIT_Y`, margin 20, y-label area 80, `label_strip_height`). Add `column_x_range(k) -> (f32, f32)` (column k spans `left + k·w/9 .. left + (k+1)·w/9`). Make `render_live_box_plot_rgba` and `draw_column_labels` take their positions from it instead of `chart_left = 80` / `chart_width = 1100`, which fixes the portrait drift recorded in Surprises (portraits move up to ~19 canvas px right, onto their boxes). Confirm the plotting-area claim by asserting, in a test, that `chart.plotting_area().get_pixel_range()` equals the geometry's x range.

Tests: the geometry matches plotters' own plotting area; column ranges tile the plotting area with no gaps; each portrait rect is centred on its box centre (k + 0.5). The existing `render_live_box_plot_rgba` tests keep passing (canvas size unchanged); the existing pixel-probe test that looks for a portrait at a computed x is updated to use the geometry.

### Milestone 3 — the statistics table is always fully visible (done)

Built with a different signature and font rule than described below; see the Decision Log and Interfaces and Dependencies.

Restructure the live panel in `src/gui/mod.rs` so nothing scrolls: remove the `ScrollArea` around the live panel's contents. Lay out top-down: heading, count line, figure, table. The table's height is fixed (seven rows: header + six metrics, at the row height the table font gives); the figure gets the remaining height. Put the arithmetic in a pure function in a new file `src/gui/live_layout.rs`:

    pub struct LiveLayout { pub figure: egui::Rect, pub table: egui::Rect, pub scale: f32 }
    pub fn layout_live_panel(avail: egui::Rect, fig_size: egui::Vec2, table_height: f32) -> LiveLayout

The figure is scaled to `min(avail.width / fig_w, (avail.height − table_height) / fig_h)`, centred horizontally; the table sits directly under the figure, using the figure's horizontal extent. `scale` maps canvas pixels to screen points (used by M5 hit-testing).

Change `render_live_stats_table` to take the screen x ranges of the nine columns (from `charts::column_x_range` × `scale` + figure left) and the label column's range (figure left .. plotting-area left), and place cells in those ranges (`ui.put` per cell, or a Grid with per-column widths) instead of equal widths. The cell font shrinks with the column width so `1199k` fits: a pure `table_font_size(col_width: f32) -> f32` clamped to 11..=16. Below the size where even 11 px does not fit (panel minimum width is 380 px, so a column is about 380 × (1080/1200)/9 ≈ 38 px — check `1199k` at 11 px fits there), keep 11 and let the number clip rather than scroll; record what was measured.

Tests (pure): `layout_live_panel` keeps the table inside `avail` for a sweep of sizes including the window minimum (560 × 450 window → panel about 380 × 350); the figure never overlaps the table; `table_font_size` is monotonic and clamped. Manual: drag the window to its minimum and to a very wide/short shape — Q3 always visible, no scrollbar.

### Milestone 4 — the column share card (done)

Built with the layout and signature in the Decision Log and Interfaces and Dependencies, which differ in places from the text below.

Add `render_column_card_rgba(col: &ColumnStats, label: &str, stage: usize, icon: Option<&ColumnIcon>) -> Result<(u32, u32, Vec<u8>)>` in `src/analysis/charts.rs` (or a new `src/analysis/card.rs` if `charts.rs` passes 1,000 lines — it is at 980). Canvas about 640 × 480, white background. Layout, top-left to bottom-right: the portrait (if any) and the label `S2C3` in bold; under them, one box plot in the column's stage colour, drawn with the same element styles as the nine-box figure (`STAGE_COLORS`, `MEDIAN_COLOR`, `WHISKER_COLOR`) so a reader of both recognises it; to the right of the box, at the height of each element, its name and full value — 最大, Q3, 中央, Q1, 最小 — each joined to its element by a short thin leader line; below, 平均 with its value and the run count 「{count} 回」.

Labels can collide when values are close (for example Q1 and 最小 on a tight distribution). Put label placement in a pure function: `spread_labels(ys: &[f32], min_gap: f32, top: f32, bottom: f32) -> Vec<f32>` that keeps the input order, moves labels apart to at least `min_gap`, stays within `[top, bottom]`, and leaves already-separated labels exactly where they were. The leader line runs from the element's true y to the label's placed y. Draw the names with `fonts::TEXT` and the values and run count with `fonts::NUMBER` (回 is Japanese, so it is drawn separately in `fonts::TEXT`). Number formatting `format_thousands(v: f64) -> String` (rounded, comma-separated) is also pure.

Tests: `spread_labels` (no-op when separated; pushes apart a cluster; respects bounds; keeps order); `format_thousands` (0, 999, 1000, 1199234); the card renders at the expected size with and without a portrait; a pixel probe finds the median colour at the median's y in the box and dark label pixels to its right. Write one rendered card to `$TMPDIR` in an `#[ignore]`d test so a human can look at it; attach the observation to Artifacts.

### Milestone 5 — hover, icon, click, feedback (done)

Built with two click areas and other names than below; see the Decision Log and Interfaces and Dependencies.

New module `src/gui/column_share.rs`, called from the live panel code in `src/gui/mod.rs` after the figure and table are drawn. Given the `LiveLayout`, the `LiveFigureGeometry`, and the pointer position, it computes each column's screen rect — from the figure top down through the bottom of the table, across that column's x range — with a pure `column_at(pos, rects) -> Option<usize>`.

When the pointer is over column k: paint a soft tint (e.g. `Color32` from the stage colour at ~10 % alpha, or a neutral light grey if that reads better in the real UI) over the whole column rect behind nothing else; set the cursor to `egui::CursorIcon::PointingHand`; draw the copy icon at full contrast. At rest, each portrait carries the same icon in dim grey (about 45 % alpha) at its top-right corner (from `LiveFigureGeometry`'s portrait rect × `scale`). The icon is drawn with `painter.rect_stroke` as two overlapping rounded squares, about 12 × 12 points. With no portraits (sessions without `start_page.png`), the icon sits beside the `S1C1` text label instead.

Interaction: allocate one `ui.interact(column_rect, id, Sense::click())` per column. A primary click renders the card (`render_column_card_rgba` with that column's `ColumnStats`, label, stage, portrait), writes it via `clipboard::copy_rgba_image`, and starts feedback. Right-click on the figure is untouched: it still copies the whole figure through `copy_on_right_click` (Decision Log). Because the per-column interact rects overlap the figure image, check that the figure's `secondary_clicked()` still fires — if egui gives the click to the topmost interact only, route right-clicks from the column interacts to the existing whole-figure copy instead.

Feedback: the clicked column's icon is replaced by a ✓ (drawn as a two-segment polyline, green) for 1.5 s; a toast near the column shows a small thumbnail of the card (upload the card's pixels as a texture, drawn at about 160 px wide) with 「コピーしました」 under it, using the same fade envelope as `copyable.rs` (`fade_alpha`, reuse it by making it `pub(super)`). On failure the toast is the existing red 「コピーに失敗しました」 pill and the error is logged. Keep the feedback state on `GuiApp` next to `copy_toast` (a `ColumnCopyFeedback { column, born, thumb: Option<TextureHandle>, ok }`); `TextureHandle` is not `Debug`, which is why it lives on `GuiApp` and not `GuiState`.

Tests: `column_at` (inside, gaps, outside); the ✓ timing uses `fade_alpha`-style pure timing tested like `copyable::tests::fade_alpha_envelope`. Everything visual is manual (M6).

### Milestone 6 — acceptance and release notes

Release-build the app (`scripts/build.ps1`) and hand it to the user for a real-UI check, listing exactly what to try (see Validation). Fold the user's answers into the Decision Log, in particular the open right-click question. Draft the CHANGELOG entry (Japanese summary line, Japanese bullets, `### English`) here in Artifacts for the next release, following the header comment in `CHANGELOG.md`. Then close out (`/close-out`).


## Concrete Steps

From `C:\Work\GitRepos\gakumas-rehearsal-automation` on branch `feature/share-column-card`:

    GAKUMAS_NO_MANIFEST=1 cargo test                                       # after each milestone; all pass
    GAKUMAS_NO_MANIFEST=1 cargo test chart_kinds_preview -- --ignored --nocapture   # renders every chart kind; prints the folder
    powershell -ExecutionPolicy Bypass -File scripts/build.ps1             # M3, M5, M6 release builds

Commit after each milestone's tests pass (small commits, `feat:` / `fix:` / `test:` / `docs:` prefixes, no attribution trailers). Update `Progress` with a timestamp (read the clock with `date -u`) at every stopping point.


## Validation and Acceptance

Automated: `GAKUMAS_NO_MANIFEST=1 cargo test` passes, including the new tests named in M2–M5; each new test is shown failing once with its target broken (invert or remove the guard, watch red, restore).

Manual, in the release build, with a session that has data and a `start_page.png`:

1. With the live plot on, drag the window to its minimum size, then to a wide-and-short shape, then tall-and-narrow. Expected: the table's Q3 row is always visible and no scrollbar appears in the live panel; the figure shrinks instead.
2. Table column k sits directly under box k and portrait k at every size.
3. At rest, each portrait shows a faint copy icon at its corner. Hovering anywhere on a column (box area, portrait, its table cells) highlights the whole column top to bottom, brightens its icon, and shows a pointing-hand cursor. Moving to the next column moves the highlight.
4. Left-clicking a column: the icon turns into a ✓ briefly and a thumbnail of the card appears with 「コピーしました」. Pasting into Paint or Discord shows the card: portrait, `ステージ2`-style label, one box plot with its histogram in the stage colour with 最大 / Q3 / 中央 / Q1 / 最小 and their full values beside the parts, 平均 below them and `n=N` at the top right; no overlapping labels.
5. Right-clicking the figure still copies the whole nine-column figure.
6. A session without `start_page.png`: icons sit beside the text labels; cards render without a portrait.

The user performs 3–6 (the agent's shell has no clipboard; per CLAUDE.md the GUI is tested manually).


## Idempotence and Recovery

All steps are code edits on a feature branch; re-running tests and builds is safe. If the app is running, `scripts/build.ps1` aborts in about a second; close the app or pass `-Kill`. If M1 shows plotters cannot draw Japanese by family name, switch to the `ab_glyph` fallback described there before starting M4. If the overlapping interacts in M5 break the figure's right-click, follow the routing fallback in M5.


## Artifacts and Notes

M1 spike image (`japanese_text_spike.png`, 900 × 420, one row per candidate, 28 px text 「<name>: 最大 中央値 平均 Q1 Q3 522 回」), as observed:

    sans-serif:      Q1 Q3 522                      <- Japanese omitted
    Yu Gothic:       最大 中央値 平均 Q1 Q3 522 回   (thin/light weight)
    Yu Gothic bold:  最大 中央値 平均 Q1 Q3 522 回
    Meiryo:          最大 中央値 平均 Q1 Q3 522 回   (clearest regular weight)
    Meiryo bold:     最大 中央値 平均 Q1 Q3 522 回
    MS Gothic:       最大 中央値 平均 Q1 Q3 522 回   (monospaced, bitmap-like)
    Not A Font:      Q1 Q3 522                      <- silent fallback, Japanese omitted

Cards as rendered by the ignored test `analysis::card::tests::card_preview` (written to the temp directory): the portrait, `ステージ2` and `n=522` on top; the box plot with the histogram beside it on the left in the stage's colour; 最大, Q3, 中央, Q1, 最小 and 平均 with full values in one column on the right, each of the first five joined to its part by a thin line. Where four values coincide, their rows fan out from the one point.

CHANGELOG text for the next release:

    ライブ分布からアイドル1人分の成績を画像でコピーできるようになり、統計の表が常にすべて表示されるようになりました

    - ライブ分布で、アイドルの列をクリックすると、その1人分の成績カード（顔アイコン、箱ひげ図とスコア分布、最大・Q3・中央・Q1・最小・平均、回数 n）が画像としてクリップボードにコピーされます。X や Discord にそのまま貼り付けられます
    - グラフ全体のコピーは、これまでどおり右クリックです
    - ウィンドウの大きさに合わせてグラフが縮み、統計の表（Q3 の行まで）が常に表示されるようになりました。表の各列は、グラフの箱の真下にそろいます
    - グラフの文字を、見やすいフォント（LINE Seed JP、IBM Plex Sans）に変更しました
    - 顔アイコンが箱の中心から少し左にずれていたのを修正しました

    ### English
    - Live panel: clicking an idol's column (box, portrait or table cells) copies a 640 px share card of that column to the clipboard; a copy mark on each label, a column highlight and a thumbnail of the copied card show it. Right-click still copies the whole figure.
    - The live panel no longer scrolls: figure and statistics table are fitted into it together (`live_layout.rs`), and table columns sit under their boxes.
    - Charts are drawn with embedded LINE Seed JP and IBM Plex Sans (SIL OFL 1.1) instead of system fonts.
    - Portraits and labels are centred under their boxes in the live and combined charts.


## Interfaces and Dependencies

No new crates; plotters runs with `ab_glyph` in place of `ttf` (M1b). At the end of the plan these exist:

In `src/analysis/charts.rs`:

    pub struct LiveFigureGeometry { pub width: u32, pub height: u32, pub portraits: Option<[(i32, i32, u32, u32); 9]> }
    pub fn live_figure_geometry(icons: Option<&ColumnIcons>) -> LiveFigureGeometry;
    impl LiveFigureGeometry { pub fn copy_mark(&self, k: usize) -> (f32, f32, f32) }  // centre x, centre y, side
    pub fn column_x_range(k: usize) -> (f32, f32);
    pub(super) fn draw_box(chart, x_center: f64, stage: usize, col_stats: &ColumnStats, strokes: &BoxStrokes) -> Result<()>;

In `src/analysis/card.rs` (label and stage colour come from `ColumnStats`):

    pub fn render_column_card_rgba(col: &ColumnStats, scores: &[u32], icon: Option<&ColumnIcon>) -> anyhow::Result<(u32, u32, Vec<u8>)>;
    fn spread_labels(ys: &[f32], min_gap: f32, top: f32, bottom: f32) -> Vec<f32>;
    fn format_thousands(v: f64) -> String;

In `src/gui/live_layout.rs`:

    pub struct LiveLayout { pub figure: egui::Rect, pub table: egui::Rect, pub scale: f32, pub font: f32 }
    impl LiveLayout { pub fn column(&self, k: usize) -> Rangef; pub fn cell(&self, row: usize, k: Option<usize>) -> Rect; pub fn row(&self, row: usize) -> Rect }
    pub fn layout_live_panel(avail: egui::Rect, figure_px: egui::Vec2) -> LiveLayout;

In `src/gui/column_share.rs`:

    pub struct CardCopy { /* column, born, thumbnail texture (None = failed) */ }
    pub fn show(ui: &Ui, figure: &Response, layout: &LiveLayout, geometry: &LiveFigureGeometry, last: &mut Option<CardCopy>, copy: impl FnOnce(usize) -> anyhow::Result<(u32, u32, Vec<u8>)>);

`src/gui/render.rs::render_live_figure(ui, Option<(TextureId, Vec2, &DataSetStats)>) -> Option<(Response, LiveLayout)>` replaces `render_live_stats_table`: it draws figure and table and returns the figure's response and the layout.

Revision 2026-12-20: added M1b (embedded fonts) after the user chose them from samples, and recorded M2's result. `column_x_range` became a free function because both nine-box charts share it and it does not depend on the portraits.
