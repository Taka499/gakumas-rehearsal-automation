# Capture the rehearsal start page once per session and use its idol portraits as lineup icons

This ExecPlan is a living document. The sections `Progress`, `Surprises & Discoveries`, `Decision Log`, and `Outcomes & Retrospective` must be kept up to date as work proceeds.

This plan must be maintained in accordance with `docs/PLANS.md` (read it in full before implementing). That file defines what a good ExecPlan is; this file is one such plan and must keep all of its required sections current.


## Purpose / Big Picture

The rehearsal automation repeatedly plays a "rehearsal" in the game `gakumas.exe`, screenshots the result page, OCRs the nine per-idol scores (three stages × three idol slots), and records them to `output/<session>/results.csv`. Everywhere the tool shows those nine columns — the live nine-box distribution figure in the GUI's right side panel and the final combined box-plot image `output/<session>/charts/chart_combined.png` (the exact file name is whatever `generate_combined_box_plot` in `src/analysis/charts.rs` writes today; keep it) — the columns are labelled only by position: `S1C1 … S3C3`, meaning "stage 1, character slot 1". The user has to remember which idol sits in which slot.

The game's rehearsal **start page** — the screen with the orange 開始する (Start) button that the automation already waits for before every run; `temp/sample_start_page.png` is a 721×1281 reference capture — shows all nine idols as clean square portraits, one per slot, in three rows of three, with no medal or bonus badge drawn over them. After this change:

1. The automation captures that page **once per automation invocation**, on the first iteration, right after the Start button is detected and before it is clicked, and saves it as `output/<session>/start_page.png`. A fresh series, a resumed series (続行) and an extended series (追加実行) each capture once.
2. The live nine-box figure and the final combined box-plot image label each column with the idol's portrait cropped from that saved page, with the old `S1C1` text kept in small type beneath the portrait.
3. The resume picker (the "中断したセッションを再開" list in the idle panel) shows a strip of the nine portraits next to each interrupted session, so the user can see which lineup they would be continuing.
4. When a series is resumed or extended and the session already has a `start_page.png`, the freshly captured page is compared portrait-by-portrait with the saved one. If any portrait differs, the automation **stops before clicking anything**, reports 「編成が前回のセッションと異なります」 (the lineup differs from the previous session), and leaves the session exactly as resumable/extendable as it was. There is no override; the user starts a new series instead.

You will know it works when: you start a fresh 3-run series from the idle panel, and after the first run begins a `start_page.png` appears in the new session folder; the side panel figure shows nine faces above small `S1C1…S3C3` labels instead of text alone; after the series finishes, the combined chart PNG in `charts/` shows the same faces; if you then abort a second series after one run, the resume picker lists it with a nine-face strip; pressing ▶ 再開 with the game showing the same unit continues normally; changing the unit in the game (ユニット編成) and pressing ▶ 再開 again stops immediately with the Japanese message above and no run is added to the CSV.

Terms used throughout. A **session** is one folder `output/YYYYMMDD_HHMMSS/` holding `screenshots/`, `results.csv`, `session.log`, `charts/`, `run-meta.json` and, after this plan, `start_page.png`. A **slot** is one of the nine idol positions, indexed stage 0..2 × column 0..2, and is written `S{stage+1}C{col+1}`. A **relative rect** (`RelativeRect` in `src/automation/config.rs`) is a rectangle expressed as fractions 0.0–1.0 of the game window's client width and height, so the same numbers work at any window size. A **lineup** is the ordered set of nine idols currently placed in the nine slots.


## Progress

