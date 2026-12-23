# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Tasks

Tasks live on the GitHub board `Taka499` project `17` (`.task-board.json`); work them with the `task-board` skill. Branches merge locally into `main` with the user's go, not through pull requests, and the issue is then closed with the skill's `done` step. The repository is public, so everything written in an issue is public at once.

## ExecPlans

When writing complex features or significant refactors, use an ExecPlan (as described in docs/PLANS.md) from design to implementation.

When working on execution plans (ExecPlans), always read the full plan document completely before beginning any implementation or summarization. Confirm understanding by listing all milestones/phases before proceeding.

Active ExecPlans (keep their `Progress` sections current; each is self-contained):
- None.

Completed ExecPlans (immutable history — one line each; full context, decisions, and evidence live in the plan file, durable rules in the ADRs and module notes below):
- `docs/EXECPLAN_RESUME_AUTOMATION.md` — resume an interrupted automation run into its session folder (committed d968a4a; acceptance passed).
- `docs/EXECPLAN_GUI_STATE_DRIVEN_PANEL.md` — state-driven control panel (`PanelActions` dispatch; merged f8e5230; accepted de facto by production use v0.4–v0.10).
- `docs/EXECPLAN_ADDITIONAL_RUNS_AND_PRESETS.md` — 追加実行 (extend a finished series) + 100/200/500/1000 preset buttons (accepted 2026-06-16; shipped v0.4.0).
- `docs/EXECPLAN_OVERLAP_SCORE_RECOVERY.md` — ≥1,000,000 overlapping-score reconstruction via the on-screen total checksum (shipped v0.5.0; optional M5 never needed; solver model per `docs/adr/0006`).
- `docs/EXECPLAN_REVIEW_INLINE_STAGE_CROPS.md` — inline expand-on-demand per-stage crops in the review window (complete incl. field-calibrated `ReviewCropAdjust`).
- `docs/EXECPLAN_REVIEW_VERIFIED_STATE.md` — `verified` recovery state + per-row ✓ (confirmed 2026-06-30; per `docs/adr/0007`).
- `docs/EXECPLAN_REVIEW_SAVE_UX.md` — auto-save on ✓, chart regen after score-changing saves, post-run "N rows need checking" prompt (confirmed 2026-06-30).
- `docs/EXECPLAN_TOOLS_SOLVER_PARITY_PORT.md` — one-time solver port to the `gakumas-tools` fork; upstream `surisuririsu/gakumas-tools#103` (no ongoing parity duty — `docs/adr/0001`; continues `docs/EXECPLAN_TOOLS_OVERLAP_PORT.md`).
- `docs/EXECPLAN_TOOLS_REVIEW_FLAGGING.md` — keep-and-flag (vs silent zeroing) port in the fork; upstream `surisuririsu/gakumas-tools#104` (depends on #103; 0/700 zero-drop field check).
- `docs/EXECPLAN_LIVE_BOX_PLOT.md` — live nine-box distribution side panel + stats table, flagged rows excluded until verified (merged 122be10).
- `docs/EXECPLAN_SUSTAINABILITY_REFACTOR.md` — behaviour-preserving dedup/refactor batch incl. the `GameOps` trait seam (M1–M9 merged, 121 tests; accepted de facto by production use).
- `docs/EXECPLAN_SCORE_ROW_THRESHOLD_RETRY.md` — multi-threshold re-OCR retry for flagged stages (499-row field replay: 0 flagged).
- `docs/EXECPLAN_IMAGE_COPY_TO_CLIPBOARD.md` — right-click image copy + toast (accepted 2026-07-07; clipboard rules per `docs/adr/0010`; opt-in API noted under src/gui below).
- `docs/EXECPLAN_AUTO_UPDATE_DISTRIBUTION.md` — identity-separated dist channel + in-app updater (v0.9.0 published 2026-07-08; per `docs/adr/0011`).
- `docs/EXECPLAN_RELEASE_SIGNING.md` — minisign-signed releases; updater rejects unverified downloads (shipped v0.9.1; per `docs/adr/0013`; live signature-enforcing update user-confirmed on v0.9.1→v0.10.0, 2026-07-13).
- `docs/EXECPLAN_DIST_PERMALINK_AND_METRICS.md` — permanent `/download` URL + anonymous usage metrics with KV rollup (shipped v0.9.1; per `docs/adr/0012`/`0014`).
- `docs/EXECPLAN_FEEDBACK_FORM.md` — in-app feedback form → labeled issues in private `tia-tools/feedback` (real-UI acceptance 2026-07-12, issues #3–#5; per `docs/adr/0015`).
- `docs/EXECPLAN_LINEUP_ICONS.md` — once-per-invocation start-page capture (`start_page.png`), idol-portrait column labels on the live/combined box plots + resume-picker strips, and a no-override block on resume/extend when the lineup differs (user-confirmed live acceptance 2026-09-21; no ADRs; CHANGELOG text drafted in the plan for the next release).
- `docs/EXECPLAN_CHANGELOG_AND_JP_NOTES.md` — bilingual embedded `CHANGELOG.md` + in-app 更新履歴 window + Japanese update-hint convention + flagged-only review default (shipped v0.10.0, first CHANGELOG-first release; drafting rules in the release skill + CHANGELOG header comment).
- `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` — Tesseract replaced by two project-trained CRNNs (score row + stage total, `tract-onnx`, training in `ml/ocr_model/`), dev-mode label-override apply, `legacy_tray` flag, dev-mode `logs/perf_monitor.csv`, and M8's capture-device reuse (accepted 2026-11-27: replay 0 flagged / 0 silently wrong on 6,182 rows; model-only 500-rehearsal single-instance run all `ok`, flat checks and captures; per `docs/adr/0016`; CHANGELOG text drafted in the plan for the next release).
- `docs/EXECPLAN_SETTINGS_TAB_TIMING.md` — 実行 / 設定 tab strip; 設定 edits `loading_timeout_ms`/`result_timeout_ms`/`capture_delay_ms`/`max_click_retries` with explicit save into `config.json` (`RwLock` config global), plus typed `WaitTimeout` → Japanese status pointing at the tab (feedback `tia-tools/feedback#7`; user-accepted 2026-09-24; no ADRs).
- `docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` — one borderless WGC capture session per series instead of one per capture (`CaptureSessionHold`; freshness rule in `capture/freshness.rs`, never a pre-request frame per its D4), plus developer-mode hot-thread stack sampling (`hot_stack.rs`); offline the per-session growth is gone (17 → 60 ms over 60,000 captures vs flat ~15 ms); accepted 2026-12-18 on a 522-rehearsal run (captures ~17 ms, polls 0.13 s, all rows `ok`); the remaining in-app slowdown on the developer's machine is a third-party hook (see Windows API Notes); no ADRs.
- `docs/EXECPLAN_SHARE_COLUMN_CARD.md` — live statistics table always whole (figure and table fitted together, no scrolling), click a column to copy its share card (portrait, stage, `n=`, box plot + histogram, six named values), chart fonts embedded (user-accepted in the release build 2026-12-21, merged 92e3714; per `docs/adr/0017`; CHANGELOG text drafted in the plan for the next release).

## Durable Decisions (ADRs)

Cross-plan decisions live in `docs/adr/` (convention: `docs/adr/README.md`). This list is an index, not a home — one line per active decision; full context, provenance, and lifecycle live in the ADR file. Completed ExecPlans are immutable history; when an ADR corrects something a plan asserted, the ADR wins.

- `docs/adr/0001-reconcile-has-no-js-parity-obligation.md` — **accepted**: `src/ocr/reconcile.rs` has NO JS-parity obligation to the gakumas-tools fork (that constraint was a false agent inference; the #103/#104 ports were one-time contributions). `reconcile.rs` may be freely refactored, subject to its unit tests.
- `docs/adr/0002-region-based-ocr-supersedes-full-image.md` — **accepted**: per-stage `score_regions` cropping superseded the full-image OCR the Phase-2/Calibration plans declared final (full-image picked up too much noise; user-confirmed 2026-07-06).
- `docs/adr/0003-dual-mode-startup-gui-vs-tray.md` — **accepted**: GUI-by-default vs legacy-tray startup split + message-only hotkey window, forced by eframe/Win32 event-loop incompatibility.
- `docs/adr/0004-two-phase-loading-detection.md` — **accepted**: loading detection is histogram-vs-reference then brightness, because brightness alone cannot tell "Skip dimmed" from "Skip ready".
- `docs/adr/0005-bundled-cli-tesseract.md` — **superseded-by-0016**: OCR used to shell out to a bundled `tesseract.exe`; removed (kept on branch `archive/tesseract`).
- `docs/adr/0006-score-recovery-solver-model.md` — **accepted** (amended 2026-11-27, 2026-12-23): reconcile solver = exhaustive search + total-only checksum + asymmetric corruption-aware cost; `MAX_SCORE` is a soft 3,000,000 (leading digit may be 2). The bonus is no longer read — callers pass `None`, so the bonus cross-check is dormant. A stage without a usable total is always flagged (amended 2026-12-23).
- `docs/adr/0016-project-trained-ocr-models-replace-tesseract.md` — **accepted**: score OCR = two project-trained CRNNs embedded via `include_bytes!` and run with `tract-onnx` (ort/candle/Tesseract fallback rejected); the crop + luma + width-cut preprocessing is a byte-exact contract with `ml/ocr_model/` (moving a crop region needs retraining; captures of another size are rescaled to 720x1280 first — amended 2026-12-23); a new model must pass the replay gate and ships as a new signed release.
- `docs/adr/0007-verification-is-an-explicit-human-act.md` — **accepted**: flagged rows never auto-clear on checksum satisfaction — only a human ✓ resolves them; `verified` is a `recovery` *value*, not a new CSV column.
- `docs/adr/0008-screenshots-are-the-source-of-truth-for-progress.md` — **accepted**: `completed` is always recomputed from the screenshot count (crash-proof); only `total` is trusted from `run-meta.json`.
- `docs/adr/0009-review-saves-rewrite-csvs-append-only-is-capture-scoped.md` — **accepted**: review saves rewrite both CSVs in full together; the append-only discipline is scoped to live capture only.
- `docs/adr/0010-arboard-is-write-only-verify-via-independent-consumer.md` — **accepted**: `arboard` is write-only (its `get_image` fails on its own "PNG" format even on healthy desktops); clipboard read-back verification shells out to WinForms `Clipboard.GetImage`, never `arboard::get_image`.
- `docs/adr/0011-identity-separated-distribution-channel.md` — **accepted**: distribution is identity-separated — new releases publish ONLY to a neutral-org dist repo (`tia-tools/releases`, authored by the `tia-tools-bot` machine account) fronted by a project domain; the in-app updater checks the domain first with org-GitHub-API fallback. Never publish new release assets to the personal repo (`/release` must use the bot PAT, not ambient `gh auth`).
- `docs/adr/0013-releases-are-minisign-signed.md` — **accepted**: the updater rejects any download whose minisign signature doesn't verify against the public key baked into the binary (`src/update/endpoints.rs::PUBLIC_KEY`); the secret key lives only on the dev's machine, never in git/dist-repo/Cloudflare. Signature is mandatory and checked before the hash. Never regenerate the key (breaks verification for shipped binaries); Authenticode rejected (cost + identity binding).
- `docs/adr/0014-per-app-subdomain-hostname-scheme.md` — **accepted**: each tia.run tool gets its own single-level subdomain and the Worker serves only that (this app: `rehearsal-automation.tia.run`); the bare root is unbound (reserved for a brand page), no root alias. `MANIFEST_URL` is baked into shipped binaries (hard to change). Second-level subdomains rejected (free Universal SSL covers one wildcard level only). Complements `docs/adr/0011`.
- `docs/adr/0012-metrics-are-anonymous-by-design.md` — **accepted**: distribution metrics carry NO persistent client identifiers — uniqueness comes only from a daily-rotating salted IP hash computed in the tia.run Worker (salt is a `wrangler` secret); dimensions are limited to day/event/client-version/country. Never add an install ID or store raw IPs.
- `docs/adr/0015-worker-holds-only-least-privilege-tokens.md` — **accepted**: the tia.run Worker holds only least-privilege tokens — the release-publishing bot PAT (`GAKUMAS_DIST_TOKEN`) never leaves the dev machine; any Worker feature needing GitHub access gets its own fine-grained, minimum-scope PAT (first instance: the feedback endpoint's issues-only PAT on the private `tia-tools/feedback` repo).
- `docs/adr/0017-charts-draw-only-with-embedded-fonts.md` — **accepted**: all charts draw with fonts compiled into the executable (LINE Seed JP for words, IBM Plex Sans for numbers), because plotters silently drops Japanese without the right system font and cannot mix system and registered fonts. Chart code adds `fonts::drop_px` to every text y, anchors by measured width, and hands the font bytes to another library only after `fonts::register` accepted them (egui panics on a broken font).

## Project Overview

Windows screenshot tool that captures the client area of `gakumas.exe` using Windows Graphics Capture API. Runs as a system tray application with global hotkey support. Includes rehearsal automation with embedded score-reading OCR models (project-trained CRNNs, per `docs/EXECPLAN_CUSTOM_OCR_MODEL.md`).

## COMMIT DISCIPLINE
- Follow Git-flow workflow to manage the branches
- Use small, frequent commits rather than large, infrequent ones
- Only add and commit affected files. Keep untracked other files as are
- Never add Claude Code attribution in commits (no Co-Authored-By, no Claude-Session trailers)

## Build Commands

Build emits ~30 expected warnings (unused `pub use` re-exports, OCR dead code); these are not regressions. Filter with `cargo check 2>&1 | grep "^error"` to find real failures.

```powershell
# Build release (optimized with LTO). PREFER the guarded wrapper: a running app
# instance locks gakumas-rehearsal-automation.exe, so a bare `cargo build --release` only
# fails at the LINK step after a full multi-minute compile ("failed to remove
# file ... gakumas-rehearsal-automation.exe"). build.ps1 checks for a running instance
# FIRST and aborts in ~1s (pass -Kill to stop it automatically). Always run this
# guard (or check `Get-Process gakumas-rehearsal-automation`) before building.
powershell -ExecutionPolicy Bypass -File scripts/build.ps1          # cargo build --release
powershell -ExecutionPolicy Bypass -File scripts/build.ps1 -Kill    # stop a running instance first
cargo build --release                                                # bare form (only safe if the app is closed)

# Create release package with proper folder structure (also guards the running app)
powershell -ExecutionPolicy Bypass -File scripts/package-release.ps1

# Run
.\target\release\gakumas-rehearsal-automation.exe
```

## Architecture

Multi-module Rust application with these key components:

- **src/main.rs**: Entry point, initializes GUI or legacy tray mode (tray only when `config.json` sets `legacy_tray: true`; `developer_mode` no longer selects it and instead adds developer controls to the GUI — per `docs/adr/0003` amendment)
- **src/paths.rs**: Centralized path resolution (logs/, screenshots/, output/, template/)
- **src/gui/**: egui-based GUI window. Layout is a top header panel + fixed-width left guide panel + wide right live-chart side panel + central control area (per `docs/EXECPLAN_LIVE_BOX_PLOT.md`; the earlier three-column framing is obsolete). The control panel is a single state-driven unit: `render.rs::render_control_panel` branches on `AutomationStatus` and returns a `PanelActions` struct that `mod.rs::update()` dispatches to `handle_*` methods. Add controls by emitting a button → setting a `PanelActions` field → dispatching it, not by rendering everything unconditionally. Image surfaces opt into right-click copy via `copyable.rs::copy_on_right_click` — the widget MUST be built with `.sense(egui::Sense::click())` (bare egui images are hover-only and never see right-clicks; clipboard rules per `docs/adr/0010`). `changelog.rs` embeds the repo-root `CHANGELOG.md` via `include_str!` and renders it Japanese-only in the 更新履歴 window (per `docs/EXECPLAN_CHANGELOG_AND_JP_NOTES.md`). Idol portraits (per `docs/EXECPLAN_LINEUP_ICONS.md`): `live_chart.rs` loads the portraits of `GuiState::latest_session_path` (not runner progress, which is empty before a launch's first run) and `resume_icons.rs::ResumeIconCache` holds the resume picker's per-session strips; both live on `GuiApp` because `TextureHandle` is not `Debug`, and both fall back to text when a session has no `start_page.png`. The live panel never scrolls: `live_layout.rs` fits the figure and its statistics table into the panel together, and each table column takes its x range from `charts::column_x_range`. `column_share.rs` makes a column (box to last table row) one click target that copies its share card; the figure and the table stay separate click areas so the figure keeps its right-click copy, and table labels are `.selectable(false)` so they do not take the clicks (per `docs/EXECPLAN_SHARE_COLUMN_CARD.md`). The header ends in a 実行 / 設定 tab strip (`MainTab` on `GuiApp`, never persisted; per `docs/EXECPLAN_SETTINGS_TAB_TIMING.md`): on 設定 the body is `settings.rs` alone (guide/live/control panels not drawn). `settings.rs` edits a LOCAL `TimingSettings` copy (timeouts in whole seconds, clamped ranges) and only an explicit 保存 dispatches `SettingsAction::Save` → `handle_save_settings`, which writes `config.json` first and only then calls `set_config`; controls are disabled while a series runs (values apply from the next invocation) and 保存 is disabled when `config_file_state()` is `Unparseable` so a broken hand-edited file is never overwritten. With `developer_mode` on, 設定 also shows 「ラベル修正を適用」: `automation/label_overrides.rs` applies `ml/ocr_model/label_overrides.csv` to past sessions (changed rows → `manual`, confirmed flagged/repaired rows → `verified`) on a worker thread, then charts are regenerated; disabled while a series runs or the review window is open (per `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` M5).
- **src/capture/**: Window discovery and screenshot capture via Windows Graphics Capture API
- **src/automation/**: Rehearsal automation state machine, button detection, OCR worker, session metadata/resume (`session_meta.rs`). Every "run N iterations" variant — `start_automation` (fresh), `resume_automation` (finish remaining), `extend_automation` (add more to a finished series) — delegates to `runner.rs::start_automation_inner(iterations, start_iteration, existing_session)`; wrap it rather than duplicating the window/CSV/log/meta/thread setup. After starting, the GUI reads the live total/current from runner atomics (`get_total_iterations`/`get_current_iteration`), not by recomputing. `lineup.rs` (per `docs/EXECPLAN_LINEUP_ICONS.md`) owns `<session>/start_page.png`: the state machine captures the start page once per invocation in the `ClickingStart` arm, before the first click, and consults a `LineupGate` (production: `FileLineupGate`; saves the baseline on first use, never overwrites it). On resume/extend a mismatch (mean |ΔRGB| over a 16×16 downscale of each of the nine `icon_regions`, threshold `lineup_match_threshold`) ends the run in `Error` with no click and no override, and the runner restores the pre-invocation `total` in `run-meta.json` — needed because `start_automation_inner` writes the bumped total before the thread starts. The capture settle-and-retry lives in `LiveGame::capture_start_page`, keeping `step()` timing-free. `config.rs`'s global is an `RwLock` (per `docs/EXECPLAN_SETTINGS_TAB_TIMING.md`): `get_config()` returns a read guard — read a field or `.clone()` and let it drop; NEVER bind it across a long-lived scope (the `main()` developer-mode check reads the bool and drops it for this reason) or the 設定 tab's `set_config` deadlocks. `load_config_from`/`config_file_state()` report `Missing`/`Loaded`/`Unparseable`. Wait expiries in `detection.rs` are the typed `WaitTimeout { kind, limit_ms }` (English `Display` for the session log); `state.rs::wait_error_message` renders them via `timeout_message_ja` as a Japanese status naming the tripped limit and the 設定 field that raises it, while every other wait failure keeps its English `"<prefix>: <error>"` text.
- **src/calibration/**: Interactive calibration wizard for button positions
- **src/ocr/**: Score OCR. `model.rs` reads each stage's score row and stage total with two project-trained CRNNs (`resources/model/*.onnx`, Git LFS, embedded via `include_bytes!`, run on the CPU with `tract-onnx`) and feeds the readings to `reconcile.rs`; `preprocess.rs::crop_region` is the shared crop arithmetic (also used by the lineup check). The preprocessing is a byte-exact contract with the training code in `ml/ocr_model/` (pinned by `src/ocr/testdata/model_parity.json`); training, retraining, adjudication and the replay gate are documented in `ml/ocr_model/README.md` (per `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` / `docs/adr/0016`; Tesseract removed in its M7, last full pipeline kept on branch `archive/tesseract`)
- **src/analysis/**: Statistics calculation and chart generation (plotters). The nine-box renderers (`render_live_box_plot_rgba`, `generate_combined_box_plot`) take `Option<&ColumnIcons>` and share `draw_column_labels`; portraits are passed to plotters as raw RGB buffers because plotters 0.3.7 links `image` 0.24 while the app uses 0.25 (per `docs/EXECPLAN_LINEUP_ICONS.md`). Charts draw only with the fonts `fonts.rs` embeds from `resources/fonts/` (Git LFS; per `docs/adr/0017`): `fonts::TEXT` for words, `fonts::NUMBER` for scores, each `draw_text` y plus `fonts::drop_px`; where a column sits comes from `charts::column_x_range` alone. `card.rs` draws the one-column share card, its box through `charts::draw_box`, the same code as the nine-box charts, beside a histogram of the included runs (`LiveChartCache::column_scores`) (per `docs/EXECPLAN_SHARE_COLUMN_CARD.md`)
- **src/feedback/**: In-app feedback client (per `docs/EXECPLAN_FEEDBACK_FORM.md`): session-log enumeration for the bug-report picker, UTF-8-safe log-tail truncation, blocking POST to the tia.run Worker's `/feedback` route (`infra/worker/worker.js`), which creates issues in the private `tia-tools/feedback` repo. Sender must run on a worker thread; message length is counted in UTF-16 units to match the Worker's JS check. The Worker's issues-only PAT (`FEEDBACK_TOKEN` wrangler secret) expires 2027-07-13 — 502s on `/feedback` then mean renew it (per `docs/adr/0015`)
- **src/update/**: Auto-update (per `docs/EXECPLAN_AUTO_UPDATE_DISTRIBUTION.md` / `docs/adr/0011`): launch-time check on a worker thread (domain manifest first, org GitHub API fallback — both URLs only in `endpoints.rs`), header notice + one-click install in the GUI, staged download→sha256 verify→zip extract→rename-swap in `install.rs`. Updates never write `config.json`/`gui_settings.json` or any existing root file; `.exe.old`/`resources.old` are cleaned at next launch. All check failures are silently `None` by design. Worker source lives in `infra/worker/`. The bot release PAT (repo-root `.env`, `GAKUMAS_DIST_TOKEN`, gitignored) expires mid-2027 — 401s from `/release` mean renew it.

Key technical details:
- **Window Discovery**: `EnumWindows` + `QueryFullProcessImageNameW` to find target process
- **Screen Capture**: Windows Graphics Capture (WGC) API via `IGraphicsCaptureItemInterop::CreateForWindow`
- **GPU Pipeline**: one cached D3D11 device + context + capture item + frame pool + capture session per window (`capture/screenshot.rs::RESOURCES`, behind a mutex that also serializes captures). The session stays open while a `CaptureSessionHold` exists (`capture::hold_capture_session()`; the automation thread holds one for its whole series) and is released after each capture otherwise (screenshot hotkey, calibration tools). A `FrameArrived` handler keeps only the newest frame; a capture waits for a frame delivered at or after its request (`capture/freshness.rs`; never a frame from before the request: none newer within 200 ms → the session is reopened, whose frames all postdate the request; none at all within 5 s → `FrameTimeout`; a resize also reopens it — per the plan's D4), copies it to a staging texture and maps it for CPU read (~15 ms). The session is borderless (`SetIsBorderRequired(false)`). Opening a session per capture slowed captures 17 → 60 ms and grew memory over 60,000 captures (per `docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md`); any capture error other than a frame timeout drops the cache and retries once with fresh objects
- **OCR Pipeline**: a capture that is not 720x1280 / 721x1281 is first rescaled as a whole to 720x1280 (`preprocess.rs::to_reference_size`; under 450 px wide or not 9:16 is refused, and any screenshot OCR cannot read becomes a `flagged` row, never a missing one; editing a flagged row clears the flag only when no zero is left, otherwise the ✓ does, `ReviewRow::mark_edited`) → per stage, crop the score row (`score_regions`, 28 px high) and stage total (`total_regions`, 44 px high) → integer-luma grayscale at native height, width cut on the right to 720 / 288 px (never resampled or padded) → CTC models → greedy decode → `reconcile.rs` checks `c1 + c2 + c3 + floor(max / 5) == total` and repairs or flags. The crop regions are part of the models' input contract: moving them needs retraining, not just a config edit. `/debug-ocr` shows the exact model inputs
- **Session folders**: Each automation series writes to `output/YYYYMMDD_HHMMSS/` holding `screenshots/`, `results.csv`, `session.log`, `charts/`, `run-meta.json`, and `start_page.png` (the lineup baseline + portrait source, per `docs/EXECPLAN_LINEUP_ICONS.md`; absent in sessions predating it). `run-meta.json` (written by `session_meta.rs`) records `total`/`completed`/`status`/`dismissed` so an interrupted series can resume into the same folder; `completed` is authoritatively recomputed from the screenshot count (crash-proof), not trusted from the file. `dismissed: true` (set via `dismiss_session`) hides a session from the resume picker without deleting its data

## Key Constants and Hotkeys

- Process matching: exact match `"gakumas.exe"` (case-insensitive)
- `HOTKEY_ID` (1): Ctrl+Shift+S - Screenshot
- `HOTKEY_AUTOMATION` (6): Ctrl+Shift+A - Start automation
- `HOTKEY_ABORT` (7): Ctrl+Shift+Q - Abort automation
- `HOTKEY_CLICK_TEST` (2): Ctrl+Shift+F9 - PostMessage click test
- `HOTKEY_SENDINPUT_TEST` (3): Ctrl+Shift+F10 - SendInput click test
- Output: `screenshots/gakumas_YYYYMMDD_HHMMSS.png`
- Developer-mode performance record: `logs/perf_monitor.csv` (`src/perf_monitor.rs`, one line per 10 s: system/app CPU and memory, DWM CPU (PDH counter) and flush latency, top processes, and — when an app thread runs above 50 % of a core — 20 call-stack samples of it folded into `hot_stacks` (`src/hot_stack.rs`; per `docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` M3); a file with an older header is set aside at launch; `PERF:` warnings in the active log when the compositor stalls; per `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` D22)
- Log: `logs/gakumas_screenshot.log` — central log for app-level/idle events only; while a session log is active, `log()` writes there exclusively (no duplication into the central log). Rotated at launch when >5 MB, keeping one `.log.1` generation
- Reference images: `resources/template/rehearsal/*.png`. All three are required: `automation/references.rs::ButtonReferences::load` runs first in `start_automation_inner`, and if one does not load the run is refused before any click or file write, with a Japanese message to extract the ZIP; the waits have no fallback without a reference

## Windows API Notes

- Uses Rust 2024 edition requiring explicit `unsafe` blocks inside `unsafe fn`
- `EnumWindows` returns FALSE when callback stops early - don't treat as error
- `windows` crate v0.58 feature flags must match APIs used (see Cargo.toml)
- `SendInput` with `SetForegroundWindow` is required for game input (PostMessage is ignored)
- Must run as Administrator if game runs elevated (UIPI restriction)
- Third-party hooks in the app process (per `docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` Surprises 2026-12-17): on the developer's machine Teruten's `T_Prevent64.dll` (with `TDCommonLib64.dll`/`TDepend64.exe` in `C:\Windows\SysWOW64`, from company remote-desktop security software) intercepts `Direct3D11CaptureFramePool::TryGetNextFrame` inside our process and grows expensive after ~400–560 rehearsals — a thread-pool thread at ~96 % of a core, captures slowing 18 → 100+ ms, the game's loading slowing too; a fresh process is fast again. Before chasing an in-app-only slowdown in our code, read `hot_stacks` in `logs/perf_monitor.csv` (developer mode). Frames in our stripped release exe show as `gakumas-rehearsal-automation.exe+0xRVA`; decode the call before the return address to name the method.
- egui render fns: matching on `state.status` (or iterating `state.resumable_sessions`) while mutating sibling `GuiState` fields trips `E0502`. Clone the status (`let status = state.status.clone();`) or snapshot the list into an owned `Vec` first, then mutate freely

## Design Constraints

- **Admin privileges required**: The executable has a Windows manifest (`gakumas-rehearsal-automation.exe.manifest`) that requires administrator elevation. This is necessary for `SendInput` to work with elevated game processes.
- **No command-line arguments**: This is a system tray application, not a CLI tool. All functionality should be accessed via tray menu, hotkeys, or config file. Do not add command-line argument handling.
- **Testing limitations**: The admin manifest normally makes the `cargo test` harness require elevation (os error 740). Build tests with `GAKUMAS_NO_MANIFEST=1 cargo test` to skip embedding the manifest so unit tests run unelevated (the gate is in `build.rs`; normal/release builds still embed it). Pure-logic modules (`ocr::reconcile`, `analysis`, `csv_writer`, `label_overrides`, `perf_monitor`) are covered this way, and so is end-to-end OCR: the `ocr::model` tests run the embedded models on the Git LFS fixture screenshots under `tests/fixtures/` in about a second (run `git lfs pull` first; a model or fixture left as an LFS pointer fails with a message saying so). The offline replay (`ocr_model_replay`) and the ad-hoc `ocr_folder_dump` are `#[ignore]`d and run explicitly with `-- --ignored`. Anything that drives the live tray app/hotkeys still must be tested manually. Two related gotchas (per `docs/EXECPLAN_IMAGE_COPY_TO_CLIPBOARD.md`): `src/main.rs` gates `windows_subsystem = "windows"` behind `cfg_attr(not(test), …)` — don't remove the gate, or all test output becomes invisible in interactive consoles (GUI-subsystem binaries never attach to them); and the `clipboard_roundtrip` ignored test must be run by a human from an interactive desktop terminal — agent/CI shells have no clipboard access (writes even "succeed" silently there).

## Roadmap

See `docs/ROADMAP_AUTOMATION.md` for the full automation feature roadmap. Current status:
- Phase 1: UI automation (clicking buttons) - complete
- Phase 2: OCR integration - complete (Tesseract until `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` M7, now embedded project-trained models)
- Phase 3: Automation loop - complete with state machine
- Phase 4: Statistics and visualization - complete (CSV, charts, JSON)
- Phase 5: User interface - in progress (egui GUI implemented; resume of interrupted runs added; third-column UI redesign pending)
