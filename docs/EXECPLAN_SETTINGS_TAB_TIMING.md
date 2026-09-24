# Expose the automation timing settings in a GUI 設定 tab

This ExecPlan is a living document. The sections `Progress`, `Surprises & Discoveries`, `Decision Log`, and `Outcomes & Retrospective` must be kept up to date as work proceeds.

This plan must be maintained in accordance with `docs/PLANS.md` (read it in full before implementing). That file defines what a good ExecPlan is; this file is one such plan and must keep all of its required sections current.

STATUS: COMPLETE — accepted 2026-09-24 (manual acceptance steps 1–10 passed by the user on the release build); closed out 2026-09-24. This plan is now immutable history; later corrections go in ADRs and `CLAUDE.md`.


## Purpose / Big Picture

The rehearsal automation repeatedly plays a "rehearsal" in the game `gakumas.exe`: it clicks 開始する (Start), waits for the スキップ (Skip) button to become clickable, clicks it, waits for the result page, screenshots it, clicks 終了 (End), and waits for the start page again. Each of those waits is bounded by a timeout read from `config.json` next to the executable: `loading_timeout_ms` (30 seconds by default; bounds both the Skip wait and the start-page wait) and `result_timeout_ms` (30 seconds; bounds the result-page wait). When a wait expires, the whole series stops in an error state and has to be resumed by hand from the GUI.

A user reported through the in-app feedback form (private issue `tia-tools/feedback#7`, filed 2026-09-17 from v0.10.2) that on their machine the 30-second limit trips often, and asked to be able to set the timeout themselves. Today the value can only be changed by hand-editing `config.json`, which nothing in the app or the README tells them about. Feedback-form submitters are anonymous by design, so they cannot be told either.

After this change the GUI has a second tab. The header, which today holds the title and the 更新履歴 / フィードバック buttons, gains a strip with two tabs, 「実行」 (the existing screen) and 「設定」. The 設定 tab shows four numeric fields — the loading-wait timeout and the result-page timeout in seconds, the pause before the result screenshot in milliseconds, and the click retry count — plus a 保存 button and a 初期値に戻す button. Saving writes the values into `config.json` and they apply from the next 開始 / 続行 / 追加実行. While a series is running the fields are shown but disabled. Independently of the tab, a timed-out wait now stops the series with a Japanese message that names the limit that tripped and tells the user the 設定 tab can raise it, so even a user who never explores the UI learns where the fix is.

You will know it works when: launching the app shows 「実行」 and 「設定」 in the header; clicking 設定 replaces the guide image, live chart and control panel with the four fields; dragging 読み込み待ちタイムアウト to 90 and pressing 保存 shows 「✅ 保存しました」 and `config.json` now contains `"loading_timeout_ms": 90000`; restarting the app shows 90 in the field; and with the game deliberately left on a non-rehearsal screen, pressing ▶ 開始 ends after the configured number of seconds with a status line that reads 「エラー: 開始画面待ちがタイムアウトしました（90秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます」.


## Progress

- [x] (2026-09-23 20:30Z) Grill-me design session; nine decisions recorded in the Decision Log.
- [x] (2026-09-23 21:10Z) Plan drafted in full (this revision); listed under Active ExecPlans in `CLAUDE.md`.
- [x] (2026-09-23 23:34Z) M1 — config seam: `RwLock` global, `set_config`, `save_config_to`, `ConfigFileState`, `main()` guard rebound, six call sites now pass `&config`; 4 new tests, 170 passed.
- [x] (2026-09-23 23:45Z) M2 — `WaitTimeout`/`WaitKind` + `timeout_message_ja` in `detection.rs`; `wait_error_message` in `state.rs`; 6 new tests (176 passed); the two state tests were shown red by making the helper ignore the downcast, then green.
- [x] (2026-09-24) M3 — 設定 tab: `src/gui/settings.rs` + `MainTab` strip, full-body swap, `handle_save_settings`, running-disabled, unparseable guard, 5 new tests, 181 passed; manual acceptance steps 1–10 passed by the user on the release build (user: "ACCEPTED", 2026-09-24).
- [x] (2026-09-24 14:54Z) M4 — docs: README 使い方/Usage paragraphs, `CLAUDE.md` src/gui + src/automation notes, CHANGELOG draft under Artifacts and Notes.
- [x] (2026-09-24 15:00Z) Close-out: retrospective written, ADR sweep (zero ADRs — see Outcomes), plan moved to Completed in `CLAUDE.md`. Commits 47d6525, e8359d5, 8847ecf, 186256d on `feature/settings-tab-timing`.


## Surprises & Discoveries

- Observation: The calibration wizard (`src/calibration/wizard.rs`) writes `config.json` but never updates the in-memory config, and it is reachable only in developer tray mode (`developer_mode: true` branch of `src/main.rs`), never from the egui GUI. So the settings page and the wizard are never both alive in one process; the "re-serialize the current in-memory struct" rule in the Decision Log is still right but guards a smaller risk than first assumed.
  Evidence: `grep -rn "calibration::" src/main.rs src/gui/` — every hit is inside the tray/hotkey path; no hit under `src/gui/`.