- [x] (2026-09-16) Design interview held; decisions recorded in the Decision Log; this plan drafted. Icon-slot geometry measured from `temp/sample_start_page.png` (see Artifacts and Notes).
- [x] (2026-09-16) M1 — `src/automation/lineup.rs` (crop/distance/compare/save/load, `slot_name`), `icon_regions` + `lineup_match_threshold` in `AutomationConfig` and `config.json`; 5 unit tests pass (suite 161 passed); `lineup_icons_dump` wrote nine clean crops to `temp/lineup_icons/` (visually confirmed, no clipped borders) and produced the calibration table below; threshold set to 20.
- [x] (2026-09-16) M2 — `GameOps::capture_start_page` (LiveGame: settle-and-retry capture), `LineupVerdict`/`LineupGate` in `state.rs`, gate consulted once per invocation in the `ClickingStart` arm before any click, `lineup_mismatch` flag; `FileLineupGate` in `lineup.rs`; `runner.rs` reads `prior_total` before the pre-thread meta write and restores it in the final meta write + outcome on mismatch. Tests: `lineup_gate_runs_once_per_invocation_on_match`, `lineup_mismatch_stops_before_any_click`, `file_gate_saves_then_matches_then_rejects_without_overwriting`; suite 164 passed.
- [x] (2026-09-16) M3 — `ColumnIcons` + shared `draw_column_labels`/`label_strip_height` in `charts.rs`; `render_live_box_plot_rgba` and `generate_combined_box_plot` take `Option<&ColumnIcons>` (strip grows to fit portraits; text-only path unchanged); `lineup::column_icons_from_page`/`column_icons_for_session`; `LiveChartCache` reloads icons per session (`refresh_icons`) and the right-click copy renders with the same icons; `generate_analysis_for_session` passes the session's icons. Tests `render_live_box_plot_with_icons_grows_label_strip_and_paints_them`, `column_icons_scale_to_target_height_and_strip_alpha`; suite 166 passed. Previews `temp/live_box_plot_preview_icons.png` and `temp/chart_combined_preview_icons.png` visually confirmed (nine faces centred under boxes, small labels beneath).
- [x] (2026-09-16) M4 — `src/gui/resume_icons.rs` (`ResumeIconCache`: per-session portrait textures synced every frame from `resumable_sessions`, cleared on rescan; `draw_strip`), threaded read-only through `render_control_panel → render_idle → render_resume_section`; each picker row shows the nine 28 px portraits before the name/count, nothing for legacy sessions. Suite 166 passed.
- [x] (2026-09-16) M4 fix — the live figure takes its portraits from `GuiState::latest_session_path` (the session the figure is seeded from: newest on launch, running one during a run), not from runner progress, which is empty before the first run of a launch.
- [x] (2026-09-21) M5 — Manual acceptance against the live game passed: Taka499 ran the Validation and Acceptance script on the release build of `feature/lineup-icons` and reported "All green" (fresh capture, same-lineup resume, changed-lineup block). CHANGELOG entry is written during the release procedure per the CHANGELOG header ("No Unreleased section"); the drafted text is in Artifacts and Notes.

- [x] (2026-09-21) PLAN COMPLETE — closed out (retrospective written, CLAUDE.md snapshot updated, no ADRs: nothing passed the three-gate test). This document is immutable history from here on; corrections go to ADRs and `CLAUDE.md`.

Use timestamps (UTC) as steps complete, e.g. `- [x] (2026-09-16 14:00Z) M1 done`.


## Surprises & Discoveries

- Observation: the bonus-badge OCR misreads that motivated this discussion (7 of 18 stages wrong or `None` on the 2026-09-16 fixtures) come from the top ~20 px of the neighbouring idol cards falling inside the wide bonus crop (x 0.28–0.73 of the window). Knowing the card art does not help remove it; the direct fix is to locate the white badge pill and crop to it. That fix is out of scope for this plan and is tracked separately.
  Evidence: `temp/updated_ocr_samples/gakumas_20260916_*.png`; `src/automation/config.rs::default_bonus_regions`.
- Observation: on the result page the idol in each slot is fixed by unit position; only the rank medals (1/2/3) and the bonus badge move between runs. So slot order on the result page and the start page is the same, and `S1C1` on both refers to the same idol.
  Evidence: `temp/updated_ocr_samples/gakumas_20260916_144043.png` vs `..._144402.png` — same faces per slot, medals differ.
- Observation: `start_automation_inner` in `src/automation/runner.rs` writes `run-meta.json` with the (possibly bumped) `total` **before** spawning the automation thread, and `run_automation_loop` rewrites it with `total: max_iterations` when the loop ends. A lineup mismatch detected inside the thread therefore has to restore the pre-invocation total explicitly, or an extended session would look "interrupted" with an inflated total.
  Evidence: `runner.rs` lines ~311–321 (`write_meta` before `thread::spawn`) and ~455–470 (final `write_meta`).
- Observation: plotters 0.3.7 depends on `image` 0.24 while the app uses `image` 0.25, so plotters' `BitMapElement::from((pos, DynamicImage))` cannot take the app's images.
  Evidence: `Cargo.lock` — `plotters 0.3.7` → `image 0.24.9`; app → `image 0.25.9`.


## Decision Log

- Decision: The idol portraits come from the rehearsal **start page** (`temp/sample_start_page.png` is the reference sample), not from the loading page and not from the result page.
  Rationale: The result page draws a rank medal over the bottom-left of every card and the bonus badge over the top of one card per stage, so its portraits are never clean. The loading page was the original proposal because its icons are pure, but it would need a new capture point mid-run, and pixel-exact icons were only required by the discarded "mask the bonus crop" use (next entry). The start page has clean, medal-free portraits for all nine slots, and the automation already polls it before every run (`wait_for_start_page` in `src/automation/detection.rs`), so a full-frame capture at the moment the Start button is detected needs no new state in the state machine — only one extra operation on the `GameOps` trait, performed on the first iteration of each `start_automation_inner` invocation. The start page additionally shows each stage's 総合力 figure, which the result page repeats, giving a possible future numeric lineup cross-check at no cost.
  Date/Author: 2026-09-16 / Taka499 (design interview).

