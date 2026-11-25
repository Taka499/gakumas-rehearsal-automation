# Replace Tesseract with a project-trained OCR model

This ExecPlan is a living document. The sections `Progress`, `Surprises & Discoveries`, `Decision Log`, and `Outcomes & Retrospective` must be kept up to date as work proceeds. It is maintained in accordance with `docs/PLANS.md` (repository root).


## Purpose / Big Picture

The app reads rehearsal scores from screenshots of the game's result screen. Today it does so by shelling out to a bundled copy of the general-purpose Tesseract OCR engine (a 30 MB zip embedded in the exe and extracted next to it on first run), then repairing Tesseract's characteristic mistakes with a checksum solver. Tesseract was never designed for this screen: when two adjacent scores are both at least 1,000,000 the game draws them touching, Tesseract loses or misreads digits at the junction, and the app needs multi-threshold retries, a digit-stream fallback, and a human review step to recover. About 0.9% of screenshots still end up flagged for manual checking.

After this plan the app reads the score rows and stage totals with a small neural network trained on the project's own 64,780 historical screenshots. The network is embedded in the exe and run in pure Rust on the CPU; there is no Tesseract, no extraction to disk, and no 30 MB zip. A prototype (see Surprises & Discoveries) already agreed with existing labels on 99.88% of held-out stage rows after five epochs and found wrong human-verified labels that Tesseract had produced. Users see the same results screen and CSVs as before, with fewer rows needing review; developers gain a reproducible training pipeline (`ml/ocr_model/`) and a one-button way to push adjudicated label corrections back into past sessions.

To see it working at the end: run an automation series against the game, then open the review window. Rows read by the model appear exactly as before; the session log lines read `OCR stage N: scores=[...] total=Some(...) (ok)` without any Tesseract mention, and no `tesseract/` folder is created next to a fresh install.


## Progress