- Observation: `let config = automation::get_config();` at the top of `main()` (`src/main.rs:183`) binds the config for the entire lifetime of `main`, including the whole `run_gui()` call. Once `get_config()` returns a read guard (M1), that binding would hold the read lock forever and the first 保存 would deadlock the GUI thread. M1 must rebind it as `let developer_mode = automation::get_config().developer_mode;` and audit every other `let config = get_config();` for guard lifetime.
  Evidence: `sed -n 183,184p src/main.rs` → `let config = automation::get_config();` / `if config.developer_mode {`.


## Decision Log

- Decision: GUI-edited timing values persist into `config.json` itself, the same file the calibration wizard (`src/calibration/wizard.rs`) rewrites in full, and not into a separate override layer in `gui_settings.json`. The in-memory config global (`CONFIG` in `src/automation/config.rs`, today a `OnceLock<AutomationConfig>`) must therefore become mutable after startup (`RwLock`), and a settings save must re-serialize the *current* in-memory struct so it never reverts a calibration written since launch.
  Rationale: `loading_timeout_ms` already lives in `config.json`; keeping one home means power users who hand-edit that file today keep a single source of truth, and the updater (`src/update/install.rs`) already preserves the file across releases. An override layer would give one field two homes and a precedence rule nobody remembers.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: The settings tab exposes exactly four existing `config.json` fields — `loading_timeout_ms` (loading-wait timeout, the reporter's ask), `result_timeout_ms` (result-page wait), `capture_delay_ms` (pause before the result screenshot), and `max_click_retries` (repeat clicks while the button stays visible). `detection_confirm_count` is NOT exposed, and none of the hardcoded timings (100–200 ms poll intervals in `src/automation/detection.rs`, the 2 s grace before a retry click in `maybe_retry_click`, the 200 ms `SETTLE_DELAY` in `src/automation/state.rs`) are promoted to config.
  Rationale: the four chosen are the knobs a slow or laggy machine plausibly needs and each already has a serde default and a tested code path. `detection_confirm_count` is a robustness tuning value, not a timing one; lowering it to 1 invites false detections, so it stays a hand-edit-only field. The hardcoded intervals are implementation details where a bad value silently breaks detection rather than merely slowing the run.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: `loading_timeout_ms` stays ONE field bounding both waits it bounds today — the Skip-button wait after clicking 開始する (`wait_for_loading`) and the start-page wait after clicking 終了 (`wait_for_start_page`), both in `src/automation/detection.rs`. It is not split into two fields. Its label in the tab says so plainly: 「読み込み待ちタイムアウト（開始ボタン・スキップボタンが押せるようになるまで）」.
  Rationale: both waits are "wait for the game to finish loading a screen" and a slow machine slows them alike; a split would add a field, a default and a second control for a distinction the user has no reason to care about.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: A changed value takes effect from the NEXT invocation (開始 / 続行 / 追加実行), never mid-series. The runner keeps snapshotting the config once per invocation (`get_config().clone()` in `src/automation/runner.rs::start_automation_inner`) and the state machine's copy stays immutable. While a series is running the settings tab still shows the values but its controls are disabled, with a one-line note 「実行中は変更できません」.
  Rationale: no new locking inside the wait loops and no mid-run mutation to reason about through the `GameOps` seam. A timeout that trips mid-run already ends the series, so the user resumes with the new value anyway; live apply would only help if they noticed lag and edited before the trip.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: The settings surface is a TAB STRIP, not a floating window. Two tabs, 「実行」 and 「設定」, are drawn as the last row of the existing header `TopBottomPanel` (`src/gui/mod.rs`, `header_panel`) using egui selectable labels. The header rows above the strip (title, 更新履歴 / フィードバック buttons, shortcut hint, update notice) stay visible on both tabs. On 設定 the body is a single central settings page: the left guide `SidePanel`, the right live-chart `SidePanel` and the state-driven control panel are NOT drawn. The app always opens on 実行; the selected tab is plain `GuiApp` state, not persisted to `gui_settings.json`.
  Rationale: the user rejected a floating window because it can be missed behind the main layout; a tab is always visible in the header. Full-body swap (rather than swapping only the central area) because the guide image 「① この画面で待機」 is meaningless beside a settings page and the settings controls are disabled during a run anyway, so nothing is lost by hiding the live chart there. Skipping the side panels on 設定 is safe because the live panel's viewport-resize logic keys on the persisted `show_live_chart` flag (`show_live_panel != self.live_chart_expanded`), not on whether the panel was drawn this frame.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: Controls are egui `DragValue`s (the same widget as the run-count input in `src/gui/render.rs`) with clamped ranges. `loading_timeout_ms` and `result_timeout_ms` are shown in WHOLE SECONDS (suffix 秒), range 5–300, default 30; `capture_delay_ms` is shown in milliseconds (suffix ms), range 0–5000, default 500; `max_click_retries` is a count (suffix 回), range 0–10, default 3. The stored `config.json` fields stay in milliseconds; the seconds conversion is display-only. A hand-edited value outside the range is clamped when the page renders (`clamp_existing_to_range`) and written back on the next save.
  Rationale: nobody reasons about a 30-second wait in milliseconds and sub-second precision buys nothing for a timeout; the capture delay's useful values are all under a second, so it stays in ms. Keeping the stored unit unchanged leaves `config.json` compatibility and the serde defaults untouched. Clamp-on-render keeps the file consistent with what the user sees.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: EXPLICIT save, not auto-save. The 設定 page edits a local copy of the four values held on `GuiApp`. While the copy differs from the saved config a weak 「未保存の変更があります」 hint shows beside a 「保存」 button (disabled when nothing changed). 保存 writes `config.json` FIRST and updates the in-memory config only after the write succeeds, so memory and disk never disagree; success shows a 「✅ 保存しました」 toast in the feedback form's style (4 s fade); a write failure shows 「⚠ 保存に失敗しました: <error>」 inline and leaves both the file and the in-memory config untouched, keeping the edits in the local copy. A 「初期値に戻す」 button resets the four LOCAL values to `AutomationConfig::default()`'s and still requires 保存. Switching to 実行 with unsaved edits keeps them in the local copy; no confirmation dialog.
  Rationale: the only precedent (the live-chart toggle auto-writing `gui_settings.json`) suits a checkbox, but a `DragValue` emits a change per pixel and would rewrite `config.json` — the file that also holds the calibration — dozens of times per gesture, including accidental drags. Write-then-update keeps the invariant "what runs next is what is on disk". Reset-needs-save means a misclick cannot silently rewrite the file.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: Saving REFUSES to overwrite an unparseable `config.json`. `load_config` (`src/automation/config.rs`) records whether the file existed but failed to parse (today it only logs and falls back to defaults). In that state the 設定 page shows 「⚠ config.json の読み込みに失敗したため、設定は保存できません。ファイルを修正するか削除してから再起動してください」 and 保存 is disabled. A MISSING file is not an error: saving creates it with the full serialized struct.
  Rationale: a settings page must never be the thing that destroys a hand-maintained file; overwriting would silently discard calibration and region tweaks the user typed in, and the user who introduced the typo is exactly the user who can fix it.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: The shipped default stays 30 s (`loading_timeout_ms: 30000`, `result_timeout_ms: 30000`). Instead, a timed-out wait produces a Japanese status message that names the elapsed limit and points at the tab, replacing today's generic 「エラー: Loading wait failed: Timeout waiting for Skip button (phase 1) after 30000ms」. Exact wording (refined while drafting the plan so each message names the field to raise): Skip wait → 「スキップボタン待ちがタイムアウトしました（30秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます」; start-page wait → 「開始画面待ちがタイムアウトしました（30秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます」; result wait → 「結果画面待ちがタイムアウトしました（30秒）。設定タブの「結果画面待ちタイムアウト」で延ばせます」.
  Rationale: raising the default would make every user wait longer before a genuinely hung game errors out, and would not even reach existing users (the updater never rewrites `config.json`). A pointed error reaches exactly the users who need the setting, including existing installs, and keeps failure detection fast for everyone else.
  Date/Author: 2026-09-24 / user + agent (grill-me)

- Decision: The config global becomes `OnceLock<RwLock<AutomationConfig>>` and `get_config()` returns a `RwLockReadGuard<'static, AutomationConfig>` rather than a `&'static`. A new `set_config(AutomationConfig)` takes the write lock. Poisoned locks are recovered with `unwrap_or_else(|e| e.into_inner())`.
  Rationale: returning a guard keeps every existing call site (`get_config().icon_regions`, `let config = get_config(); config.x`, `get_config().clone()`, passing `&config` where `&AutomationConfig` is expected) compiling unchanged through `Deref` coercion, so the seam change is mechanical. The alternative, `get_config() -> AutomationConfig` by value, would clone a struct holding 21 rects on every OCR call. The one hazard — a guard bound for the life of `main()` — is handled in M1 (see Surprises & Discoveries).
  Date/Author: 2026-09-24 / agent (plan drafting)


## Outcomes & Retrospective

Achieved, against the Purpose: the GUI now has a 実行 / 設定 tab strip; the 設定 tab edits the loading-wait timeout, the result-page timeout, the capture delay and the click retry count with an explicit 保存 that writes `config.json` first and then the in-memory config; controls are disabled while a series runs and values apply from the next invocation; saving is refused over an unparseable file; and an expired wait now ends the series with a Japanese status naming the tripped limit and the 設定 field that raises it. The user ran the ten manual acceptance steps on the release build and reported "ACCEPTED" on 2026-09-24. Unit tests went from 166 to 181; every new test was shown red against a deliberately broken target before going green.

Nothing remains from the plan's scope. The feedback reporter (`tia-tools/feedback#7`) cannot be notified directly — feedback submitters are anonymous by design — so the fix reaches them only through the next release and its CHANGELOG entry (drafted under Artifacts and Notes; to be pasted during the release procedure).

ADR sweep: zero ADRs. The single-home-in-`config.json` choice, the next-invocation-only semantics and the explicit-save rule are all plan-scoped and mechanically reversible; the one genuinely surprising trap — a `get_config()` read guard bound across the GUI event loop deadlocks the first save — is recorded in `CLAUDE.md`'s `src/automation/` note with a citation to this plan, and the `main()` binding that would have tripped it was rewritten in M1.

Lessons learned: (1) returning a lock guard from a formerly `&'static` accessor is a mechanical seam change in Rust, but the audit for long-lived bindings is the real work — six call sites needed `&config`, and one binding at the top of `main()` would have deadlocked at runtime with no compile-time hint; (2) the grill-me interview settled nine decisions in about an hour and the implementation then compiled first time at every milestone, which is the strongest argument yet for interviewing before coding on this codebase; (3) `anyhow::Error::downcast_ref` let the typed timeout ride through the existing `Result<()>` wait signatures without touching the `GameOps` trait, keeping the state-machine tests' scripted fake intact.


## Context and Orientation

This is a Windows-only Rust application (edition 2024, `windows` crate 0.58, egui/eframe 0.29) that automates rehearsal runs in the game `gakumas.exe` and records per-idol scores. Only the parts this plan touches are described here.

**Configuration.** `src/automation/config.rs` defines `AutomationConfig`, a serde struct holding button coordinates, screen regions, OCR thresholds and timing values, with a `Default` impl and per-field serde defaults so an old `config.json` missing new fields still parses. `load_config()` reads `<exe dir>/config.json` (via `crate::paths::get_exe_dir()`); if the file is missing it logs and uses defaults; if it exists but fails to parse it logs `Failed to parse config.json: … Using defaults.` and also uses defaults. `init_config()` stores the result in `static CONFIG: OnceLock<AutomationConfig>` once at startup, and `get_config() -> &'static AutomationConfig` reads it everywhere (about twenty call sites across `src/main.rs`, `src/automation/runner.rs`, `src/ocr/mod.rs`, `src/gui/*.rs`, `src/analysis/mod.rs`, `src/calibration/wizard.rs`). Nothing writes the global after startup. `src/automation/mod.rs` re-exports `get_config` and the config types. A "guard" below means the RAII value an `RwLock` hands out while a lock is held; the lock releases when the guard is dropped.

The four fields this plan exposes are `loading_timeout_ms: u64` (default 30000, no serde default attribute — the field is required in the file), `result_timeout_ms: u64` (serde default 30000), `capture_delay_ms: u64` (default 500, required in the file), and `max_click_retries: u32` (serde default 3).

**The waits.** `src/automation/detection.rs` has three blocking wait functions, each taking `&AutomationConfig` and an `abort: &dyn Fn() -> bool`: `wait_for_loading` (Skip button appears, then becomes enabled; bounded by `loading_timeout_ms`), `wait_for_result` (End button appears; bounded by `result_timeout_ms`), and `wait_for_start_page` (Start button appears; bounded by `loading_timeout_ms`). Each returns `Err(anyhow!("Timeout waiting for … after {}ms", …))` on expiry and `Err(anyhow!("Abort requested"))` when the abort flag is set. `anyhow` is the error crate used throughout; `anyhow::Error::downcast_ref::<T>()` recovers a concrete error type from it, which M2 relies on.

**The state machine.** `src/automation/state.rs` defines `AutomationState` (with `Error(String)` and `Aborted` variants), the `GameOps` trait (the seam between the state machine and the real game — `LiveGame` is the production implementation, `MockGame` in the `tests` module is a scripted fake with `VecDeque<WaitScript>` queues per wait), and `AutomationContext::step()`. The `WaitingForStartPage`, `WaitingForLoading` and `WaitingForResult` arms of `step()` call the matching `GameOps` wait and on `Err(e)` set `AutomationState::Error(format!("Loading wait failed: {}", e))` (or the start-page / result equivalents) unless `abort_requested()` is true, in which case they set `Aborted`. `AutomationState::description_ja()` renders `Error(msg)` as `エラー: {msg}`; `src/automation/runner.rs` copies that string into the shared progress struct every loop (`p.state_desc = ctx.state.description_ja()`), and the GUI shows it as the status line. `LiveGame` holds its own `config: AutomationConfig` clone, created by `runner.rs::start_automation_inner` from `get_config().clone()` once per invocation.

**The GUI.** `src/gui/mod.rs` holds `GuiApp` (the eframe app struct) and its `update()` frame function. Each frame draws, in order: a `TopBottomPanel` named `header_panel` (title; a right-to-left row with the フィードバック and 更新履歴 buttons; a small shortcut-hint label; the update notice), then the floating feedback and 更新履歴 windows, then `SidePanel::left("guide_panel")` (fixed 300 px guide image), then, if `self.state.show_live_chart`, `SidePanel::right("live_plot_panel")` (the live nine-box figure), then the `CentralPanel` holding the state-driven control panel (`render::render_control_panel` returns a `PanelActions` struct that `update()` dispatches to `handle_*` methods — controls are added by emitting a button, setting a `PanelActions` field, and dispatching it). `self.state.status.is_running()` is already computed near the top of `update()` as `automation_running`. GUI preferences live in `gui_settings.json` via `GuiSettings` (currently one field, `show_live_chart`); that file is NOT used by this plan. The feedback form's success toast pattern: a `sent_toast: Option<Instant>` slot, set on success, cleared after 4 s with `ctx.request_repaint_after(200 ms)` while visible, rendered as a green `✅ 送信しました` label in the header row. `src/gui/render.rs::render_count_input` shows the `DragValue` idiom used for the run count: `egui::DragValue::new(value).range(1..=9999).speed(1.0)` followed by a unit label.

**Tests.** The admin manifest makes the plain test harness need elevation; run tests as `GAKUMAS_NO_MANIFEST=1 cargo test` (the gate is in `build.rs`). The state machine, config, OCR and analysis modules have unit tests; anything driving the live game or the egui window is verified by hand. The build emits ~30 expected warnings; look for `^error` lines only. Before a release build run `powershell -ExecutionPolicy Bypass -File scripts/build.ps1` (it aborts early if the app is running, which would otherwise lock the exe at link time).

**Repository rules that apply.** Work on a feature branch off an up-to-date `main` (`feature/settings-tab-timing`), small commits with type prefixes (`feat:`, `fix:`, `docs:`), no coding-agent attribution, never `git add .`. Only make the changes this plan describes.


## Plan of Work

### M1 — Config seam

Goal: the config global can be replaced after startup, the file can be written from one shared function, and the app knows whether `config.json` was missing, loaded, or unparseable. Nothing user-visible changes in M1; the proof is the unit tests plus the app still launching and running a series exactly as before.

In `src/automation/config.rs`:

1. Change the global to `static CONFIG: OnceLock<RwLock<AutomationConfig>>` (import `std::sync::{OnceLock, RwLock, RwLockReadGuard}`). Add `static CONFIG_FILE_STATE: OnceLock<ConfigFileState>`.
2. Add a public enum `ConfigFileState { Missing, Loaded, Unparseable(String) }` (derive `Clone, Debug, PartialEq, Eq`), where `Unparseable` carries the serde or I/O error text. Document each variant: `Missing` = no file, defaults in use, saving will create it; `Loaded` = parsed; `Unparseable` = file exists but could not be read or parsed, defaults in use, saving must be refused.
3. Split `load_config()` into a pure-I/O function `pub fn load_config_from(path: &Path) -> (AutomationConfig, ConfigFileState)` that does the existing read/parse/fallback logic against the given path (keep the existing `crate::log` lines), and keep `load_config()` as the thin wrapper that resolves `<exe dir>/config.json` and calls it. A read error and a parse error both map to `Unparseable(text)`.
4. `init_config()` stores both results: `CONFIG.set(RwLock::new(cfg))` and `CONFIG_FILE_STATE.set(state)`.
5. Change `get_config()` to return `RwLockReadGuard<'static, AutomationConfig>` (read lock; recover a poisoned lock with `unwrap_or_else(|e| e.into_inner())`). Keep the `expect("Config not initialized…")` on the `OnceLock`.
6. Add `pub fn set_config(config: AutomationConfig)` (write lock, same poison recovery) and `pub fn config_file_state() -> ConfigFileState` (clone of the stored state; `Missing` if never initialised, which only happens in tests).
7. Add `pub fn save_config_to(path: &Path, config: &AutomationConfig) -> std::io::Result<()>` that serializes with `serde_json::to_string_pretty` (map the serde error to `io::Error::other`) and writes with `std::fs::write`, and `pub fn save_config(config: &AutomationConfig) -> std::io::Result<()>` that calls it with `<exe dir>/config.json`. The calibration wizard's own write is left untouched (it is dev-mode only; see Surprises & Discoveries).
8. Re-export `ConfigFileState`, `set_config`, `config_file_state`, `save_config` from `src/automation/mod.rs` alongside the existing `get_config` re-export.

Guard-lifetime audit, in the same milestone, because a long-lived read guard deadlocks the first save:

- `src/main.rs` line ~183: replace `let config = automation::get_config(); if config.developer_mode {` with `let developer_mode = automation::get_config().developer_mode; if developer_mode {`. This is the only binding whose scope spans the GUI event loop.
- Every other `let config = get_config();` (`src/main.rs` ~395/408/622/663/695/727, `src/ocr/mod.rs` 62/232/279/328, `src/calibration/wizard.rs` 359/532/619) lives inside a function or closure that returns promptly; they compile unchanged (field access and `&config` arguments deref-coerce from the guard). Confirm none of them calls something that could take the write lock — only the settings page (M3) does, and only on the GUI thread. `src/automation/runner.rs:264` `get_config().clone()` clones the struct and drops the guard on the same line. Field-access one-liners (`get_config().icon_regions`) drop the guard at the statement end.

Tests (in `config.rs`'s existing `tests` module; they need no elevation and no game):

- `load_config_from` on a path that does not exist returns `(AutomationConfig::default()-equivalent, Missing)`.
- `load_config_from` on a temp file containing `{ not json` returns `Unparseable(_)` and default values.
- `save_config_to` then `load_config_from` round-trips a config whose `loading_timeout_ms` was set to 90000, returning `Loaded`.
- `set_config` followed by `get_config()` observes the new `loading_timeout_ms` (this test initialises the global itself via `init_config`-equivalent internals; make `init_config` idempotent-safe for tests by using a helper that sets the locks if unset, or test through a tiny `#[cfg(test)]`-only `init_config_for_test(cfg)` — do not read the real exe-dir file in tests).

Use `std::env::temp_dir()` plus a unique file name for the temp files, and delete them at the end of each test.

### M2 — Typed wait timeout and Japanese status message

Goal: a wait that times out ends the series with the pointed Japanese message from the Decision Log; aborts and all other errors are unchanged.

In `src/automation/detection.rs`:

1. Add `pub enum WaitKind { StartPage, Loading, Result }` and `pub struct WaitTimeout { pub kind: WaitKind, pub limit_ms: u64 }` (derive `Debug, Clone, Copy, PartialEq, Eq`), with `impl std::fmt::Display` producing the existing English text (`Timeout waiting for Skip button after 30000ms` etc., used by `session.log`) and `impl std::error::Error`.
2. Replace the four `Err(anyhow!("Timeout waiting for …"))` returns with `Err(WaitTimeout { kind, limit_ms: config.… }.into())`. Phase 1 and phase 2 of `wait_for_loading` both use `WaitKind::Loading` (keep the phase in the log line written just before returning, if any; otherwise it is dropped — the phase is a detection detail the user never needs).
3. Add a pure function `pub fn timeout_message_ja(t: &WaitTimeout) -> String` producing exactly the three strings in the Decision Log, with the seconds rendered by a small `format_seconds_ja(ms: u64) -> String` helper: whole seconds as `30秒`, otherwise one decimal (`1.5秒`).

In `src/automation/state.rs`:

4. Add a private helper `fn wait_error_message(prefix: &str, e: &anyhow::Error) -> String` that returns `timeout_message_ja(t)` when `e.downcast_ref::<WaitTimeout>()` is `Some(t)`, else the existing `format!("{}: {}", prefix, e)`.
5. Use it in the three wait arms of `step()` in place of the `format!("Loading wait failed: {}", e)` family. The `Aborted` branch is untouched.
6. Extend `MockGame`'s `WaitScript` with `Timeout(WaitKind, u64)` whose `apply` returns `Err(WaitTimeout{..}.into())`.

Tests:

- `format_seconds_ja(30000) == "30秒"`, `format_seconds_ja(1500) == "1.5秒"`.
- `timeout_message_ja` for each `WaitKind` yields the exact Decision Log string for 30000 ms.
- State-machine test: queue `WaitScript::Timeout(WaitKind::Loading, 30000)` on `wait_loading`, step until `Ok(false)`, assert the state is `Error(msg)` with `msg` equal to the Loading string, and assert no `click_skip` call was recorded. A sibling test queues `WaitScript::Fail` and asserts the message still starts with `Loading wait failed:` (the unchanged path).
- Show the new state test red first by temporarily making `wait_error_message` ignore the downcast; restore.

### M3 — The 設定 tab

Goal: the user can view, edit, reset and save the four values from the GUI, with the guards from the Decision Log.

New module `src/gui/settings.rs` (add `mod settings;` in `src/gui/mod.rs`). It owns everything about the page except the two things that need `GuiApp`: the running flag and the config global calls, which are passed in or dispatched out, mirroring the `PanelActions` pattern.

    /// The four editable values in their DISPLAY units (seconds for the two
    /// timeouts; ms for the capture delay; a count for retries).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TimingSettings {
        pub loading_timeout_s: u64,
        pub result_timeout_s: u64,
        pub capture_delay_ms: u64,
        pub max_click_retries: u32,
    }

    pub const LOADING_TIMEOUT_RANGE_S: RangeInclusive<u64> = 5..=300;
    pub const RESULT_TIMEOUT_RANGE_S: RangeInclusive<u64> = 5..=300;
    pub const CAPTURE_DELAY_RANGE_MS: RangeInclusive<u64> = 0..=5000;
    pub const MAX_CLICK_RETRIES_RANGE: RangeInclusive<u32> = 0..=10;

    impl TimingSettings {
        /// Reads the four fields from a config, converting ms → whole seconds
        /// (integer division) and clamping every value into its range.
        pub fn from_config(cfg: &AutomationConfig) -> Self;
        /// Writes the four fields back (seconds × 1000), leaving every other
        /// field of `cfg` untouched.
        pub fn apply_to(&self, cfg: &mut AutomationConfig);
        /// The shipped defaults, i.e. `from_config(&AutomationConfig::default())`.
        pub fn defaults() -> Self;
    }

    /// Per-page UI state held on `GuiApp`.
    pub struct SettingsPage {
        /// What the controls edit.
        pub edit: TimingSettings,
        /// What is currently saved (in memory and on disk).
        pub saved: TimingSettings,
        /// Set on a successful save; shows 「✅ 保存しました」 for 4 s.
        pub saved_toast: Option<Instant>,
        /// Last save failure, shown inline until the next successful save.
        pub error: Option<String>,
    }

    /// What the page asked `GuiApp` to do this frame.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SettingsAction { None, Save }

    /// Draws the page. `running` disables the controls (Decision: next
    /// invocation only); `file_state` disables 保存 when `Unparseable`.
    pub fn render(ui: &mut egui::Ui, page: &mut SettingsPage, running: bool,
                  file_state: &ConfigFileState) -> SettingsAction;

`render` draws, top to bottom: a heading 「設定」; a weak line 「変更は次回の開始・続行・追加実行から適用されます」; when `running`, a line 「実行中は変更できません」; when `file_state` is `Unparseable`, the red warning from the Decision Log. Then, inside `ui.add_enabled_ui(!running, …)`, one `ui.horizontal` row per value: label, `DragValue::new(&mut page.edit.x).range(RANGE).speed(1.0).clamp_existing_to_range(true)`, unit label. Labels: 「読み込み待ちタイムアウト（開始ボタン・スキップボタンが押せるようになるまで）」 秒; 「結果画面待ちタイムアウト」 秒; 「結果撮影までの待ち時間」 ms; 「クリック再試行回数」 回. Then a row with 「保存」 (enabled only when `page.edit != page.saved && !running && file_state is not Unparseable`), 「初期値に戻す」 (enabled when `!running`; sets `page.edit = TimingSettings::defaults()`), the weak 「未保存の変更があります」 hint when `edit != saved`, the green toast while `saved_toast` is within 4 s, and `page.error` in red if set. Returns `SettingsAction::Save` when 保存 was clicked. Reset is handled inside `render` because it touches only local state.

In `src/gui/mod.rs`:

1. Add `#[derive(Clone, Copy, PartialEq, Eq)] enum MainTab { Run, Settings }` and two fields on `GuiApp`: `tab: MainTab` (initialised `Run`) and `settings: settings::SettingsPage` (initialised from `get_config()` in `GuiApp::new`, with `saved == edit`).
2. In the header panel closure, after the shortcut-hint label and before the update-notice `match`, draw the strip: `ui.horizontal(|ui| { ui.selectable_value(&mut self.tab, MainTab::Run, "実行"); ui.selectable_value(&mut self.tab, MainTab::Settings, "設定"); })`. (`self.tab` is a plain field, so mutating it inside the closure does not conflict with the immutable status match — the existing flags pattern is only needed for fields the closure also reads.)
3. Wrap the body: where the guide `SidePanel` begins, branch on `self.tab`. For `Settings`, draw only `egui::CentralPanel::default().show(ctx, |ui| { let action = settings::render(ui, &mut self.settings, automation_running, &config_file_state); … })` and then dispatch `SettingsAction::Save` to a new `handle_save_settings(&mut self, ctx)`. For `Run`, the existing three panels unchanged. Everything after the body (toast timers, channel polling, viewport resize) keeps running for both tabs. Read `config_file_state()` once per frame before the closure to avoid borrowing `self` twice.
4. `handle_save_settings`: `let mut cfg = crate::automation::get_config().clone();` (guard dropped at the semicolon) → `self.settings.edit.apply_to(&mut cfg)` → `match crate::automation::save_config(&cfg) { Ok(()) => { crate::automation::set_config(cfg); self.settings.saved = self.settings.edit; self.settings.error = None; self.settings.saved_toast = Some(Instant::now()); crate::log("Settings saved to config.json"); } Err(e) => { self.settings.error = Some(format!("⚠ 保存に失敗しました: {}", e)); crate::log(…); } }`.
5. Toast expiry: next to the feedback toast expiry code, clear `settings.saved_toast` after 4 s and request a repaint every 200 ms while it is set.

Tests (`settings.rs` `tests` module, pure functions only):

- `from_config` on defaults gives `{30, 30, 500, 3}`.
- `from_config` clamps: a config with `loading_timeout_ms: 1000` gives `loading_timeout_s: 5`; with `max_click_retries: 99` gives `10`.
- `apply_to` on a config with a non-default `brightness_threshold` changes only the four fields (assert the threshold is unchanged and `loading_timeout_ms == loading_timeout_s * 1000`).
- Round trip `from_config(apply_to(x)) == x` for an in-range value.

Manual acceptance is in the Validation section.

### M4 — Documentation and close-out

1. `README.md`: in both 使い方 and Usage add a short paragraph (after the numbered list) that the 設定 tab holds the automation timing values, that changes apply from the next run, and that the same values live in `config.json` for hand editing. Keep the existing folder-tree comment for `config.json`.
2. `CLAUDE.md`: under `src/gui/` add one sentence about the tab strip and `settings.rs` (edits a local copy; save writes `config.json` then `set_config`; disabled while running). Under `src/automation/` note that `get_config()` now returns a read guard that must not be bound across long-lived scopes (cite the `main()` case), that `set_config` exists, and that `detection.rs` timeouts are the typed `WaitTimeout` rendered by `timeout_message_ja`. Move this plan from Active to Completed at close-out.
3. CHANGELOG text for the next release (written into `CHANGELOG.md` only during the release procedure, per its header comment); draft it under Artifacts and Notes in this plan.
4. Run `/close-out` once the manual acceptance has passed.


## Concrete Steps

All commands run from the repository root `C:\Work\GitRepos\gakumas-rehearsal-automation`.

Branch (ask before any commit; branch creation itself is fine):

    git fetch
    git status -sb            # confirm main is not behind origin/main
    git switch -c feature/settings-tab-timing

Type-check and test after each milestone:

    cargo check 2>&1 | grep "^error"          # expect no output
    GAKUMAS_NO_MANIFEST=1 cargo test 2>&1 | tail -n 20
    # expect "test result: ok." with N passed, N = previous count + the new tests

Red-then-green for the M2 state test: comment out the `downcast_ref` branch in `wait_error_message`, run `GAKUMAS_NO_MANIFEST=1 cargo test wait_timeout`, observe the failure naming the assertion, restore, re-run, observe pass.

Release build for the manual acceptance:

    powershell -ExecutionPolicy Bypass -File scripts/build.ps1
    .\target\release\gakumas-rehearsal-automation.exe

Propose one commit per milestone (M3 may be two: page module, then wiring), messages such as `feat: mutable config global + ConfigFileState — settings-tab groundwork`, `feat: typed wait timeout with Japanese status pointing at 設定 tab`, `feat: 設定 tab — timing values editable with explicit save`, `docs: README/CLAUDE.md for the 設定 tab`.


## Validation and Acceptance

Unit tests: `GAKUMAS_NO_MANIFEST=1 cargo test` passes with the new tests listed under M1–M3, and the M2 state test was seen failing before its fix.

Manual acceptance on the release build, game running:

1. Launch. The header shows 「実行」 (selected) and 「設定」. The 実行 tab is pixel-identical to v0.11.0 apart from the strip.
2. Click 設定. The guide image, live chart and control panel disappear; the page shows the four fields with 30 / 30 / 500 / 3, 保存 disabled, no hint.
3. Drag 読み込み待ちタイムアウト to 90. The 「未保存の変更があります」 hint appears and 保存 enables. Click 実行 then 設定 again: the field still shows 90 (edits survive tab switches).
4. Click 保存. 「✅ 保存しました」 shows and fades within about 4 s; hint gone; `config.json` contains `"loading_timeout_ms": 90000` and every other field it had before (diff against a copy taken before step 1 — only that one line changes).
5. Restart the app. 設定 shows 90.
6. Click 初期値に戻す: fields read 30 / 30 / 500 / 3 and the hint reappears; 保存 writes the defaults back.
7. Set 読み込み待ちタイムアウト to 5 and save. Leave the game on the home screen (not the rehearsal start page). Click 実行 → ▶ 開始 with 1 run. After about 5 s the status line reads 「エラー: 開始画面待ちがタイムアウトしました（5秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます」 and `session.log` contains `Timeout waiting for rehearsal page after 5000ms`.
8. Start a real 3-run series on the rehearsal page, and while it runs open 設定: the fields are greyed out, 「実行中は変更できません」 shows, 保存 and 初期値に戻す are disabled. Return to 実行; the series completes normally.
9. Close the app, replace `config.json` with the text `{ broken`, launch. 設定 shows the red 「⚠ config.json の読み込みに失敗したため…」 line, 保存 stays disabled even after editing a field, and the file is byte-identical afterwards. Restore the real `config.json`.
10. Close the app, delete `config.json`, launch, change a value, 保存. The file is created and parses; launching again shows the saved value.


## Idempotence and Recovery

Every step is additive and re-runnable. M1 changes signatures but not behaviour; if a call site is missed, `cargo check` names it. If the GUI freezes on the first 保存, a read guard is being held somewhere long-lived — search `let config = .*get_config()` and shorten the binding. Manual steps 9 and 10 modify `config.json`: copy it aside first (`Copy-Item config.json config.json.bak`) and restore it after. The feature branch can be abandoned without touching `main`.


## Artifacts and Notes

Draft CHANGELOG entry for the next release (to be pasted during the release procedure; JP summary must stand alone as the update hover hint):

    ## vX.Y.Z — YYYY-MM-DD

    設定タブを追加し、読み込み待ちなどの待ち時間を画面から変更できるようにしました

    - 画面上部に「実行」「設定」のタブを追加しました。「設定」タブで、読み込み待ちタイムアウト（開始ボタン・スキップボタンが押せるようになるまで）、結果画面待ちタイムアウト、結果撮影までの待ち時間、クリック再試行回数を変更できます（「保存」を押すと config.json に保存され、次回の開始・続行・追加実行から適用されます）
    - 待ち時間がタイムアウトして停止したとき、どの待ち時間が超過したかと、設定タブで延ばせることをメッセージで案内するようになりました

    ### English
    - New header tab strip (実行 / 設定). The 設定 tab edits `loading_timeout_ms`, `result_timeout_ms`, `capture_delay_ms` and `max_click_retries` (timeouts shown in whole seconds, 5–300; delay 0–5000 ms; retries 0–10) with an explicit 保存 that writes `config.json` first and then updates the in-memory config; controls are disabled while a series runs and changes apply from the next invocation. Saving is refused when `config.json` exists but failed to parse at launch.
    - Wait timeouts are now a typed `WaitTimeout` (`detection.rs`); the state machine renders them as a Japanese message naming the tripped limit and the 設定 field that raises it. Aborts and other errors are unchanged.


## Interfaces and Dependencies

No new crates. `serde_json`, `anyhow`, egui 0.29 and `std::sync::RwLock` are already available.

In `src/automation/config.rs`:

    pub enum ConfigFileState { Missing, Loaded, Unparseable(String) }
    pub fn load_config_from(path: &Path) -> (AutomationConfig, ConfigFileState);
    pub fn init_config();                                   // unchanged signature
    pub fn get_config() -> RwLockReadGuard<'static, AutomationConfig>;
    pub fn set_config(config: AutomationConfig);
    pub fn config_file_state() -> ConfigFileState;
    pub fn save_config_to(path: &Path, config: &AutomationConfig) -> std::io::Result<()>;
    pub fn save_config(config: &AutomationConfig) -> std::io::Result<()>;

In `src/automation/detection.rs`:

    pub enum WaitKind { StartPage, Loading, Result }
    pub struct WaitTimeout { pub kind: WaitKind, pub limit_ms: u64 }   // Display + Error
    pub fn timeout_message_ja(t: &WaitTimeout) -> String;
    pub fn format_seconds_ja(ms: u64) -> String;

In `src/automation/state.rs` (private): `fn wait_error_message(prefix: &str, e: &anyhow::Error) -> String`; `MockGame`'s `WaitScript::Timeout(WaitKind, u64)`.

In `src/gui/settings.rs`: `TimingSettings`, the four `*_RANGE*` consts, `SettingsPage`, `SettingsAction`, `render` — signatures as written in M3.

In `src/gui/mod.rs`: `enum MainTab { Run, Settings }`; fields `GuiApp::tab`, `GuiApp::settings`; method `handle_save_settings(&mut self, ctx: &egui::Context)`.


## Revision notes

- 2026-09-24: Initial full draft after the grill-me session. Decision 9's message wording refined so each message names the 設定 field to raise (recorded inside the decision). Added the tenth decision (guard-returning `get_config`) and the two Surprises discovered while drafting.