- Decision: The originally proposed third use — using the icons to remove card-art noise from the bonus-badge OCR crop — is dropped from this plan.
  Rationale: The noise is neighbouring card art inside the badge crop's y-band. Removing it via the icons would require pixel-exact subtraction that breaks on the medal, on the badge itself, and on any scale difference. Per `docs/adr/0006` the bonus is only a cross-check, so no stored score is affected. The proper fix is a badge-pill-locating crop in the OCR pipeline, independent of this feature.
  Date/Author: 2026-09-16 / Taka499.

- Decision: Persist the **full start-page capture once per session** as `output/<session>/start_page.png`; derive the nine icon crops at display time from relative-rect regions in config. Do not store nine pre-cropped icon files. The ~1 MB extra per session folder is accepted.
  Rationale: Icon boxes can be recalibrated later without recapturing; the lineup fingerprint can be recomputed if the comparison method changes; and the 総合力 figures on the page stay available. Nine cropped PNGs would lock in today's geometry and discard the rest of the page.
  Date/Author: 2026-09-16 / Taka499.

- Decision: On resume (続行) or extend (追加実行) of a session that has a saved `start_page.png`, the freshly captured start page is compared icon by icon against the saved one **before any click is sent**. A mismatch **blocks**: the run enters the Error state with a Japanese message (「編成が前回のセッションと異なります」), the previous `total` in `run-meta.json` is restored so the session's resume status is unchanged, and nothing else is written. There is no "continue anyway" override; the escape hatch is to start a new series. Sessions predating this feature (no `start_page.png`) capture the page on resume, store it as the baseline, and skip the check.
  Rationale: A mixed-lineup series silently corrupts the score distribution, which is the whole product; blocking is the only safe default, and a fresh series is always available. The check must live in the automation thread right after `wait_for_start_page` succeeds on the first iteration (not synchronously in `start_automation_inner`), because at start time the game may still be on a result page; and because `start_automation_inner` writes the bumped `total` to `run-meta.json` before spawning the thread, a failed check must undo that write.
  Date/Author: 2026-09-16 / Taka499.

- Decision: Lineup comparison = per-icon mean absolute RGB difference of the nine crops after downscaling each to a small fixed size (16×16), all nine must fall under `lineup_match_threshold` (config, default set from the M1 calibration table). The existing grayscale Bhattacharyya histogram matcher (`src/automation/detection.rs::histogram_similarity`) is not reused for this.
  Rationale: The histogram matcher was built to tell a dimmed button from a lit one; two different idol portraits can share a grayscale histogram. A downscaled pixel difference is cheap, deterministic, and measurable against real samples. No OCR is involved.
  Date/Author: 2026-09-16 / agent recommendation, accepted by Taka499.

- Decision: Surfaces in this version: (1) the live nine-box figure's column labels, (2) the final combined box-plot PNG in `charts/`, (3) a nine-icon strip per session in the resume picker. In (1) and (2) the icon replaces the `S1C1` label with the text kept in small type beneath it. Excluded: the nine per-column chart PNGs, the live stats table header, the review window. Every surface falls back to today's text labels when a session has no `start_page.png`.
  Rationale: (1) and (2) are the "prettier live and final result" the feature is for; (3) is where the lineup fingerprint pays off visually at near-zero extra cost once cropping exists. The excluded surfaces each need their own layout work for little gain. The `s1c1` text stays because the CSV header and review window still use it.
  Date/Author: 2026-09-16 / Taka499.

- Decision (implementation): icon slot geometry is a config field `icon_regions: [RelativeRect; 9]` with defaults measured from `temp/sample_start_page.png` (Artifacts and Notes), serialized with `#[serde(default)]` like `bonus_regions`. No calibration-wizard step is added.
  Rationale: The game lays the start page out at fixed proportions, so relative rects work at any window size exactly as the OCR regions do; a wizard step for nine boxes is heavy for a purely cosmetic surface, and the config file remains the escape hatch.
  Date/Author: 2026-09-16 / agent.

- Decision (implementation): the start page is captured with a short settle: capture, wait 200 ms, capture again, and accept only when the two captures' nine icons are within a tiny distance (2.0) of each other; retry up to 5 times, then accept the last capture anyway (logged). The settle lives inside `LiveGame::capture_start_page`, not in the state machine, so `AutomationContext` calls `capture_start_page` exactly once and the mock needs no timing.
  Rationale: `wait_for_start_page` returns as soon as the Start button region matches its reference; the portraits may still be fading or sliding in at that instant. A stability check costs under a second once per invocation and avoids saving a half-faded baseline that would fail every later comparison.
  Date/Author: 2026-09-16 / agent.

- Decision (implementation): icons are handed to plotters as raw RGB buffers (`BitMapElement::with_owned_buffer`), never as `DynamicImage` values.
  Rationale: plotters 0.3.7 links `image` 0.24 while the app uses `image` 0.25; the two `DynamicImage` types are incompatible.
  Date/Author: 2026-09-16 / agent.

