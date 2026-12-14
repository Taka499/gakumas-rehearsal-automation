# Keep one window-capture session open instead of opening one per capture

This ExecPlan is a living document. The sections `Progress`, `Surprises & Discoveries`, `Decision Log`, and `Outcomes & Retrospective` must be kept up to date as work proceeds. It is maintained in accordance with `docs/PLANS.md` (repository root).


## Purpose / Big Picture

During an automation series the app checks the game screen for buttons about three times a second, and every check captures the game window. Today each capture opens a brand-new Windows capture session and closes it again — about 50 sessions per rehearsal, about 100,000 over a 2,000-rehearsal series. Measured on 2026-11-28, opening a session gets steadily slower the more sessions the process has already opened: the time between button checks grew from 0.12 s at the start of a series to 0.28 s after 2,000 rehearsals in one app instance, and the app's memory grew about 0.18 MB per rehearsal without levelling off. Long series therefore get slower and slower, and the app has to be restarted to recover.

After this plan the app opens one capture session when a series starts, keeps it open, and takes each check's image from the frames that session is already delivering. A capture should then take roughly the time of one game frame or less, and — the point of the plan — stay that fast and keep memory flat for the whole series, however long. To see it working: run a series of at least 2,000 rehearsals in one app instance with developer mode on, and read `logs/perf_monitor.csv`: the capture time and app memory columns stay flat from start to end, and the session log's button-check rhythm does not slow down.


## Progress

- [x] (2026-11-29) Plan drafted on branch `feature/single-capture-session` (from `main` at the custom-OCR-model merge `ee16b1b`).
- [x] (2026-12-13) M1 part 1: probes written (`src/capture/screenshot.rs` test module `session_probes`); persistent-session prototype measured (60 fps cadence, ~12 ms wait + ~2 ms copy, limit never hit, memory flat over 2,000 requests); capture border seen by default and removed by `SetIsBorderRequired(false)` (developer-observed).
- [x] (2026-12-13) M1 complete: 60,000-capture comparison — per-capture sessions 17 → 60 ms and 73 → 212 MB (growth reproduced offline); persistent session ~15 ms and 84 MB flat. Promotion criterion met; D2's limit stays at 100 ms (never hit at 60 fps).
- [x] (2026-12-13) M2 implementation: persistent borderless session in `src/capture/screenshot.rs` (frame-arrived handler keeps the newest frame; pool recreated on resize), freshness rule as the pure `src/capture/freshness.rs` (3 tests, each shown red by a mutation: `>` for `>=`, limit replaced by timeout, timeout replaced by limit), `CaptureSessionHold` held by the automation thread; one-shot captures release the session. 189 unit tests pass. Codex review round 1 (2026-12-13): CHANGES REQUESTED — 1 P1 + 3 P2, all accepted and fixed per D4 (`caad896`). Codex round 2: LGTM (no findings; the round-1 fixes confirmed, no deadlock between the hold and the cache lock). Live check `capture_session_live_check` against the game (2026-12-13): one-shot full frame 721x1281 with the session released after it; 300 held back-to-back captures avg 8.9 ms (frame wait 7.7, copy 1.0); two threads capturing at once OK; session released when the hold dropped. M2 complete.
- [ ] M2: persistent session in `src/capture/screenshot.rs` behind the existing `capture_and_crop` interface, released at series end and after one-shot captures; tests; Codex review.
- [ ] M3: live acceptance — a ≥ 2,000-rehearsal series in one app instance with flat capture time and memory.
- [ ] Close-out.


## Surprises & Discoveries

- Observation (M1, 2026-12-13): an open WGC session on this machine (Windows 11 Home build 26300) draws a coloured (pinkish) border around the game window; `GraphicsCaptureSession::SetIsBorderRequired(false)` is accepted by this unpackaged app (no capability request needed) and removes the border while the session stays open. So the persistent session can be borderless and the border question needs no user decision.
  Evidence: `persistent_session_probe` with `PROBE_BORDER_SECS=30`, run twice; the developer watched the window with a stopwatch: border visible 0–30 s (default), gone from ~30 s (after `SetIsBorderRequired(false)`); the probe printed "SetIsBorderRequired(false) accepted".