- [x] (2026-11-18 14:30Z) Investigation and prototype: data survey, scratch CRNN trained on the GPU (results in Surprises & Discoveries).
- [x] (2026-11-18 17:30Z) Design interview (`/grill-me`): decisions D1–D10 recorded in the Decision Log.
- [x] (2026-11-18 17:35Z) Branch `feature/custom-ocr-model` created from up-to-date `main`; this plan drafted.
- [x] (2026-11-18 19:00Z) M1: training pipeline in `ml/ocr_model/` (prep, labels, overrides, train, export, disagreement renders) — committed 2c0739f.
- [x] (2026-11-19 05:30Z) M1: two-model split (D14), schedule fix (D15), RAM-loaded crops; row_v1 (holdout 99.94%) and total_v1 (99.97%) trained and exported; checksum `hint` tool added.
- [x] (2026-11-19 09:00Z) M1: Codex review (3 rounds, all findings accepted; D16, D17) — fixes committed b4734f2.
- [x] (2026-11-19 09:20Z) M1: first adjudication pass — 97 pred / 3 label verdicts user-approved, applied (5a3637e); re-prep with fixed-width inputs; row_v2 and total_v2 retrained (3 epochs, foreground — see Surprises) and shipped to `resources/model/` via LFS. M1 complete.
- [x] (2026-11-20 07:30Z) M2: tract-onnx spike — `src/ocr/model.rs` embeds both models, preprocessing byte-identical to Python on 42 fixture crops (incl. a new 720x1280 fixture `tests/fixtures/model_parity/`), logits within 1e-3 of ONNX Runtime, decoded text identical, LFS-pointer guard; release timing row 17.6 ms / total 10.9 ms per crop (criterion < 20 ms). Greedy CTC decoding and `read_region` pulled forward from M3. Promotion criterion met — tract kept (D4).
- [x] (2026-11-20 08:30Z) M3: `src/ocr/model.rs::ocr_screenshot_model` reads rows + totals, `stage_from_readings` feeds `reconcile_stage` (or `reconstruct_from_digits` for merged tokens); all six overlap fixtures read directly as `Ok` (Tesseract needed the solver for five), the 720x1280 fixture reads all three stages `Ok`; 193 Rust tests pass. Not yet wired into the app (M6).
- [x] (2026-11-20 08:50Z) M4: replay tooling — `read_screenshot_model` (quiet, returns raw readings), ignored test `ocr_model_replay` (26 threads, 6182 screenshots in 88 s), `ocrmodel.replay prepare|report` with tests (D18).
- [x] (2026-11-20 10:30Z) M4: replay over 6182 rows (6035 held-out, 147 human-checked) — gate PASSED. Model 0 flagged rows vs Tesseract 186, 0 silently wrong (Tesseract 11), 0 errors, 0 wrong stages; 441/441 human-checked stages correct. The 39 unverified Tesseract-flagged held-out rows (117 stages) were adjudicated by the user on a one-off HTML review page: all 117 'pred' (115 confirm the shared value, 2 confirm the model over Tesseract) → `label_overrides.csv` now 214 rows.
- [x] (2026-11-21 03:00Z) M5 code: `src/automation/label_overrides.rs` (strict parser, pure `apply_to_rows`, I/O `apply_to_sessions`; 13 tests after the Codex review (D20), mutation-checked — one surviving mutant exposed a redundant condition, removed), developer-mode section on 設定 (`src/gui/settings.rs`), worker-thread run + chart regen + live refresh (`src/gui/mod.rs`); `legacy_tray` flag (D19). Dry run on copies of the real sessions (ignored test `label_overrides_dry_run`): 214 overrides → 136 rows in 26 sessions (repaired→manual 90, flagged→verified 37, ok→manual 3, flagged→manual 2, and 4 human-checked rows — 2 manual, 2 verified — corrected to the first pass's adjudicated values), 0 unmatched/ambiguous/failed, second apply 0 rows.
- [x] (2026-11-21 05:14Z) M5 acceptance: user pressed 「ラベル修正を適用」 in the real app (developer_mode on, GUI started — D19 works): 「26セッションの136行を更新しました」 in 1.6 s incl. chart regeneration. Verified on disk: all 214 overridden stages equal their override (111 stages verified, 103 manual), `rehearsal_data.csv` equals `results.csv` in all 26 sessions, no session's statistics older than its CSV. Second press not in the log; idempotence shown instead by the dry run on the updated data (0 rows, 0 resyncs). M5 complete.
- [x] (2026-11-21 06:00Z) M6 code: `ocr_worker.rs` and the tray OCR-test hotkey call `ocr_screenshot_model`; with `developer_mode` the worker also runs Tesseract and appends disagreeing stages to `<session>/ocr_shadow.csv` (`src/automation/ocr_shadow.rs`, pure `disagreement_lines` + header-once append; 3 tests). Worker test `worker_records_model_reading` feeds an overlap fixture through the queue and expects the model's `ok` — mutation-checked: with Tesseract the row is `repaired` (a first version on the 720x1280 fixture did not discriminate, since Tesseract reads that one correctly too). 211 tests pass.
- [x] (2026-11-21 12:00Z) M6 live series `20261121_055038`: 1000 rehearsals (3000 stages) read by the model with the Tesseract shadow on — 0 disagreements (no `ocr_shadow.csv` written), all 1000 rows `ok`.
- [x] (2026-11-21 18:30Z) M6 second live series `20261121_123448` (800 rehearsals, 2400 stages, with the performance monitor on): 2 shadow disagreements, both the model right on screen (iter 516 stage 3: 366,572 — Tesseract `repaired` to 366,578; iter 610 stage 1: 596,122 — Tesseract `repaired` to 596,124; the model's rows satisfy the on-screen totals, Tesseract's do not); all 800 model rows `ok`. One stall at iteration 443 (15:01) was a game freeze — the Skip button never appeared and the 30 s wait timed out; resumed at 16:07 with no data lost. No compositor stall in 5 h 47 min (max `DwmFlush` 9.4 ms). **M6 accepted by the user (2026-11-21)**: across both series 1,800 rehearsals / 5,400 stages, 0 model silent-wrong.
- [x] (2026-11-21 12:30Z) Developer-mode performance monitor (D22): `src/perf_monitor.rs` samples every 10 s into `logs/perf_monitor.csv` and logs `PERF:` warnings when the compositor stalls; 7 tests (mutation-checked) + ignored live sample.
- [x] (2026-11-21 20:30Z) M7 code: removed `src/ocr/engine.rs`, `setup.rs`, `extract.rs`, the Tesseract pipeline and its thresholds from `src/ocr/mod.rs` (now only `StageReadout` without the unused `bonuses` field), `threshold_bright_pixels`/`blue_mask` from `preprocess.rs` (only `crop_region` remains), the developer-mode shadow (`src/automation/ocr_shadow.rs`, worker `shadow` parameter), `ensure_tesseract` from `main.rs`, `paths::get_tesseract_dir`, `OcrRegions.bonus`, `resources/tesseract.zip`, the `regex` crate, and the Tesseract-only scripts (`scripts/prepare-tesseract.ps1`, `debug_total_bonus.py`, `region_tuner.py`). The full Tesseract pipeline and those scripts are preserved on local branch `archive/tesseract` (at 434854d, the last commit where they were intact; user's choice instead of plain deletion). Legacy config fields (`ocr_threshold`, `total_threshold`, `bonus_regions`, `bonus_blue_min`, `bonus_br_margin`) are kept so existing `config.json` files load and round-trip, documented as unused. The Tesseract e2e tests became model tests: `model_reads_retry_and_shrink_to_fit_fixtures` (the 2 score-retry and 6 shrink-to-fit field screenshots, all exact and `Ok`, not ignored) and an `ocr_folder_dump` on the model; the full-session replay is `ocr_model_replay`. `/debug-ocr` and `scripts/debug_ocr_regions.py` now show score-row and total crops plus the exact model input (verified byte-identical to the parity fixture on all 6 crops of an overlap fixture; the region-to-pixel math reproduces Rust's `f32` arithmetic, per the Codex review D23). README, CLAUDE.md, the release command's install line and `package-release.ps1` updated. 185 Rust tests pass (Tesseract parser/threshold tests removed with their code); compiler warnings 28 → 17.
- [ ] M7 acceptance: release build without `tesseract.zip` runs a live series that records correct scores, and a fresh folder gets no `tesseract/` (no code path creates it any more).
- [x] (2026-11-21 19:00Z) Monitor fix: `dwm_frames` dropped (the compositor frame counter does not move on Windows 11) and `dwm_cpu_pct` read through the PDH counter `\Process(dwm)\% Processor Time` (the elevated app could not open `dwm.exe` for process times, so the column was always 0); a file written with an older header is set aside at launch.
- [ ] M8: app memory growth during a series found and fixed (see Plan of Work).
- [x] (2026-11-25 21:30Z) M8 step 1 — evidence and instrumentation. The growth comes with a user-visible slowdown: the median time between button checks was 0.29 s flat on the Nov 16 pre-branch build, 0.40→0.66 s across the M6 series, 0.61→1.34 s across the Nov 24 M7 series, and ~1.0 s from the start on Nov 25, when the same app instance (up since Nov 24, 2.3 GB private at the series start, 2.8 GB at the end) ran a second series. Ruled out offline: a capture costs 179–222 ms in a fresh process and stays flat over 2,000 captures (memory ~57 MB, handles flat), and 800 model reads in one process change neither capture time nor memory (47→55 MB) — so neither the capture path nor the model is the cause. The live chart re-renders only on a new score and drops its old texture. The app used ~1.2 cores throughout a run. Added: named threads (`automation`, `ocr-worker`, `hotkeys`) and an `app_threads` column in `perf_monitor.csv` (the app's three busiest threads, percent of one core; the GUI thread is `main`), so the next series attributes the CPU to a thread.
- [x] (2026-11-26 01:00Z) M8 step 2. A fresh instance (no developer mode) reproduced it: across a 170-iteration series the median poll interval rose steadily 0.34 → 0.48 s and private memory reached 927 MB (~5 MB per iteration) — so neither the performance monitor nor long uptime alone is needed. Further offline probes, all flat: 500 live box-plot renders with portraits (4 ms each, memory settles at 20 MB); the per-poll work is capture + resize + histogram + one log append, and the logger opens/appends/closes with no buffer. The full result screenshot is dropped after `img.save`. Since a per-poll leak would be ~50× larger, the retained ~5 MB is per iteration. Found on the way: `build.rs` copied the repository `config.json` over `target/<profile>/config.json` on every build-script rerun (e.g. after a `Cargo.toml` change), which silently reset the developer's `developer_mode` (that is why the 170-iteration run had no monitor); fixed to copy only when the target has no config (verified: a marker in the target config survives a forced rerun, and is overwritten with the guard removed). Added capture timing: `capture::screenshot::take_capture_stats` (count and total µs since the last call, from atomics in `capture_and_crop`) and `captures`, `capture_ms_avg` columns in `perf_monitor.csv`, to tell whether captures themselves slow inside the app.
- [ ] Close-out (`/close-out`): ADRs (supersede `docs/adr/0005`; record the bonus narrowing against `docs/adr/0006`), CLAUDE.md snapshot.


## Surprises & Discoveries

- Observation: the dataset is large and extremely uniform. 231 sessions, 64,780 screenshots; every screenshot is either 720x1280 or 721x1281 pixels. 43,148 screenshots have the 13th CSV column `recovery` (values: ok 38,883; repaired 3,745; flagged 373; manual 99; verified 48). Older rows lack the column and may contain silent overlap misreads, so they are excluded from training.
  Evidence: scratch survey script over `target/release/output/`, 2026-11-18.

- Observation: a stage that had fewer than three scoring characters shows an em-dash "—" in the empty slots; the CSV stores those slots as `0`. The model must learn a dedicated dash token, otherwise every such row is discarded (or mislabelled as the digit 0).
  Evidence: rendered crops, session rows like `323424,0,0`.

- Observation: a conv-only CRNN (1.17M parameters) reading a whole 28x720 score-row crop reached 99.95% exact-row agreement with the CSV labels on a temporal holdout after one epoch, and 99.88% (ok 13370/13374, repaired 1015/1029) on a 12-random-session holdout after six epochs. The temporal holdout (latest 10% of sessions) contained zero `repaired` rows, so it never tested the overlap case; held-out sets must be drawn from random sessions.
  Evidence: scratch `train8.log`:
      ep3 loss 0.0004 hold 0.99819 {'ok': '13361/13374', 'repaired': '1016/1029'}
      ep5 loss 0.0002 hold 0.99875 {'ok': '13370/13374', 'repaired': '1015/1029'}

- Observation: the human-checked rows (`verified`/`manual`) are not perfectly correct. Of the five such stages the one-epoch model disagreed with, three were wrong labels and the model was right (505,525/408,101 labelled 505,524/408,102; 731,508/415,671 labelled 731,507/415,672; 1,001 labelled 1,004). Each wrong label is a ±1 swap that preserves the stage total — a solver repair a human confirmed without noticing. The two genuine model errors were both at an overlap junction (a units digit hidden under the next number; a leading "2," read as "1," because nearly all millions in the data start with 1).
  Evidence: scratch `gold_wrong.png` crops, inspected visually.

- Observation: the full eight-epoch prototype run finished at 99.896% exact-row agreement on the 14,403 held-out stage rows (ok 13371/13374, repaired 1017/1029), still 5 disagreements on the 441 human-checked stages, and 110 disagreements on the 113,481 training stages (candidate label errors for adjudication).
  Evidence: `train8.log`: `FINAL hold 0.99896 {'ok': '13371/13374', 'repaired': '1017/1029'} wrong=15`.

- Observation: `torch.onnx.export` crashes on this machine with `UnicodeEncodeError: 'gbk' codec can't encode character '✅'` because the Windows console code page is GBK and the exporter prints an emoji. Run every `ml/ocr_model` script with `PYTHONUTF8=1` (set it in the scripts' entry point or the environment).
  Evidence: traceback at the end of `train8.log`.

- Observation: the remaining model misses were mostly two five-digit numbers merged with the separating space lost (for example `7637042812` for `76370 42812`), shrinking with more epochs.

- Observation: loading the whole 2.6 GB crop array into RAM (plus Windows' other load) drove the machine low on memory; epoch time rose from ~175 s to ~2,000 s and the harness reaped the job. Epoch 1 also diverged to 0% accuracy at the one-cycle learning-rate peak of 2e-3 before recovering. The real pipeline must stream from a memory-mapped array and use a lower peak learning rate.
  Evidence: `train8.log` epoch timings 175 s, 391 s, 2431 s, 4465 s; `ep1 loss 2.5940 hold 0.00000`.

- Observation: the first full M1 run (joint rows+totals, one-cycle schedule, gradient clip 5) sat at 0% held-out accuracy with mean loss 5.9 then 4.5 for two epochs. 400-step comparisons (constant lr 1e-3, batch 128, seed 0) gave inconsistent results — escape from the all-blank phase is fragile — and an 800-step joint run exposed the BatchNorm blend:
  Evidence (`data/ablate.out`, `data/ablate2.out`, scratch):
      rows only, no clip       last50 loss 0.0046  hold row 0.982
      rows only, clip 5        last50 loss 2.4190  hold row 0.000
      rows+totals, no clip     last50 loss 4.9315  hold row 0.000 total 0.000
      rows+totals, clip 5      last50 loss 0.1042  hold row 0.584 total 0.904
      joint warm300 seed0      last50 loss 0.0009  hold row 0.373 total 1.000   <- trained, but eval breaks rows
  Led to D14 (two models) and D15 (schedule).

- Observation: stopping a background job from the agent harness kills the shell but not the Python process `uv run` spawned; the orphan kept the GPU and ~2.5–6.6 GB RAM (PIDs 60608, 19928, 48772, 12252 had to be ended by hand). Launch long jobs as `exec .venv/Scripts/python.exe -m ...` so the tracked process is Python itself. Separately, the harness's memory-pressure guard killed two runs while the developer's Android emulator (MuMu, ~7 GB RAM, ~4.6 GB VRAM) was running; training needs ~3 GB RAM and ~3 GB VRAM and should run when the emulator is idle.

- Observation: the separately trained models (rows: holdout 99.94%, ok 17004/17004, repaired 973/984; totals: holdout 99.97%, ok 17004/17004, repaired 978/984) disagree with the CSV labels on 100 row stages across all groups, and in nearly all of them the labels are wrong, not the models. Checksum hints (row reading vs the total model's reading): 38 only the model's row fits, 3 only the label fits, 59 both fit (the readings differ by moving 1–9 units between adjacent numbers, which keeps the sum). All 38 total-model disagreements are explained by the row model's reading, i.e. the two independent models agree with each other wherever they disagree with a label. Zoomed crops show the "both" cases are solver mis-repairs: on fully visible numbers the screen plainly shows the model's reading (498,758/64,331 labelled 498,755/64,334), and in overlap rows the partly covered units digit is still legible and matches the model (…80**5**, …44**2**, …60**7**, 991,90**0**). The 3 label-wins are all a leading "2," the row model reads as "1," (training data has very few scores ≥ 2,000,000).
  Evidence: `data/runs/row_v1/disagreements.csv` (hint column), `data/zoom_both.png`; total-run cross-check "total disagreements 38 explained by model row reading 38".
  Consequence: the current solver's exact-checksum "repairs" are sometimes wrong — a reading that satisfies the checksum is not necessarily the screen's values — so "repaired" rows in historical data carry a small silent-error rate that the model removes.

- Observation: with memory-mapped crops the training process's working set reached ~7 GB (mapped pages stay resident) and the host's memory guard killed the run; reading only the needed kind's array into RAM caps it at 3.6–3.7 GB for the totals run.
  Evidence: total_v1 monitor lines `[max python WS 3.6 GB]` every epoch.

- Observation: after the 97 overrides, row_v2 reads 17988/17988 held-out rows, 440/441 human-checked, and disagrees with 7 of 110,496 training rows; total_v2 reads every row of every group (0 wrong). Caveat: the 11 held-out overrides were adjudicated from row_v1's own disagreements (with checksum and visual evidence), so the 100% holdout figure is partly circular; the M4 replay gate compares engines against the same adjudicated truth instead. All 8 remaining row misses are scores ≥ 2,000,000 whose leading "2," the row model drops, reads as "1,", or merges into the neighbour (the training data has very few such scores); the labels are right in every case, the total model reads those totals correctly, and a lost leading digit is a corruption class `reconcile.rs` repairs, so these should surface as repaired/flagged, not silent errors — M4 measures it. Follow-up if M4 shows it matters: more ≥ 2M examples or synthetic leading-digit augmentation.
  Evidence: `resources/model/scorerow.card.json`, `stagetotal.card.json`; `data/runs/row_v2/wrong_*.json`.

- Observation: even with RAM-loaded crops the row run peaks around 5 GB (2.6 GB array + PyTorch/CUDA), and the harness's memory guard killed a background retrain while the game and other apps were open. Converged models need only 3 epochs (held-out accuracy did not move from epoch 1 to 7 in v1; v2 hit 100% at epoch 0), which fits a foreground command (row ~7 min, total ~5 min), and foreground commands are not reaped. Retrains now run that way.

- Observation (M2): tract-onnx 0.23 changed its API from what older examples show — `into_runnable()` returns `Arc<TypedRunnableModel>` (no `SimplePlan` in the prelude) and tensors are read with `to_plain_array_view`. More importantly, the dynamo ONNX exporter annotates every intermediate and output tensor with the symbolic dimensions it was exported with ("h", "w"), and tract refuses to unify those with a concrete input fact (`Impossible to unify Sym(h) with Val(28)`). Loading with `.with_ignore_value_info(true).with_ignore_output_shapes(true)` lets the fixed input size drive inference; outputs then match ONNX Runtime within 1e-3 on all fixture logits.
  Evidence: `GAKUMAS_NO_MANIFEST=1 cargo test ocr::model` → 7 passed (preprocessing SHA-256 identical on all 42 fixture crops; decoded text and confidence identical; logits within tolerance); each test shown red by breaking luma rounding, scaling logits by 1.01, and swapping a model for an LFS pointer.

- Observation (M4 replay, 2026-11-20): the shipping engine (models + reconcile) read every one of 6182 replayed rows without a flag; Tesseract's recorded results flagged 186 (39 held-out + 147 later human-checked) and were silently wrong on 11 (the held-out overrides). The one human-checked stage row_v2 misreads alone is repaired by reconcile from the total, so the engine gets 441/441. All 39 unverified flagged held-out rows sit in the two oldest held-out sessions (2026-06-19, 2026-06-22); the model agrees with Tesseract's best-effort value on 115 of their 117 stages and differs by one unit on 2, where the screen shows the model is right (543,148 and 745,527; both satisfy the on-screen total, Tesseract's do not). Many of these stages decode with low confidence (min 0.46) although the readings are correct — confidence is not used for flagging, the checksum is.
  Evidence: `ml/ocr_model/data/replay/report.json`, `disagreements.csv` (hint: 115 both, 2 pred).

- Observation (M4): the game's new result-screen layout, which shrinks a score's font once it passes 1,000,000 (so neighbours no longer collide), appears between the 2026-09-15 and 2026-09-26 sessions. Held-out sessions in the new layout contain 297 stages with a score ≥ 1,000,000 (20260926_222619: 171, 20261002_131029: 118, 20261016_120433: 6, 20261119_005611: 2) plus 5 human-checked ones; the engine reads all of them exactly, all `Ok`. Training already contained many new-layout examples (e.g. 20261108_105708 and 20261116_212241, 1,243 such stages together).
  Evidence: `data/replay/model.json` joined with `items.json` and the overrides, grouped by session.

- Observation (M5): applying an override whose values equal the recorded ones must still change something when the row was flagged — otherwise the 117 stages confirmed in the M4 pass (all equal to Tesseract's recorded value) would stay `flagged` forever. Such rows become `verified` (a human confirmed the value, `docs/adr/0007`); rows whose values change become `manual`; equal values on ok/manual/verified rows are left alone, which also makes a second press a no-op.

- Observation (M6 series): during the 6-hour run the user saw every window except the mouse cursor redraw at a few frames per second, persisting while the app was idle and clearing on its own while the app was still running. Measured at the time: system CPU 7–27 % of 28 threads, app ~0.8 core while its window repainted and ~2 % idle, 10.8 GB RAM free, no paging. The app's per-process "GPU dedicated usage" counter read ~161 GB on an 8 GB card and grew ~3.6 MB per capture; a 300-capture probe reproduced the growth while adapter-wide GPU memory and the probe's private bytes stayed flat, and explicitly closing the frame, session, frame pool and WinRT device (and flushing the context) did not change it — so the counter accumulates the per-capture D3D11 devices without subtracting them and is not a real leak. Cause of the slowdown not established; the app was not shown to be responsible. The monitor of D22 is there to catch it next time.

- Observation (M6 second series): the app's private memory grows with iterations and is never returned — 146 MB at launch, 565 MB after 50 iterations, then about +1 MB per iteration to 1.9 GB at 800; flat while idle (1602 → 1603 MB across the hour-long game freeze) and not released when the series ends (1880 MB afterwards). The first 1000-iteration series ended at the same ~2 GB, so it predates this build. Handles rise during a run and fall back afterwards (505 → ~1000 → 520), GDI/USER objects stay flat. Not the cause of the redraw slowdown (10 GB RAM free, no paging), but unbounded; investigated in M8.
  Evidence: `target/release/logs/perf_monitor.csv` (`app_private_mb` per sample, `iteration`).

- Observation: the stage total and the bonus are both determined by the score row: `stage_total = c1 + c2 + c3 + floor(max(c1,c2,c3) / 5)` and `bonus = floor(max / 5)` (see `src/ocr/reconcile.rs`, module doc). Training labels for total crops can therefore be computed from CSV rows with no OCR at all.

- Observation: PIL's grayscale conversion (`L = R*299/1000 + G*587/1000 + B*114/1000`) differs from the Rust `image` crate's `to_luma8` (Rec. 709 weights). Using each library's default would feed the model different pixels at training and inference time; preprocessing must be specified explicitly and checked by a parity test (M2).


## Decision Log

- Decision D1: End state is a full replacement. The model reads the score rows and stage totals; Tesseract is deleted at the end of this plan.
  Rationale: two OCR engines forever means two pipelines to maintain and a 30 MB payload; the corpus is large enough to train a specialised model.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D2: The model reads only the score row and the stage total. Bonus-badge OCR is dropped, and with it `bonus_driven_repair` and the bonus argument's role in reconciliation; an unreadable total yields `Flagged`.
  Rationale: total and bonus are both derivable from the row, the bonus was already demoted to a cross-check (`docs/adr/0006`), and the badge moves to whichever portrait scored highest. The total alone is the independent checksum.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D3: Checksum mismatches are resolved by the existing `src/ocr/reconcile.rs` fed with the model's readings, unchanged. A decoder that uses per-character probabilities to find the most likely checksum-consistent row is built only if replay evidence shows reconcile is insufficient.
  Rationale: reconcile is a pure function over any reading; the model's residual errors (units digit at a junction, lost leading digit) are exactly the corruption classes its cost model handles.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D4: Inference uses the pure-Rust `tract-onnx` crate on the CPU, with the `.onnx` file embedded via `include_bytes!`.
  Rationale: no native DLL to ship, nothing extracted to disk, no GPU required of users, and the model is covered by the existing minisign release signature (`docs/adr/0013`). A new model means a new release. `ort` (ONNX Runtime, ships a DLL) and `candle` (would need the network re-expressed) were rejected.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D5: Training code lives in this repository at `ml/ocr_model/` as its own `uv` project; the exported model is committed through Git LFS. A unit test asserts the embedded bytes are a real ONNX file and not an LFS pointer. Training data (session folders) never enters git.
  Rationale: one repository keeps crop geometry, training, and the consumer in lockstep; a separate uv project keeps the multi-gigabyte CUDA PyTorch install out of the root `pyproject.toml`. LFS matches the existing convention for `resources/*.zip`. A clone without LFS gives `include_bytes!` a ~130-byte pointer that compiles but fails at runtime, hence the guard.
  Date/Author: 2026-11-18, user chose LFS over the recommended plain binary commit.

- Decision D6: The switch gate is an offline replay over the historical corpus (held-out sessions plus all adjudicated human-checked rows): the model pipeline must flag no more stages than the Tesseract pipeline and produce zero silent-wrong stages among adjudicated rows. After it passes, one developer-only live shadow session (both engines, disagreements logged into the session folder) precedes the release.
  Rationale: 64,780 screenshots are far more evidence than a live shadow period in user builds could gather quickly; the short live session catches capture-path surprises.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D7: Label corrections are human-adjudicated and stored in `ml/ocr_model/label_overrides.csv`, keyed by session folder name, screenshot file name, and stage (never absolute paths). Training and replay read them on top of the CSVs, and they are also written back into the affected sessions' CSVs. A stage is "silent wrong" when the pipeline marks it `ok` or `repaired` and its values differ from the adjudicated truth; a wrong value marked `flagged` is acceptable because a human sees it.
  Rationale: the user wants past session data corrected, not only the training labels.
  Date/Author: 2026-11-18, user chose CSV write-back over the recommended overrides-only approach.

- Decision D8: Corrections reach past sessions through a developer-mode-only button 「ラベル修正を適用」 on the 設定 tab. It walks every session under `output/` named in the overrides file, loads rows with `results_edit::load_review_rows`, patches matching stages with recovery `manual`, saves with `results_edit::save_review_rows` (which rewrites both CSVs together, `docs/adr/0009`), regenerates charts, skips already-applied rows, and reports "N rows in M sessions updated". A past-session picker for the review window is out of scope (backlog).
  Rationale: the crate is binary-only (no `src/lib.rs`), so a standalone tool cannot reuse the real writer, and the review window only opens the latest session (`src/gui/mod.rs::handle_open_review`). `manual` already means "a row the user corrected by hand" (`src/automation/results_edit.rs::RECOVERY_MANUAL`), which adjudication is.
  Date/Author: 2026-11-18, user (agent recommendation accepted after the user pointed out past sessions cannot be loaded).

- Decision D9: Tesseract is removed within this plan (M7): the Tesseract OCR path, `resources/tesseract.zip`, `src/ocr/setup.rs` extraction, Tesseract-dependent ignored tests, and the Tesseract-specific steps of the `/debug-ocr` command (`.claude/commands/debug-ocr.md`). `docs/adr/0005` is superseded at close-out.
  Rationale: the replay gate plus dev shadow is the safety net; a dead fallback in user builds costs maintenance and download size.
  Date/Author: 2026-11-18, user (agent recommendation accepted).

- Decision D10: Existing users' `<exe_dir>/tesseract/` folder is not deleted automatically; the CHANGELOG tells them they may delete it by hand.
  Rationale: user preference not to delete files on users' machines.
  Date/Author: 2026-11-18, user chose this over the recommended guarded delete-on-launch.

- Decision D11: One model serves both crop kinds. Every crop is converted to grayscale with the PIL integer formula, resized (if needed) to height 28 with the width scaled proportionally, and fed as a variable-width input; the network is fully convolutional so width is free. If M1 shows totals reading worse than rows with a shared model, split into two models and record that here.
  Rationale: one artifact, one preprocessing path, one parity test. Score-row crops are already 28 px tall at both screen sizes (`int(0.022 * 1280) = int(0.022 * 1281) = 28`); total crops (`int(0.035 * h) = 44` px tall) shrink to digit heights similar to the row's.
  Date/Author: 2026-11-18, agent (drafting).

- Decision D11a (amends D11): crops are fed at their native size, never resized: score rows 28 px tall (720 or 721 wide), totals 44 px tall (288 wide). The network collapses height with a mean, so it accepts both heights; one model still serves both kinds. Storage right-pads widths to 721/288 by repeating the last column; inference never pads. If a capture size other than 720x1280/721x1281 ever appears, M3 adds a nearest-neighbour rescale to these reference heights, implemented identically on both sides.
  Rationale: any resampling filter (PIL bilinear with its antialiasing, `image`'s filters) is hard to reproduce bit-for-bit in the other language; no resizing makes the M2 parity test trivially exact. Only the two capture sizes exist in 64,780 screenshots.
  Date/Author: 2026-11-19, agent (M1 implementation).

- Decision D14 (exercises D11's fallback): two models of the same architecture, one per crop kind — `scorerow.onnx` reads score rows, `stagetotal.onnx` reads stage totals. `ocrmodel.train --kind row|total` trains one at a time.
  Rationale: a single network trained on alternating row and total batches reached training loss 0.0009 yet read only 37% of held-out rows (100% of totals) at evaluation time. BatchNorm keeps one set of running statistics, blended across two very different input distributions; training mode normalises each batch with its own statistics, evaluation mode with the blend, which fits totals and breaks rows. Two models remove the problem with no change to the proven network; the cost is a second ~4.7 MB file and a second session in Rust.
  Date/Author: 2026-11-19, agent (M1, evidence in Surprises & Discoveries).

- Decision D15: training schedule is a 300-step linear warmup to the peak learning rate (1e-3), then cosine decay to zero; no gradient clipping.
  Rationale: CTC models first pass through a phase of emitting only blanks; the original one-cycle schedule started at lr/25 and spent ~2.4 epochs ramping, and with clipping at norm 5 the first full run stayed at 0% for two epochs. Short-run comparisons showed escape from that phase is fragile (clipping alone stalled rows-only; rows-only without clipping reached 98.2% in 400 steps), so the schedule reaches full learning rate quickly and does not cap gradients.
  Date/Author: 2026-11-19, agent (M1).

- Decision D16 (amends D11a's storage rule): model inputs have a fixed width — score rows exactly 720 px, totals exactly 288 px — obtained by dropping columns on the right (`ocrmodel.geometry.model_input`; the 721-px captures lose their last, background column). Nothing is ever padded, in training or inference. The Rust port must apply the same cut.
  Rationale: Codex review (2026-11-19) pointed out that storage-padding 720-px rows to 721 by repeating the last column showed the network a column it never sees at inference, changing the right-edge convolution values; truncation makes training and inference pixels identical by construction.
  Date/Author: 2026-11-19, agent (accepted Codex finding).

- Decision D17: Codex review of the M1 pipeline (commits 2c0739f + 08061d6, isolated copy, read-only) — verdict CHANGES REQUESTED, six findings, all accepted: (1) prep drops every CSV row whose screenshot appears in more than one row (latent: 0 duplicates in the current data) so a human-checked row can never enter training under another row's label; (2) fixed-width truncation, D16; (3) a 'label' verdict resets an existing override for that stage to the label's values, so re-applying a revised sheet never keeps a rejected correction; (4) `disagreements apply` refuses any sheet row that does not exactly match a recorded disagreement (group, session, screenshot, stage, kind, label, pred) and any conflicting duplicate key; (5) ONNX export now fails unless outputs are finite, shaped [1, 13, W/4], and within 1e-3 of PyTorch on real crops and width-trimmed copies; (6) crop coordinates saturate at 0 like Rust's float-to-u32 cast. The review ran on an isolated copy because the machine has no outer sandbox to keep Codex away from the repo `.env` and the minisign secret key. Round 2 (CHANGES REQUESTED) found the round-1 fixes incomplete and all were accepted: duplicates are now counted over every CSV row naming a screenshot, before filtering; `model_input` accepts only native widths 720/721 (rows) and 288 (totals) and rejects non-finite coordinates; `train` rejects prepared arrays of the wrong shape; ONNX exports are written as `<name>.unverified` and renamed only after the parity checks; a 'label' verdict never writes — one that contradicts an existing override is refused and the human types values (this replaces round 1's "label resets the override", which would let a stale sheet revert a newer correction); a stage appearing twice in a sheet is refused; `parse_overrides` rejects duplicate keys and non-integer scores; `apply` writes a temp file, round-trips it through the parser, and atomically replaces. Round 3 (CHANGES REQUESTED) confirmed all of those and found two more, both accepted: a loader error inside the prefetch thread hung the consumer (now propagated, and arrays are checked up front), and `parse_overrides` accepted malformed headers (now exact header, exact field count). Those two small fixes were not re-reviewed. Deferred: concurrent-writer detection on `label_overrides.csv` (single developer).
  Date/Author: 2026-11-19, agent with user approval of the isolated-copy approach.

- Decision D18: the M4 baseline is the Tesseract result recorded in the session CSVs at capture time, not a re-run of today's Tesseract pipeline. The baseline's "flagged" is row-level (recovery is per row): recorded `flagged`, `manual` or `verified` — human-checked rows count as flagged because they were reviewed, in practice, for being flagged. Its "silently wrong" is a row recorded `ok`/`repaired` whose values an override changed.
  Rationale: a re-run costs ~2 h for ~6,200 screenshots, the recorded results are what users actually got, and Tesseract is being retired so its current code needs no re-validation. Cost: older sessions predate some solver improvements (threshold retry), so the baseline is somewhat weaker than today's Tesseract would be.
  Date/Author: 2026-11-20, user ("recorded results are fine").

- Decision D19 (amends D8's gate): `developer_mode` no longer selects the legacy tray app. The GUI always starts unless the new `config.json` flag `legacy_tray: true` is set, which launches the tray app exactly as `developer_mode` used to (calibration wizard, region preview, OCR test, reference capture, click-test hotkeys). `developer_mode` now only adds developer controls to the GUI — first of them the 「ラベル修正を適用」 section on the 設定 tab. `docs/adr/0003` gets an appended amendment (the dual-mode split stands; its selector changed).
  Rationale: D8 put the button behind `developer_mode`, but `developer_mode: true` started the tray app, so the 設定 tab never appeared when the button was enabled. Options weighed: gate on the repo's overrides file being present (no config change), a new dev-tools flag, or repurposing `developer_mode`; the user chose to repurpose it and keep the tray tools behind a separate flag so nothing is lost.
  Date/Author: 2026-11-21, user (two questions during M5).

- Decision D20: Codex review of M5 (isolated copy, read-only, 3 rounds; final verdict LGTM). Round 1 (CHANGES REQUESTED, 5 findings, all accepted): the tab strip is locked while an apply runs (start/resume/extend and the review window live only on 実行); a session whose `results.csv` has rows `load_review_rows` cannot parse is refused unmodified (a save would delete them); a `rehearsal_data.csv` left stale by a half-finished save is rewritten on the next press; session/screenshot keys must be plain file names; chart failures are reported and retried (charts regenerate for any named session whose `statistics.json` is missing, older than `results.csv`, or unparseable). Round 2 (CHANGES REQUESTED, 4 findings, all accepted): the stale-file rewrite is allowed only when both files have the same row count (`results_edit::raw_state`) — live capture can leave extra raw rows when a `results.csv` append fails, so a count mismatch refuses the session; window close / tray Exit during an apply is deferred until it finishes and update restart is ignored meanwhile; completion refreshes the 実行 tab from every named session, not only fully saved ones; truncated statistics count as out of date. Round 3: LGTM.
  Date/Author: 2026-11-21, agent (Codex findings evaluated and accepted).

- Decision D21: Codex review of M6 (commit 6f2b8a3, isolated copy) — CHANGES REQUESTED. Accepted: the shadow now runs after the model result is written to the live buffer and both CSVs, inside `catch_unwind`, so a Tesseract-path panic cannot lose the iteration or end the worker; the shadow header is also written when the file exists but is empty. Rejected, with reason: moving the shadow to its own bounded thread so a slow or hung Tesseract cannot delay the end-of-session worker join. Until M6 Tesseract was the primary engine on this same thread with the same per-item cost, no timeout, and the same join, and it never hung in months of production; the shadow is developer-only and is deleted in M7, so a second thread with its own shutdown is complexity for a few days of use. Not acted on (LOW): two processes writing one session's shadow file could duplicate the header — one app instance writes one session.
  Date/Author: 2026-11-21, agent.

- Decision D22 (scope addition, user request): a developer-mode performance monitor, `src/perf_monitor.rs`, started at launch when `developer_mode` is on. Every 10 s it appends to `logs/perf_monitor.csv` (rotated at launch above 5 MB): system CPU, memory load, available RAM, commit; the app's CPU, private bytes, working set, handles, GDI/USER objects; DWM's CPU; the median and maximum time `DwmFlush` blocks over five calls (it returns at the compositor's next present, so a starved compositor shows as a long flush); compositor frames since the last sample; the three busiest processes; and automation state. A flush above 100 ms also writes a `PERF:` warning to the active log (the session log during a run), at most once a minute.
  Rationale: the M6 series hit a desktop-wide redraw slowdown (Surprises & Discoveries) that could not be attributed after the fact; a cheap always-on record in developer mode lets the next occurrence be matched to its cause. Pure Win32 calls, no PowerShell or PDH, a few milliseconds per sample.
  Date/Author: 2026-11-21, user request; design agent.

- Decision D23: Codex review of M7 (isolated copy, read-only) — verdict LGTM with three LOW findings, all accepted: `scripts/debug_ocr_regions.py` labelled the total regions "Stage 4–6" on the overlay (now "Stage N row/total"); it computed region pixels in double precision while Rust uses `f32`, so custom coordinates near a pixel boundary could crop differently (now reproduces the `f32` product and truncation); and the CHANGELOG draft's "exe ~30 MB smaller" was wrong against the last release — the v0.12.0 exe was 49.9 MB and the M7 exe is 51.1 MB, because the models and `tract-onnx` offset the removed zip; the draft now states the real saving, the ~73 MB `tesseract/` folder a fresh install no longer unpacks. Codex found no remaining runtime or build dependency on the removed code, no unintended behaviour change, and confirmed the ported tests keep the same fixtures and expected values.
  Date/Author: 2026-11-24, agent (Codex findings evaluated and accepted).

- Decision D12: The shipped model is the gated model, trained without the held-out sessions; it is not retrained on all data after passing the gate. The held-out list is fixed in a checked-in `ml/ocr_model/split.json`.
  Rationale: the gate then tests exactly the bytes that ship. Held-out sessions are ~1/7 of the data; the accuracy cost of leaving them out is negligible next to the value of an honest gate.
  Date/Author: 2026-11-18, agent (drafting).

- Decision D13: ADRs are written at close-out, not during the design interview, because the switch is conditional on replay evidence (D6). Expected ADRs: the model as OCR engine superseding `docs/adr/0005`, and the bonus no longer being read, narrowing `docs/adr/0006`.
  Date/Author: 2026-11-18, agent.


## Outcomes & Retrospective

M1 (2026-11-19): the training pipeline exists and is reproducible (`ml/ocr_model/`, 66 pytest tests, README retrain procedure), and two models ship in `resources/model/` (4.7 MB each, LFS). Acceptance (≥ 99.8% held-out rows and totals) is met: row_v2 100% / total_v2 100% on held-out sessions, with the circularity caveat in Surprises. The most valuable by-product was finding that the current solver's exact-checksum "repairs" are sometimes wrong (97 corrected stages, including human-checked ones). Lessons: a shared model across crop kinds failed through BatchNorm statistics, not capacity; CTC's all-blank phase made the first schedule look like a broken pipeline; three Codex review rounds hardened the override write path that will later rewrite user data. Remaining: M2–M7.


## Context and Orientation

This is a Rust Windows application (`Cargo.toml`, Rust 2024 edition) that captures the game window, clicks through rehearsals automatically, and OCRs each result screenshot. Build and test conventions are in the repository-root `CLAUDE.md`; the most important for this plan are: build tests with `GAKUMAS_NO_MANIFEST=1 cargo test` (otherwise the admin manifest makes the test binary demand elevation), prefer `powershell -ExecutionPolicy Bypass -File scripts/build.ps1` for release builds (it aborts quickly if the app is running and locking the exe), and expect about 30 pre-existing warnings.

A "session" is one automation series, stored in a folder `output/YYYYMMDD_HHMMSS/` next to the exe (on the developer machine: `target/release/output/`). It holds `screenshots/NNN_YYYYMMDD_HHMMSS.png`, `results.csv` (columns `iteration,timestamp,screenshot,s1c1..s3c3,recovery`; the screenshot column is an absolute path), `rehearsal_data.csv` (the same scores without metadata, used for statistics), `charts/`, `run-meta.json`, and `session.log`. "s2c3" means stage 2, character 3. The `recovery` column records how a row was read: `ok` (OCR passed the checksum directly), `repaired` (the solver reconstructed overlap damage), `flagged` (could not be verified; needs a human), `manual` (a human edited it), `verified` (a human confirmed it unchanged).

The result screen (see `sample_rehearsal_result_page.png`) shows three stage blocks. Each has a stage total like "195,601 Pt" and below it a score row of three per-character scores like "50,139 50,796 78,889"; an empty character slot shows "—". Crops are defined in `config.json` as fractions of the window: `score_regions` (x 0.0, width 1.0, height 0.022, y 0.179 / 0.430 / 0.685) and `total_regions` (x 0.29, width 0.4, height 0.035, y 0.137 / 0.388 / 0.641). `src/ocr/preprocess.rs::crop_region` turns a fraction into pixels with truncating integer math: `x0 = (x * w) as u32`, `rw = (width * w) as u32` clamped to the image. The checksum is `stage_total = c1 + c2 + c3 + floor(max / 5)`.

The current OCR path is `src/ocr/mod.rs::ocr_screenshot(img, regions) -> Result<StageReadout>`, called from `src/automation/ocr_worker.rs` (the background thread that OCRs each captured screenshot and appends CSV rows) and from a test hotkey in `src/main.rs`. For each stage it thresholds and Tesseract-reads the score row, total, and bonus, calls `src/ocr/reconcile.rs::reconcile_stage(raw, total, bonus) -> ([u32;3], Recovery)`, and on a flag retries at other thresholds and finally `reconstruct_from_digits`. Tesseract itself is `src/ocr/engine.rs` (runs `tesseract.exe` as a subprocess) and `src/ocr/setup.rs::ensure_tesseract` (extracts the embedded `resources/tesseract.zip`, called at startup from `src/main.rs`).

Terms used in this plan. A "CRNN" is a convolutional neural network that turns an image strip into a sequence of per-column character probabilities. "CTC" (connectionist temporal classification) is the training loss and decoding rule that lets such a network read a whole line without being told where each character is: the network emits, for each horizontal step, a probability over the characters plus a special "blank"; decoding takes the most likely symbol per step, merges repeats, and drops blanks. "ONNX" is a portable file format for trained networks; "tract" is a Rust library that loads and runs ONNX files. "Logits" are the network's raw per-step scores before softmax. "Holdout" sessions are sessions never shown to the model during training, used to measure accuracy honestly. "Adjudicate" means a human looks at the crop and decides the true value.

The ML tooling under `ml/ocr_model/` is developer tooling, not part of the app: it takes command-line arguments freely. The repository's "no command-line arguments" rule applies to the app executable only.


## Plan of Work

M1 — training pipeline. Create `ml/ocr_model/` as a standalone uv project (`pyproject.toml` with torch from the CUDA 12.8 wheel index, numpy, pillow, onnx, onnxscript, onnxruntime). `python -m ocrmodel.prep` (package `ml/ocr_model/src/ocrmodel/`) walks a session root given on the command line, keeps rows that have a `recovery` value, and writes a memory-mapped `uint8` array of crops plus a JSON index under a data directory outside git (default `ml/ocr_model/data/`, gitignored). For each screenshot it produces three row crops and three total crops using the exact `crop_region` arithmetic and the explicit grayscale formula `L = (299*R + 587*G + 114*B + 500) // 1000`, fed at native size (rows 28 px tall, totals 44 px; D11a), right-padded in storage to widths 721/288. Labels: the row label is the three values joined by spaces with `0` written as `-`; the total label is the computed checksum total (no separators). `label_overrides.csv` (columns `session,screenshot,stage,c1,c2,c3`) replaces CSV values when present. `ocrmodel.split` writes `split.json` once (1/7 of sessions, fixed seed, random not temporal). `ocrmodel.train --kind row|total` trains one fully convolutional CRNN per crop kind (D14) with CTC over the alphabet `0123456789 -` (blank = index 0), streaming batches from the memory map, 300-step warmup to 1e-3 then cosine decay, no clipping (D15), and reports per-recovery accuracy on the holdout and on the human-checked rows. It exports `scorerow.onnx` or `stagetotal.onnx` with input `x` of shape `[1, 1, H, W]` (H and W dynamic) and output `logits` `[1, 13, W/4]`, and writes `model_card.json` (training date, git commit, session count, split hash, accuracies). `ocrmodel.disagreements render` renders every model-vs-label disagreement as an upscaled crop sheet with both readings for adjudication. The first adjudication pass fills `label_overrides.csv` (`ocrmodel.disagreements apply`); retrain once with the overrides. The trained `scorerow.onnx` and `stagetotal.onnx` are copied to `resources/model/` and tracked by LFS (`.gitattributes`: `resources/model/*.onnx filter=lfs diff=lfs merge=lfs -text`).

M2 — tract spike (prototyping). Add `tract-onnx` to `Cargo.toml`. Write `src/ocr/model.rs` with only: embed both models' bytes, a `preprocess(img, region) -> GrayCrop` implementing the same arithmetic, and `run_logits(kind, &GrayCrop) -> Vec<[f32; 13]>` (kind selects the row or total model). `ml/ocr_model/export_fixtures.py` writes, for the six `tests/fixtures/overlap_samples/*.png`, the preprocessed crops and Python logits into `src/ocr/testdata/model_parity/` (small JSON). A unit test asserts Rust preprocessing reproduces the crop bytes exactly and Rust logits match within 1e-3. A second test asserts each model's embedded bytes do not start with `version https://git-lfs` and are larger than 1 MB. Promotion criterion: both tests pass and one crop infers in under 20 ms on the developer machine (measured in a `#[ignore]`d timing test); otherwise record the failure and reconsider `ort` in the Decision Log.

M3 — model engine. In `src/ocr/model.rs` add CTC greedy decoding (also returning the minimum per-character confidence), parsing into `[u32; 3]` (dash → 0) and `Option<u32>` for the total, and `pub fn ocr_screenshot_model(img, regions) -> Result<StageReadout>` that, per stage, reads row and total, calls `reconcile_stage(raw, total, None)`, logs like the existing function, and fills `StageReadout` (bonuses all `None`). A row that does not decode to exactly three tokens is passed to reconcile as zeros with total present, which reconcile flags. Unit tests: decoding of hand-built logit sequences (repeats, blanks, dash tokens, merged-space failure), and the fixture screenshots producing the values the existing `ocr_overlap_recovery_e2e` test expects.

M4 — offline replay gate. Add an `#[ignore]`d test `ocr_model_replay_gate` (or a scripted pair: Rust test emitting JSON + `ml/ocr_model/replay_report.py`) that, for every screenshot of the held-out sessions in `split.json` and every human-checked row, runs both `ocr_screenshot` (Tesseract) and `ocr_screenshot_model`, and writes per-stage results with the label (CSV + overrides). The report prints, for each engine, flagged-stage count, silent-wrong count against adjudicated truth, and lists all disagreements, which are adjudicated (adding overrides) until none is unresolved. Gate: model flagged count ≤ Tesseract flagged count, and model silent-wrong = 0 on adjudicated rows. Record the numbers in Progress and Outcomes. If the gate fails because of reconcile limits, revisit D3. (As built, per D18: Tesseract is not re-run — its baseline is the recorded CSV result; the scripted pair is `src/ocr/model.rs` test `ocr_model_replay` + `ml/ocr_model/src/ocrmodel/replay.py`, and the report's wrong_*.json feed the existing `ocrmodel.disagreements` render/hint/apply loop with `--run data/replay`.)

M5 — bulk override apply. In `src/automation/` add `label_overrides.rs` with a pure `apply_overrides(rows: &mut [ReviewRow], session: &str, overrides: &[Override]) -> usize` (returns rows changed; skips rows already equal and `manual`), unit-tested, plus the I/O wrapper that walks sessions, saves with `save_review_rows`, and regenerates charts the same way the review save path does. In `src/gui/settings.rs` show, only when `developer_mode` is true, a section with a path field (default: the repo's `ml/ocr_model/label_overrides.csv` resolved relative to the exe at `../../ml/ocr_model/label_overrides.csv`, editable) and the 「ラベル修正を適用」 button, disabled while a series runs; dispatch via the existing settings action pattern and show the result count.

M6 — switch. Make `ocr_worker.rs` and the `main.rs` test hotkey call `ocr_screenshot_model`. Behind `developer_mode` only, also run the Tesseract path and append disagreements to `<session>/ocr_shadow.csv`. Run one live series of at least 100 rehearsals, adjudicate any disagreement, and record the result.

M7 — removal. Delete the shadow code, `src/ocr/engine.rs`, `src/ocr/setup.rs`, the Tesseract parts of `src/ocr/mod.rs` and `preprocess.rs` that become unused, `ensure_tesseract` from `main.rs`, `resources/tesseract.zip` and its `include_bytes!`, the Tesseract-only config fields' use (keep parsing them for old `config.json` files), and Tesseract `#[ignore]`d tests (replaced by model equivalents). Update `.claude/commands/debug-ocr.md` so its crop-debugging steps describe the model preprocessing instead of thresholded Tesseract input (it does not name Tesseract, but its thresholds become meaningless), `CLAUDE.md` (architecture, OCR pipeline, testing notes), `README.md`, and draft the bilingual CHANGELOG entry including the note that `tesseract/` can be deleted by hand.


## Concrete Steps

Working directory for all commands: the repository root `C:\Work\GitRepos\gakumas-rehearsal-automation`.

M1 (PowerShell or Git Bash):

    cd ml/ocr_model
    uv sync
    uv run python -m ocrmodel.prep --sessions ../../target/release/output --out data
    uv run python -m ocrmodel.split --data data       # once; writes split.json (done: hash 0531a38b7e9e214b)
    PYTHONUTF8=1 uv run python -m ocrmodel.train --kind row --data data --epochs 8 --run data/runs/row_v1
    PYTHONUTF8=1 uv run python -m ocrmodel.train --kind total --data data --epochs 8 --run data/runs/total_v1
    uv run python -m ocrmodel.disagreements render --run data/runs/row_v1 --sessions ../../target/release/output

Expected `train` tail (numbers indicative):

    FINAL hold: {"acc": 0.998x, ...}
    FINAL gold: {"acc": 0.99xx, ...}
    exported data/runs/row_v1/scorerow.onnx (4.7 MB), onnx vs torch max |diff| ~1e-6

Rust (all milestones):

    $env:GAKUMAS_NO_MANIFEST=1; cargo test            # PowerShell
    GAKUMAS_NO_MANIFEST=1 cargo test                  # Git Bash

M4 replay (Git Bash; ~90 s for ~6,200 screenshots; `CARGO_PROFILE_RELEASE_LTO=false` keeps the optimized test build to ~2 min):

    cd ml/ocr_model && uv run python -m ocrmodel.replay prepare --sessions ../../target/release/output --out data/replay && cd ../..
    GAKUMAS_NO_MANIFEST=1 CARGO_PROFILE_RELEASE_LTO=false GAKUMAS_REPLAY_IN=ml/ocr_model/data/replay/paths.json \
        GAKUMAS_REPLAY_OUT=ml/ocr_model/data/replay/model.json cargo test --release ocr_model_replay -- --ignored --nocapture
    cd ml/ocr_model && uv run python -m ocrmodel.replay report --out data/replay


## Validation and Acceptance

M8 — memory growth (added 2026-11-21 at the user's request, after M7). Find why the app's private memory grows by ~400 MB over a series' first 50 iterations and ~1 MB per iteration after that, never returning it (Surprises & Discoveries, M6 second series), and fix the cause. Approach: reproduce offline without the game — an ignored test or developer harness that drives the per-iteration work (capture-sized image buffers through the OCR worker with the model engine, CSV appends, live-score recording and the live box-plot render) a few hundred times while sampling private bytes — then bisect by disabling one piece at a time; check the GUI side (egui texture uploads for the live chart and portraits) separately, since it runs only in the real app. Rule out allocator retention (freed memory kept by the heap, which looks like growth but plateaus) by checking whether growth continues linearly. Fix the leaking owner rather than trimming the heap. With Tesseract removed in M7 the shadow is not a suspect.

M1 is accepted when `train.py` reports holdout exact-row agreement ≥ 99.8% for rows and ≥ 99.8% for totals, and the disagreement sheet has been adjudicated. M2 when the parity and LFS-guard tests pass and fail when broken (corrupt one fixture byte; replace the model with a pointer file — watch red, restore). M3 when the decoder tests and the fixture-screenshot test pass. M4 when the replay report meets the gate (D6). M5 when, on a copy of a session folder with a known override, pressing the button changes exactly that row to the override values with recovery `manual`, both CSVs agree, charts regenerate, and pressing again reports 0 rows. M6 when a live 100-rehearsal series completes with the model and the shadow file's disagreements are adjudicated with zero model silent-wrong. M7 when the app builds and runs with no `tesseract.zip`, a fresh install creates no `tesseract/` folder, all tests pass, and a live series still records correct scores. M8 when the cause is identified with evidence, the fix is in, and a live series of at least 500 rehearsals shows the app's private memory flat (within allocator noise) after warm-up in `perf_monitor.csv`.


## Idempotence and Recovery

`prep.py` overwrites its output directory; `split.py` refuses to overwrite an existing `split.json` unless `--force` is passed (changing the split invalidates the gate). Training is repeatable; the model card records the commit and split hash. The override apply skips already-applied rows, so re-running is harmless; it writes through the same full-rewrite path as review saves, so a crash mid-write has the same characteristics as a review save. Until M7 the Tesseract path remains intact, so switching back is a one-line change in `ocr_worker.rs`.


## Artifacts and Notes

CHANGELOG draft for the release that ships this plan (D10: the `tesseract/` folder is mentioned, not deleted automatically). Written into `CHANGELOG.md` during the release procedure, per its header:

    スコアの読み取りを専用の読み取りモデルに切り替え、読み取りの精度と速度を改善しました

    - リハーサル結果のスコア読み取りを、これまでの汎用OCR（Tesseract）から、このアプリ用に学習した専用モデルに切り替えました。100万を超えるスコアが重なって表示される場合も含めて、より正確に、より速く読み取れます
    - 以前のバージョンで作成された `tesseract` フォルダは使われなくなりました。手動で削除して構いません
    - 初回起動時に展開されていた約70MBの `tesseract` フォルダが不要になりました（実行ファイルの大きさはほぼ変わりません）

    ### English
    - Score OCR now uses two project-trained CRNNs (score row + stage total) embedded in the exe and run on the CPU with `tract-onnx`, replacing the bundled Tesseract CLI; readings still pass through the total-checksum reconciler. Offline replay over 6,182 held-out/human-checked rows: 0 flagged and 0 silently wrong (recorded Tesseract results: 186 flagged, 11 silently wrong); live: 1,800 rehearsals with a Tesseract shadow, 2 disagreements, both Tesseract's.
    - `resources/tesseract.zip` and its first-run extraction are gone, so a fresh install no longer unpacks ~73 MB into `<exe>/tesseract/`; an existing folder is unused and may be deleted by hand. The exe stays about the same size (v0.12.0 49.9 MB → 51.1 MB: the removed 30 MB zip is offset by the two models and `tract-onnx`). Old `config.json` threshold/bonus fields are still accepted and ignored.
    - Developer mode now opens the GUI (the legacy tray app needs `legacy_tray: true`), adds a 「ラベル修正を適用」 section on 設定, and records `logs/perf_monitor.csv`.


Prototype scripts (scratch, not committed) proved the approach: a 1.17M-parameter network of six 3x3 conv+BatchNorm+ReLU blocks (pooling height 28→14→7→3 and width 720→360→180, then mean over height), two width-5 1D convolutions with a residual connection, and a 1x1 output convolution over 13 classes.


Out of scope, parked during the design interview in `docs/BACKLOG.md`: a session picker so the review window can open any past session; re-reading old sessions with the model to find further misreads.


## Interfaces and Dependencies

New Rust dependency: `tract-onnx` (latest stable at implementation time). New Python project: `ml/ocr_model/pyproject.toml` (torch CUDA 12.8 wheels, numpy, pillow, onnx, onnxscript, onnxruntime).

In `src/ocr/model.rs`, by the end of M3:

    pub struct GrayCrop { pub width: u32, pub height: u32, pub pixels: Vec<u8> }
    pub fn preprocess(img: &ImageBuffer<Rgba<u8>, Vec<u8>>, region: &RelativeRect) -> GrayCrop;
    pub struct Decoded { pub text: String, pub min_confidence: f32 }
    pub enum CropKind { Row, Total }
    pub fn read_crop(kind: CropKind, crop: &GrayCrop) -> Result<Decoded>;
    pub fn ocr_screenshot_model(img: &ImageBuffer<Rgba<u8>, Vec<u8>>, regions: &OcrRegions) -> Result<StageReadout>;
    pub fn parse_row(text: &str) -> Option<[u32; 3]>;
    pub fn parse_total(text: &str) -> Option<u32>;
    pub fn stage_from_readings(row_text: &str, total_text: &str) -> ([u32; 3], Option<u32>, Recovery);

In `src/automation/label_overrides.rs`, by the end of M5:

    pub struct Override { pub session: String, pub screenshot: String, pub stage: usize, pub values: [u32; 3] }
    pub fn parse_overrides(csv_text: &str) -> Result<Vec<Override>>;
    pub fn apply_overrides(rows: &mut [ReviewRow], session: &str, overrides: &[Override]) -> usize;