- Decision (implementation): the lineup check is injected into the state machine as a small trait `LineupGate` owned by `AutomationContext`, with a file-backed production implementation and a scripted mock in tests, mirroring how `GameOps` already isolates the Win32 side.
  Rationale: keeps `state.rs` testable without a filesystem or window, and keeps file naming/comparison logic in one module (`lineup.rs`).
  Date/Author: 2026-09-16 / agent.


## Outcomes & Retrospective

Closed out 2026-09-21. All four user-visible outcomes in the Purpose section shipped on `feature/lineup-icons` and were confirmed by the user against the live game: `start_page.png` is captured once per invocation before the first click; the live nine-box figure and `charts/chart_combined.png` label columns with the idol portraits (small `S1C1` text kept beneath, text-only fallback for sessions without the file); the resume picker shows a nine-portrait strip per session; and resume/extend with a changed lineup stops before any click with 「編成が前回のセッションと異なります」 while leaving `run-meta.json`'s `total` as it was. Unit suite went from 156 to 166 passing tests.

What remains, deliberately outside this plan: (1) the bonus-badge OCR noise that started the discussion is untouched — the fix is a badge-pill-locating crop in `src/ocr/`, and per `docs/adr/0006` the bonus is only a cross-check so nothing stored is wrong meanwhile; (2) the CHANGELOG entry is drafted in Artifacts and Notes and is pasted during the release procedure, because `CHANGELOG.md` forbids an Unreleased section; (3) the excluded surfaces (per-column chart PNGs, live stats table header, review window) still use text labels; (4) the start page's per-stage 総合力 figures remain an unused numeric cross-check.

Lessons. The design interview removed a third of the original idea before any code existed: the "use icons to clean the bonus crop" use case did not follow from having icons, and dropping it is what freed the icon source from needing pixel-exact geometry, which in turn made the start page (no new state-machine state) the obvious source. Reading `runner.rs` during the interview, not during implementation, surfaced the one real trap — the bumped `total` is written before the automation thread starts, so a late refusal must restore it. Calibrating the match threshold from a cross-slot distance matrix on a single sample page (same-idol jitter ≤ 6.3 vs different idols ≥ 33.7) gave a defensible default without needing a second lineup; its caveat (two similar card arts of one idol) is recorded next to the table. No decision here passed the ADR three-gate test: the no-override block, the full-page baseline, and the comparison metric are all cheap to change.


## Context and Orientation

The app is a Rust (2024 edition) Windows program. Everything relevant to this plan lives under `src/`:

`src/automation/state.rs` holds the automation **state machine**: an enum `AutomationState` (`Idle → WaitingForStartPage → ClickingStart → WaitingForLoading → ClickingSkip → WaitingForResult → Capturing → ClickingEnd → CheckingLoop → …`) driven by `AutomationContext<G: GameOps>::step()`. `GameOps` is a trait that isolates everything touching the real game window (clicks, waits, captures); the production implementation is `LiveGame`, and the tests at the bottom of the file use a `MockGame` that records calls. `AutomationContext` knows `start_iteration` (1 for a fresh series, `completed+1` for resume/extend), `current_iteration`, `max_iterations`, and the `screenshot_dir` (which is `<session>/screenshots`, so `<session>` is its parent).

`src/automation/runner.rs` builds sessions. `start_automation`, `resume_automation`, `extend_automation` all delegate to `start_automation_inner(iterations, start_iteration, existing_session)`, which finds the game window, creates or reuses the session folder, writes `run-meta.json` (`total`, `completed`, `status`) via `src/automation/session_meta.rs::write_meta`, then spawns a thread running `run_automation_loop`, which creates `LiveGame`, an `AutomationContext`, steps it until it stops, and finally rewrites `run-meta.json` with the outcome and publishes an `AutomationOutcome` to the GUI through `progress_update`.

`src/automation/detection.rs::wait_for_start_page` polls the Start-button region of the window and returns when its grayscale histogram matches the reference `resources/template/rehearsal/start_button_ref.png`. `src/capture/` provides `capture_gakumas_to_buffer(hwnd) -> ImageBuffer<Rgba<u8>, Vec<u8>>` (full client area) — this is what `LiveGame::capture_result` already calls.

`src/automation/config.rs` holds `AutomationConfig`, loaded from `config.json` next to the exe with serde defaults for every field; regions are `RelativeRect { x, y, width, height }` fractions. `src/ocr/preprocess.rs::crop_region(img, &RelativeRect)` crops an RGBA image by a relative rect and is reusable here.

`src/analysis/charts.rs` renders with the `plotters` crate. `generate_combined_box_plot` writes the on-disk nine-box PNG and draws the `S1C1…` labels manually into a `lower` drawing area under the chart. `render_live_box_plot_rgba(stats)` renders the same nine boxes into an in-memory RGB buffer (`LIVE_PLOT_W`×`LIVE_PLOT_H`, split at `LIVE_PLOT_SPLIT_Y`) and returns RGBA bytes for egui. Both compute each column's centre x as `chart_left + idx*chart_width/9 + box_width/2`. `draw_nine_boxes` is shared.