- Observation (M1, 2026-12-13): the game delivers frames continuously at ~60 per second even on the static rehearsal start page, so a request rarely waits more than one frame. Over 2,000 requests (50 ms apart): wait for a frame at or after the request p50 10.3–12.1 ms, p95 14.2–14.8 ms; copy + crop p50 1.5–1.8 ms; the 100 ms "no newer frame" limit was never hit; private memory flat at 54 MB; the crop matched the per-capture path (180x102 skip region).
  Evidence: `persistent_session_probe` (`PROBE_N=2000 PROBE_BLOCK=500`): `CADENCE: 59.8 frames/s delivered`; `PERSIST 2000: wait p50 12.1 p95 14.8 ms, copy p50 1.6 ms, limit hits 0, frames 11038, private 54 MB`.


- Observation (M1, 2026-12-13): the growth reproduces offline, in a fresh test process, so it is not caused by anything else in the app — and the persistent session does not have it. Today's path (new pool + session per capture, device and item reused), 60,000 back-to-back skip-region captures: average 17.1 → 37.1 → 60.4 ms at 5,000 / 30,000 / 60,000, in the session phase (3.6 → 25.5 ms) and the first-frame phase (10.6 → 29.8 ms), private memory 73 → 212 MB and still rising. The prototype persistent session over the same 60,000 requests: wait p50 13.2–13.8 ms, p95 15.4–15.6 ms, copy p50 1.0–1.8 ms throughout, limit never hit, 59.8 frames/s delivered, private memory 72 → 84 MB by 25,000 and flat after. (Earlier offline probes up to 4,500 captures saw no growth because it is barely visible below ~10,000.) M1's promotion criterion is met.
  Evidence: `capture_session_growth_probe` (`PROBE_N=60000 PROBE_BLOCK=5000`, 2,256 s) and `persistent_session_probe` (`PROBE_N=60000 PROBE_BLOCK=5000 PROBE_SLEEP_MS=0`, 768 s), run back to back with the game on the rehearsal start page:
      GROWTH   5000: avg 17.1 ms [session 3.6 frame 10.6 copy 2.2] private 73 MB
      GROWTH  60000: avg 60.4 ms [session 25.5 frame 29.8 copy 3.9] private 212 MB
      PERSIST  5000: wait p50 13.2 p95 15.6 ms, copy p50 1.0 ms, limit hits 0, private 72 MB
      PERSIST 60000: wait p50 13.7 p95 15.5 ms, copy p50 1.7 ms, limit hits 0, private 84 MB

- Observation (M3 attempt 1, 2026-12-13): the persistent session did NOT stop the in-app slowdown. Session `output/20261213_061052` (release build of `4e67d88`, developer mode, one instance) stopped at 1,469/2,000 on a skip-button wait of 30 s (loading ran up to 29.9 s; the button matched 0.1 s after the limit). From `logs/perf_monitor.csv`, medians per tenth of the run: capture 18.1 → 118.5 ms, of which frame wait 14.8 → 97.0 ms and copy 1.7 → 21.2 ms (setup/session/close ~0: the session stayed open); captures per 10 s 128 → 60; app private memory 296 → 455 MB (~0.11 MB/rehearsal); handles flat (~780). Detection polls 0.13 → 0.32 s. Genshin (YuanShen.exe) ran on the same machine for the whole series, and the game's own loading got slower (median 16.4 s in iterations 1–250, 21.9–22.4 s after 500; the previous series, 2026-12-12, had 12.6 → 14.4 s). The "no frame newer than the request within 200 ms" reopen fired 1,839 times (~1.2 per rehearsal, flat over the run), only while waiting for the rehearsal page (1,485) or loading (354), i.e. on static screens — so in the app the game does not always present frames on static screens, unlike in M1.
  Then, with the same game instance (not restarted) and Genshin still running, a fresh test process (`capture_long_run_probe`, 3,000 held captures) measured 6.8–8.7 ms per capture, copy 0.9 ms, private memory flat at 70 MB. So the slow state belongs to the app process (or to objects it keeps), not to the game or the GPU.
  Then the series was resumed in the same app instance (16:58–17:08, iterations 1470–1489, loading timeout raised to 60 s). Its first sample shows new capture objects being created (setup 10.8 ms, session 3.4 ms averaged over 28 captures), yet captures were slow from the first sample: 136.7 ms (frame 91.2, copy 31.2), then 113–125 ms (frame 90–100, copy 19–23) — the same as before the stop. So the slow state is process-wide: it survives a new device, capture item, pool and session, and only a new process clears it. Something else in the app accumulates over hours and slows both frame delivery to the app and its GPU copy/map.