`src/gui/live_chart.rs` (`LiveChart::update`) re-renders that figure into an egui texture whenever the live score count changes. `src/gui/render.rs::render_resume_section` draws the resume picker: one row per `ResumableSession` (`path`, `total`, `completed`) with ▶ 再開 / 非表示 buttons. Progress state (`get_progress().session_path`) tells the GUI which session folder the current/last run uses.

`CHANGELOG.md` at the repo root is embedded into the app and shown in the 更新履歴 window; its header comment explains the bilingual entry format. Add an entry for this feature under the next unreleased version.

Build/test commands (PowerShell, repo root): `cargo check 2>&1 | Select-String "^error"` for real errors (about 30 warnings are expected); `$env:GAKUMAS_NO_MANIFEST=1; cargo test` to run unit tests unelevated; `powershell -ExecutionPolicy Bypass -File scripts/build.ps1` for a guarded release build (aborts if the app is running).


## Plan of Work

### M1 — lineup module and config

Create `src/automation/lineup.rs` and register it in `src/automation/mod.rs`. It owns:

- `pub const START_PAGE_FILENAME: &str = "start_page.png";`
- `pub fn start_page_path(session_dir: &Path) -> PathBuf`, `pub fn save_start_page(session_dir, &ImageBuffer<Rgba<u8>, Vec<u8>>) -> Result<()>`, `pub fn load_start_page(session_dir) -> Option<ImageBuffer<Rgba<u8>, Vec<u8>>>` (None when missing or unreadable, logged).
- `pub type Icon = ImageBuffer<Rgba<u8>, Vec<u8>>;` and `pub fn crop_icons(page: &Icon, regions: &[RelativeRect; 9]) -> [Icon; 9]` using `crate::ocr::preprocess::crop_region`. Slot order is row-major: index `stage*3 + col`, matching `S{stage+1}C{col+1}` and the CSV column order.
- `pub fn icon_distance(a: &Icon, b: &Icon) -> f32`: resize both to 16×16 with `image::imageops::resize(…, FilterType::Triangle)`, then mean absolute difference over R,G,B (0.0–255.0). Alpha ignored.
- `pub struct LineupComparison { pub distances: [f32; 9], pub max_distance: f32, pub matched: bool }` and `pub fn compare_lineups(saved: &Icon, fresh: &Icon, regions, threshold: f32) -> LineupComparison` (matched iff every distance < threshold).

In `src/automation/config.rs` add `#[serde(default = "default_icon_regions")] pub icon_regions: [RelativeRect; 9]` and `#[serde(default = "default_lineup_match_threshold")] pub lineup_match_threshold: f32`, with the defaults from Artifacts and Notes (threshold filled in from the calibration below). Add both to the checked-in sample `config.json` if one exists in the repo (check `git ls-files config.json`; if it is not tracked, skip).

Tests (in `lineup.rs`, `#[cfg(test)]`): row-major index mapping; `icon_distance` of an image with itself is 0 and of a black vs white 16×16 is 255; `compare_lineups` matched/unmatched with synthetic images. One `#[ignore]`d test `lineup_icons_dump` loads `temp/sample_start_page.png`, writes the nine crops to `temp/lineup_icons/s{stage}c{col}.png`, and prints the 9×9 cross-distance matrix between all slots on that page (diagonal ≈ 0 = "same idol"; off-diagonal = "different idols"). Also print the distance between each crop and a copy shifted by 1 px and one re-encoded through JPEG quality 85 to emulate capture jitter ("same idol, different capture"). Choose `lineup_match_threshold` roughly midway between the largest "same" and the smallest "different" value, and record the table in Artifacts and Notes.

### M2 — capture, gate, and meta restore

Extend `GameOps` in `src/automation/state.rs` with `fn capture_start_page(&mut self) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>>`. `LiveGame` implements it as `capture_gakumas_to_buffer(self.hwnd)`; `MockGame` returns a scripted image (a 9×3 solid colour test image is enough) and records the call.

Add to `state.rs`:

    pub enum LineupVerdict { Saved, Matched, Mismatch(String) }
    pub trait LineupGate {
        /// Called once per invocation with the settled start-page capture.
        fn check(&mut self, page: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> LineupVerdict;
    }

`AutomationContext` gains a `gate: Box<dyn LineupGate>` field (constructor parameter) and a `pub lineup_mismatch: bool`. In the `ClickingStart` arm, **before** `click_start`, when `self.current_iteration == self.start_iteration` (first iteration of this invocation): perform the settle capture (two `capture_start_page` calls 200 ms apart via a `settle` helper that compares them with `icon_distance` on the nine regions and retries up to 5 times — in tests the mock returns identical images so it settles first try), then call `gate.check`. `Saved`/`Matched` → log and continue to `click_start`. `Mismatch(msg)` → set `self.lineup_mismatch = true`, `self.state = Error(msg)`, return `Ok(false)` without clicking.

In `src/automation/lineup.rs` implement the production gate:

    pub struct FileLineupGate { session_dir: PathBuf, regions: [RelativeRect; 9], threshold: f32 }
    impl LineupGate for FileLineupGate { … }

`check`: if `load_start_page` is None → `save_start_page`, return `Saved`. Else `compare_lineups`; matched → `Matched` (log max distance); else → `Mismatch("編成が前回のセッションと異なります".into())` and also log the per-slot distances to the session log so the user can see which slots differed. Never overwrite an existing `start_page.png`.

In `runner.rs`: in `start_automation_inner`, read the existing meta **before** the pre-thread `write_meta` and capture `prior_total: Option<u32>` (None for fresh). Pass it and the config into `run_automation_loop`; construct `FileLineupGate` from `screenshot_dir.parent()`, `config.icon_regions`, `config.lineup_match_threshold`. In the final outcome handling, when `ctx.lineup_mismatch` is true use `prior_total.unwrap_or(max_iterations)` as `total` for both the final `write_meta` and the `AutomationOutcome::Error`, so the session's on-disk state and the GUI message match the pre-invocation state.

Tests in `state.rs`'s mock module: (a) fresh run with a gate returning `Saved` → `click_start` called, `capture_start_page` called exactly once across a 2-iteration run; (b) gate returning `Matched` → same; (c) gate returning `Mismatch` → state is `Error` with the message, `lineup_mismatch` is true, `click_start` never called, `completed_iterations` unchanged. A test in `lineup.rs` for `FileLineupGate` using a temp dir: first `check` saves the file and returns `Saved`; second `check` with the same image returns `Matched`; with a recoloured image returns `Mismatch` and the file is untouched.

### M3 — icons in the live figure and the final combined chart

In `src/analysis/charts.rs` add `pub struct ColumnIcons(pub [ (u32, u32, Vec<u8>); 9 ])` — width, height, raw **RGB** bytes per slot — and a helper `pub fn column_icons_from_page(page: &Icon, regions, target_h: u32) -> ColumnIcons` in `lineup.rs` that crops, resizes to `target_h` keeping aspect, and strips alpha. Change `render_live_box_plot_rgba(stats)` to `render_live_box_plot_rgba(stats, icons: Option<&ColumnIcons>)` and `generate_combined_box_plot(…)` likewise (find its callers with grep and pass `None` where no session page exists). When `icons` is `Some`, grow the label strip (`LIVE_PLOT_H`/`LIVE_PLOT_SPLIT_Y` and the combined chart's `split_vertically(650)`) by the icon height plus padding, draw each icon centred under its column with `BitMapElement::with_owned_buffer((x, y), (w, h), rgb)` on the `lower` area, and draw the `S1C1` text in a smaller font beneath it. When `None`, draw exactly today's labels.

In `src/gui/live_chart.rs`, cache `Option<ColumnIcons>` keyed by the current session path (from `get_progress().session_path`): reload when the path changes or when the texture is invalidated, and pass it to the renderer. In the post-run analysis path (`generate_analysis_for_session` or whatever function writes `charts/` — find it via `grep -n generate_combined_box_plot src/`), load the session's `start_page.png` and pass icons.

Update the `#[ignore]`d `live_box_plot_preview` test to also render a variant with icons from the sample page into `temp/live_box_plot_preview_icons.png` for visual checking.

### M4 — resume picker strip

`render_resume_section` currently builds one text row per session. Add to `GuiApp` a cache `HashMap<PathBuf, Option<[egui::TextureHandle; 9]>>` filled in `update()` (not in the render fn, which has no `ctx` guarantee) for every `ResumableSession` path missing from the cache: load `start_page.png`, crop nine icons at ~28 px height, upload as textures; `None` when the file is absent. Pass the cache into `render_resume_section` and draw the nine textures in a `ui.horizontal` before the text label, or nothing when `None`. Clear entries for paths no longer listed when the list is refreshed.

### M5 — changelog and acceptance

Add a `CHANGELOG.md` entry (Japanese + English, per the file's header comment) describing the three visible changes and the blocking rule. Then run the manual acceptance in Validation and Acceptance against the live game, recording results in Progress.


## Concrete Steps

All commands from the repo root `C:\Work\GitRepos\gakumas-rehearsal-automation` in PowerShell.

Check compile errors only (warnings are expected):

    cargo check 2>&1 | Select-String "^error"

Run unit tests unelevated:

    $env:GAKUMAS_NO_MANIFEST=1; cargo test 2>&1 | Select-String "test result"

Expected: every line reads `test result: ok.`; the total passing count rises from today's baseline (run once before starting to record it) by the new tests in M1–M3.

Dump the nine icon crops and the calibration table (M1):

    $env:GAKUMAS_NO_MANIFEST=1; cargo test lineup_icons_dump -- --ignored --nocapture

Expected: nine PNGs under `temp/lineup_icons/`, each a clean face; the printed matrix has near-zero diagonal and clearly larger off-diagonal values.

Render the icon-labelled preview (M3):

    $env:GAKUMAS_NO_MANIFEST=1; cargo test live_box_plot_preview -- --ignored

Expected: `temp/live_box_plot_preview_icons.png` shows nine faces above small `S1C1…` labels.

Guarded release build for manual acceptance:

    powershell -ExecutionPolicy Bypass -File scripts/build.ps1 -Kill


## Validation and Acceptance

Automated: the tests named in M1–M3 fail before their milestone and pass after; the full suite passes.

Manual, against the live game (only a human at the machine can do this):

1. Fresh series. Game on the rehearsal start page. Idle panel → 3 runs → 開始. Expect `output/<new>/start_page.png` to exist within a few seconds of starting, before the first result screenshot; the session log contains a line like `Lineup: start page saved (…)`. The side panel figure shows nine faces with small `S1C1…` beneath. After completion `charts/` contains the combined chart with the same faces.
2. Same-lineup resume. Start a 5-run series, abort (Ctrl+Shift+Q) after 1–2 runs. The resume picker lists the session with a nine-face strip. Return the game to the start page, press ▶ 再開. Expect the log line `Lineup: matched (max distance …)` and the remaining runs to proceed; `start_page.png` is unchanged (same mtime).
3. Changed-lineup resume. Abort another series after 1 run, then in the game change one idol via ユニット編成 and return to the start page. Press ▶ 再開. Expect the automation to stop immediately with 「編成が前回のセッションと異なります」, no click sent (the game stays on the start page), no new row in `results.csv`, no new screenshot, `run-meta.json` `total` unchanged, and the session still listed in the resume picker.
4. Changed-lineup extend. Finish a short series, change the lineup, press 追加実行 with e.g. 100. Expect the same block; `run-meta.json` `total` is back to the finished series' total and the session still offers 追加実行.
5. Legacy session. Pick a session folder from before this feature (no `start_page.png`) that is resumable; resume it with any lineup. Expect it to proceed and to gain a `start_page.png`.
6. Text fallback. Open the charts of a legacy session (再解析 / chart regeneration path, if present) — labels are text only, no crash.


## Idempotence and Recovery

All code changes are additive behind `Option`/fallback paths; sessions without `start_page.png` behave exactly as today. `start_page.png` is written once and never overwritten by the app; deleting it simply makes the next resume re-capture a baseline. `icon_regions` and `lineup_match_threshold` gain serde defaults, so existing `config.json` files load unchanged. If a mismatch block leaves `run-meta.json` inconsistent (should not happen — the restore is in the same final write the loop already performs), `completed` is anyway recomputed from screenshots per `docs/adr/0008`, and `total` can be hand-edited. The `temp/lineup_icons/` and preview PNG outputs are scratch and gitignored under `temp/`.


## Artifacts and Notes

Icon slot geometry measured on `temp/sample_start_page.png` (721×1281 px) by finding the card rectangles against the blue background. Card boxes (outer border, px): columns x = 314–404, 410–500, 506–596; rows y = 559–676 (stage 1), 731–848 (stage 2), 906–1024 (stage 3). Insetting 4 px to skip the rounded border gives the default regions, as fractions of 721 and 1281:

    fn default_icon_regions() -> [RelativeRect; 9] {
        // row-major: stage 1 cols 1..3, stage 2 cols 1..3, stage 3 cols 1..3
        const XS: [f32; 3] = [0.441, 0.574, 0.707];   // 318, 414, 510 px
        const YS: [f32; 3] = [0.4395, 0.5738, 0.7104]; // 563, 735, 910 px
        const W: f32 = 0.114;                          // 82 px
        const H: f32 = 0.085;                          // 109 px
        …
    }

(Verify visually with the `lineup_icons_dump` test before trusting these; adjust and record here if any crop clips a border.)

Calibration table for `lineup_match_threshold` (M1, `lineup_icons_dump` on `temp/sample_start_page.png`, default regions; distance = mean |ΔRGB| over a 16×16 downscale):

    cross-slot distances (row=saved slot, col=fresh slot):
            S1C1  S1C2  S1C3  S2C1  S2C2  S2C3  S3C1  S3C2  S3C3
      S1C1   0.0  45.9  57.3  59.7  49.6  42.5  56.5  51.5  49.9
      S1C2  45.9   0.0  54.8  47.2  42.1  37.8  60.7  37.5  49.6
      S1C3  57.3  54.8   0.0  84.6  37.3  37.3  77.2  42.6  39.4
      S2C1  59.7  47.2  84.6   0.0  59.8  61.3  57.6  56.3  65.5
      S2C2  49.6  42.1  37.3  59.8   0.0  33.7  62.1  33.8  38.7
      S2C3  42.5  37.8  37.3  61.3  33.7   0.0  49.0  38.6  34.1
      S3C1  56.5  60.7  77.2  57.6  62.1  49.0   0.0  65.4  60.4
      S3C2  51.5  37.5  42.6  56.3  33.8  38.6  65.4   0.0  41.8
      S3C3  49.9  49.6  39.4  65.5  38.7  34.1  60.4  41.8   0.0
    same-slot jitter: 1px shift max 6.3   jpeg re-encode max 0.6
    min different-idol distance 33.7

Same idol under capture jitter stays under ~6; the closest two different portraits on this page are 33.7 apart. `lineup_match_threshold` defaults to 20.0 (midway). Caveat: this is nine idols from one unit; two very similar card arts of the same idol could land closer — if a false "mismatch"/"match" is ever observed in the field, re-run the dump on that page and adjust.


Drafted CHANGELOG entry for the release that ships this plan (paste under the new version heading; the first line doubles as the update hover hint):

    ライブ分布と結果グラフにアイドルの顔アイコンを表示、編成が変わったセッションの再開を防止

    - リハーサル開始画面を各セッションで1回撮影し（start_page.png）、ライブ分布グラフと結果の総合ボックスプロットの列ラベルにアイドルの顔アイコンを表示するようになりました（S1C1 などの表記は小さく残ります）
    - 「中断したセッションを再開」の一覧に、各セッションの9人の顔アイコンを表示するようになりました
    - 再開・追加実行のとき、ゲームの編成が前回と異なる場合は、クリックを行う前に「編成が前回のセッションと異なります」と表示して停止するようになりました（別の編成で計測する場合は新しいセッションを開始してください）

    ### English
    - Each automation invocation captures the rehearsal start page once (first iteration, before the Start click) and saves it as `<session>/start_page.png`; the nine idol portraits cropped from it (`icon_regions` in config) label the live nine-box figure and the combined box-plot PNG, with the `S1C1` text kept small beneath. Sessions without the file keep text labels.
    - Resume picker shows each session's nine-portrait strip.
    - Resume/extend compares the fresh start page with the saved one slot by slot (mean |ΔRGB| over a 16×16 downscale, threshold `lineup_match_threshold` = 20); a mismatch stops before any click with 「編成が前回のセッションと異なります」 and restores the session's previous `total` in `run-meta.json`. No override; start a new series instead.


## Interfaces and Dependencies

No new crates. `image` 0.25 (`imageops::resize`, `FilterType::Triangle`) and `plotters` 0.3 (`BitMapElement::with_owned_buffer`) are already dependencies.

In `src/automation/lineup.rs`:

    pub const START_PAGE_FILENAME: &str;
    pub type Icon = image::ImageBuffer<image::Rgba<u8>, Vec<u8>>;
    pub fn start_page_path(session_dir: &Path) -> PathBuf;
    pub fn save_start_page(session_dir: &Path, page: &Icon) -> anyhow::Result<()>;
    pub fn load_start_page(session_dir: &Path) -> Option<Icon>;
    pub fn crop_icons(page: &Icon, regions: &[RelativeRect; 9]) -> [Icon; 9];
    pub fn icon_distance(a: &Icon, b: &Icon) -> f32;
    pub struct LineupComparison { pub distances: [f32; 9], pub max_distance: f32, pub matched: bool }
    pub fn compare_lineups(saved: &Icon, fresh: &Icon, regions: &[RelativeRect; 9], threshold: f32) -> LineupComparison;
    pub struct FileLineupGate { … }  // impl crate::automation::state::LineupGate
    pub fn column_icons_from_page(page: &Icon, regions: &[RelativeRect; 9], target_h: u32) -> crate::analysis::charts::ColumnIcons;

In `src/automation/state.rs`:

    pub trait GameOps { …existing…; fn capture_start_page(&mut self) -> anyhow::Result<Icon>; }
    pub enum LineupVerdict { Saved, Matched, Mismatch(String) }
    pub trait LineupGate { fn check(&mut self, page: &Icon) -> LineupVerdict; }
    // AutomationContext::new gains `gate: Box<dyn LineupGate>`; field `pub lineup_mismatch: bool`.

In `src/automation/config.rs`:

    pub icon_regions: [RelativeRect; 9],      // serde default: default_icon_regions()
    pub lineup_match_threshold: f32,          // serde default: from M1 calibration

In `src/analysis/charts.rs`:

    pub struct ColumnIcons(pub [(u32, u32, Vec<u8>); 9]);   // (w, h, rgb) per slot, row-major
    pub fn render_live_box_plot_rgba(stats: &DataSetStats, icons: Option<&ColumnIcons>) -> Result<(u32, u32, Vec<u8>)>;
    // generate_combined_box_plot gains the same `icons: Option<&ColumnIcons>` parameter.