- Observation (M3 investigation, 2026-12-13): neither the performance monitor nor the OCR models cause it. `suspect_stress_probe` (test module `live_checks` in `src/capture/screenshot.rs`) runs one component on its own thread while the test thread makes held captures at ~5 per second, against the same game instance: with the monitor sampling every 100 ms (4,101 samples in 15 min, ~11 hours' worth at the app's 10 s interval) captures stayed at 12.0–13.5 ms and memory at 66–67 MB; with the OCR models reading a fixture screenshot nonstop (6,214 readings in 15 min, more than a 2,000-rehearsal series) 11.0–14.5 ms and 75–80 MB; control (captures only, 5 min) 12.3–13.5 ms. (A first monitor run reported no captures at all: the monitor's sampler takes and resets the capture statistics itself, so the probe now times its captures directly.)
  The run's per-thread CPU (`app_threads` in `logs/perf_monitor.csv`) shows two more things. The GUI thread (`main`) used more CPU as the series went on: 41.5 → 50.3 % of a core per quarter of the run (2026-12-12 series on the old capture code: 27.9 → 32.0 %), while that old series' captures also slowed (18.4 → 86.5 ms over 1,000 rehearsals). And from about rehearsal 490 an unnamed thread, with a different thread id in each sample, ran at ~96 % of a core in 1,787 of 3,685 samples; no such thread appears in the old-code series. Plausibly the frame-arrived handler's thread-pool thread working ever harder as frame handling slows, but not proven.

- Observation (M3 investigation, 2026-12-14): the GUI is not the cause either. The paused series was resumed in a NEW app instance with the app window minimized for the whole run (iterations 1490–2000; stopped once at 1820 on the 30 s skip-button wait — the 60 s setting was saved only afterwards, at 07:56 — and resumed in the same instance). The GUI thread dropped to 13–16 % of a core (vs 41–50 % visible), yet captures slowed at the same rate as in the first attempt: 15.6 → 47.6 ms over ~465 rehearsals (frame wait 13.3 → 34.5, copy 1.6 → 12.5), private memory 266 → 313 MB, and the ~96 % unnamed thread appeared again after ~280 rehearsals. The no-newer-frame reopen fired 2,463 times over the whole session. Remaining difference between the app and the flat probes: the probes ran at most 15 minutes against an idle game, while the app runs for hours and drives the game through screens. Next: a multi-hour control probe (captures only, app cadence) to tell time-in-process from game activity.

## Decision Log

- Decision D1: Keep the capture interface unchanged. Every caller keeps calling `capture::region::capture_region`, `capture::capture_gakumas_to_buffer` or `capture::capture_gakumas`, which all go through `src/capture/screenshot.rs::capture_and_crop`; only `capture_and_crop`'s inside changes.
  Rationale: about a dozen call sites (button detection in `src/automation/detection.rs`, result and start-page capture in `src/automation/state.rs`, the calibration wizard, the screenshot hotkey) depend on "returns the window as it is now"; keeping one entry point keeps the change reviewable and the behaviour testable in one place.
  Date/Author: 2026-11-29, agent (drafting).

- Decision D2: A capture must return a frame that is current at the moment it was requested, as today. The design keeps the newest delivered frame at all times (a frame-arrived callback replaces the held frame with each new one) and, on a request, waits briefly for a frame whose timestamp is at or after the request; if none arrives within a short limit, the held newest frame is used, because Windows only delivers new frames when the window's content changes, so "no new frame" means "nothing changed". The exact limit is set from M1's measurement of the game's frame cadence.
  Rationale: button detection compares the screen against reference images and counts consecutive matches (`detection_confirm_count`); a stale image could confirm a button that has already gone, or miss one that just appeared. Simply reading "whatever is in the pool" is unsafe: a frame pool holds a fixed number of frames and drops newer ones when full, so a pool that is not drained continuously holds old frames.
  Date/Author: 2026-11-29, agent (drafting).

- Decision D3: The session exists only while it is needed. The automation runner releases it when a series ends (normally, by abort, or by error), and one-shot captures (screenshot hotkey, calibration tools) release it right after their capture. Between series no session is open.
  Rationale: an open session makes Windows copy every game frame into the app's frame pool, which costs GPU time while nothing reads it, and on Windows 11 an open session may draw a yellow capture border around the game window (see M1). Releasing at series end also bounds any growth that remains to one series.
  Date/Author: 2026-11-29, agent (drafting).

- Decision D4 (amends D2): a capture never uses a frame delivered before its request. If the session has frames but none at or after the request within 200 ms (`FRESH_LIMIT`), the capture drops the cached objects and retries once with a new session, whose frames are all after the request (the request time is taken before any session is opened). A window resize likewise reopens the session at the new size instead of calling `Direct3D11CaptureFramePool::Recreate`. The frame's size is checked and the frame copied under one lock, and the last `CaptureSessionHold` decrements its count under the `RESOURCES` lock.
  Rationale: Codex review of the M2 implementation (2026-12-13). (1) D2's "no new frame means nothing changed" does not hold when the session itself stalls or the frame-arrived handler is delayed: the fallback could then return a pre-request image indefinitely, which breaks button detection after a click. M1 showed the game delivers ~60 frames per second even on static screens, so the stale case should not occur in normal play; reopening costs one session setup when it does, and its "Capture failed (no frame newer than the request …); retrying" line in the session log makes it visible in M3. (2) Between the size check and the copy the handler could swap in a frame of another size, and after `Recreate` a frame from the old pool could still be published; reopening the session gives the new frames a new slot, so no old-pool frame can reach a capture. (3) A hold dropped to zero before taking the lock could close the session of a hold taken meanwhile on another thread.
  Date/Author: 2026-12-13, agent.

## Outcomes & Retrospective

(Not started.)


## Context and Orientation

This is a Rust Windows application (`Cargo.toml`, Rust 2024 edition). It finds the game window (`gakumas.exe`), clicks through rehearsals automatically, captures the window to detect buttons and to save the result screenshot, and reads the scores with an embedded OCR model. Build and test conventions are in the repository-root `CLAUDE.md`. The most important here: build tests with `GAKUMAS_NO_MANIFEST=1 cargo test` (otherwise the admin manifest makes the test binary demand elevation); build releases with `powershell -ExecutionPolicy Bypass -File scripts/build.ps1`, which aborts quickly if the app is running; about 16 compiler warnings are expected and are not regressions.

Window capture uses Windows Graphics Capture (WGC), the Windows API for capturing a window's pixels through the GPU. Its pieces, as they appear in `src/capture/screenshot.rs`: a D3D11 device and immediate context (the GPU handle and its command queue; `create_d3d11_device`), a WinRT wrapper of that device (`create_direct3d_device`), a capture item that names the window (`create_capture_item`), a frame pool (`Direct3D11CaptureFramePool::CreateFreeThreaded`, a small ring of GPU textures that Windows fills with the window's frames; "free-threaded" means its events and methods may be used from any thread), and a capture session (`CreateCaptureSession` + `StartCapture`), which tells Windows to start delivering frames into the pool. A delivered frame (`Direct3D11CaptureFrame`) carries a GPU texture, its content size, and a timestamp (`SystemRelativeTime`, on the same clock as `QueryPerformanceCounter`). To read pixels, the code copies the frame's texture into a CPU-readable "staging" texture and maps it (`copy_and_crop`).

Today (`capture_and_crop` → `capture_with` → `capture_frame`): the device, context, wrapper and capture item are created once per window and cached in the static `RESOURCES` mutex, which also serializes captures (the immediate context is not thread-safe). Every capture then creates a new frame pool and session, waits up to 5 s (`FRAME_TIMEOUT`) for the first frame, copies and crops it, and closes the frame, session and pool. A frame timeout is returned as the typed error `FrameTimeout` and not retried; any other error drops the cache and retries once with fresh objects. Per-phase timings (setup, session, frame, copy, close) are accumulated per request and published to the developer-mode performance monitor (`src/perf_monitor.rs`, columns `cap_setup_ms` … `cap_close_ms` in `logs/perf_monitor.csv`) through `take_capture_stats`. The `unsafe impl Send for CaptureResources` next to the struct carries the argument for why moving these objects between threads is sound (multithreaded apartment, mutex-guarded context); any new field must fit that argument or extend it.

The history that leads here, all on the developer machine: until 2026-11-26 every capture also created a new D3D11 device and capture item (~170 of ~190 ms per capture), and inside the app captures doubled in cost over a series while memory grew ~5 MB per rehearsal. Reusing the device and item (commit `a602e57`) cut a capture to ~17 ms at the start of a series. The same app instance was then run to 2,000 rehearsals (session `target/release/output/20261126_220707`, `logs/perf_monitor.csv`, process 87596): the capture time rose 21 → 81 → 125 → 167 → ~190 ms at rehearsals 1 / 500 / 1,000 / 1,500 / 2,000, entirely in the "session" phase (opening the session, 4 → 89 ms) and the "frame" phase (waiting for its first frame, 11 → 96 ms) while copying stayed at 3–4 ms; memory rose 227 → 559 → 829 MB. Offline probes in a fresh test process were flat for up to 4,500 captures, so the growth has only been seen in long in-app runs; whether a longer offline probe reproduces it is M1's first question.

The capture callers that matter for freshness: `src/automation/detection.rs` polls a small region (Start, Skip or End button) every 100–200 ms and compares its colour histogram with a reference image, requiring several consecutive matches; `src/automation/state.rs::capture_result` saves the full result screen once per rehearsal; `state.rs::capture_start_page` takes two full captures 200 ms apart and compares the idol portraits until they stop moving.


## Plan of Work

M1 — prototyping, offline, against the running game (the developer opens the game; nothing is clicked). Two ignored tests in `src/capture/screenshot.rs`, both temporary and removed before M2's commit unless they prove worth keeping. The first, `capture_session_growth_probe`, runs the current code for a long time (e.g. 60,000 captures, ~20 minutes) and prints the per-phase averages and private memory every 2,000 captures; if the session and frame phases grow as they did in the app, the growth is reproducible offline and M2 can be evaluated in minutes instead of a two-day live run; if they stay flat, record that and rely on M3. The second, `persistent_session_probe`, builds a prototype persistent session: pool with 2 buffers, a `FrameArrived` handler that takes the new frame with `TryGetNextFrame` and replaces a held `Option<Direct3D11CaptureFrame>` behind a small mutex (closing the previous one), and a request function that records `QueryPerformanceCounter`, waits until the held frame's `SystemRelativeTime` is at or after that instant (polling every 1 ms up to a limit), then copies and crops it. It measures and prints: the game's frame cadence while it shows the rehearsal start page and while it animates (frames per second delivered); request latency (median, 95th percentile); how often the limit is hit on a static screen; private memory and latency over a long run (same length as the first probe); and whether a yellow capture border is drawn around the game window while the session is open, with and without setting `GraphicsCaptureSession::SetIsBorderRequired(false)` (a Windows 11 API; record whether it is accepted for this unpackaged app). The developer looks at the game window during the probe to report the border. Promotion criterion: the prototype's latency is at most a few game frames, its memory and latency are flat over the long run, and the border is absent or removable. If the border cannot be removed, stop and ask the user whether a visible border during series is acceptable (it would replace today's per-capture flicker, if any) before M2. Record all numbers in Surprises & Discoveries and set D2's limit from the measured cadence.

M2 — implementation. In `src/capture/screenshot.rs`, add to `CaptureResources` the long-lived frame pool, session, `FrameArrived` registration token, and the shared "newest frame" slot; create them on first use together with the device and item; replace `capture_frame`'s per-capture pool/session with the request function from M1 (wait for a frame at or after the request time, else use the newest held frame; `FrameTimeout` when no frame at all has arrived within `FRAME_TIMEOUT`). Keep the resize rule: when a frame's content size differs from the pool size, recreate the pool (`Direct3D11CaptureFramePool::Recreate`) at the new size and wait for the next frame. Keep the error rule: any error other than `FrameTimeout` drops the whole cache (closing session and pool) and retries once. Add `pub fn release_capture_resources()` that drops the cache (closing session and pool), and call it at the end of a series in `src/automation/runner.rs` (on every exit path of the automation thread) and after the one-shot captures in `capture_gakumas` and the calibration wizard (`src/calibration/wizard.rs`). Re-state the `unsafe impl Send` argument for the new fields (the pool and session are WinRT objects created free-threaded in the multithreaded apartment; the frame slot is behind its own mutex because the callback runs on a Windows thread-pool thread). Rename the timing phases if their meaning changes ("session" becomes the wait for a fresh frame; keep `perf_monitor.csv` columns stable or rotate the file by header as `rotate` already does) and update `CLAUDE.md`'s GPU Pipeline note. Unit tests: the pure parts (the freshness rule — given a request time, a held frame's time and a limit, decide wait/use — as a small function with tests, mutation-checked); the live behaviour stays in an ignored test like M1's. Run `/codex-review`.

M3 — live acceptance. Release build, then a series of at least 2,000 rehearsals in one app instance with developer mode on (pauses and resumes are fine; restarting the app is not). Read `perf_monitor.csv` and the session log.


## Concrete Steps

Working directory: repository root `C:\Work\GitRepos\gakumas-rehearsal-automation`, Git Bash. The game must be running for the probes.

    GAKUMAS_NO_MANIFEST=1 cargo test --release capture_session_growth_probe -- --ignored --nocapture
    GAKUMAS_NO_MANIFEST=1 cargo test --release persistent_session_probe -- --ignored --nocapture
    GAKUMAS_NO_MANIFEST=1 cargo test                      # all unit tests
    powershell -ExecutionPolicy Bypass -File scripts/build.ps1

Run long probes in the background with their output in a file, and if a probe is stopped early, check `tasklist` for an orphaned `gakumas_rehearsal_automation-*.exe` test process (it keeps the release test binary locked and the next build fails with linker error 1104); end it before rebuilding.


## Validation and Acceptance

M1 is accepted when the numbers above are recorded and the promotion criterion is met (or the user has decided the border question). M2 when all unit tests pass, the freshness-rule tests fail when the rule is broken (watch red, restore), a live ignored test shows captures correct (a full 720x1280 frame of the game, regions matching the old path's crops) and fast, the session is released at series end (no capture session open after a series — visible as no further frames delivered / the border gone), and Codex returns LGTM. M3 when one app instance completes at least 2,000 rehearsals and `perf_monitor.csv` shows capture time and private memory flat (within noise) from the first few hundred rehearsals to the end, the median time between button checks in the session log does not rise across the series, and all rows are read as before (recovery values as usual, no capture errors in `session.log`).


## Idempotence and Recovery

The probes only read the game window; they can be rerun freely. The change is confined to `src/capture/screenshot.rs` plus release calls; reverting the M2 commit restores the per-capture session path exactly (it is the code at `ee16b1b`).


## Artifacts and Notes

The 2,000-rehearsal measurement that motivated this plan (`logs/perf_monitor.csv`, process 87596, session `20261126_220707`):

    rehearsal   button-check median   capture avg   session / frame phase   private memory
    500         0.18 s                81 ms         35 / 42 ms              559 MB
    1,000       ~0.21 s               125 ms        57 / 63 ms              667 MB
    1,500       ~0.26 s               167 ms        76 / 85 ms              746 MB
    2,000       0.28 s                ~190 ms       89 / 96 ms              829 MB


## Interfaces and Dependencies

No new crates; the WGC types are already in the `windows` crate features used by `src/capture/screenshot.rs` (`Graphics_Capture`, `Graphics_DirectX_Direct3D11`, `Foundation`). `GraphicsCaptureSession::SetIsBorderRequired` and `Direct3D11CaptureFramePool::Recreate` may need additional feature flags or a newer API contract; check in M1.

At the end of M2, in `src/capture/screenshot.rs`:

    pub(crate) fn capture_and_crop(hwnd: HWND, crop: CropBox, verbose: bool) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>>;  // unchanged signature
    pub fn release_capture_resources();
    pub fn take_capture_stats() -> CaptureStats;   // unchanged
    fn freshness(request_qpc: i64, newest_frame_qpc: Option<i64>, waited: Duration, limit: Duration) -> Freshness;  // pure, tested
    enum Freshness { Use, Wait, UseNewestUnchanged, NoFrameYet }
