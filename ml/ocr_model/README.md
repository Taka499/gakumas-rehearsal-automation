# Rehearsal score OCR model — training pipeline

This folder trains the small neural network that reads rehearsal scores from result-screen screenshots (it replaced Tesseract in the app) (design and decisions: `docs/EXECPLAN_CUSTOM_OCR_MODEL.md`). It is developer tooling: the app never runs Python. There are two models of the same architecture, one per crop kind: `scorerow.onnx` (score rows) and `stagetotal.onnx` (stage totals) — a single shared model failed because BatchNorm statistics blend the two kinds (plan decision D14). The app embeds both (shipped under `resources/model/`, tracked by Git LFS) and runs them in Rust.

## What the model reads

Two crop kinds per stage, cut from the screenshot with the `score_regions` and `total_regions` of the repository-root `config.json`, using the same truncating `f32` arithmetic as `src/ocr/preprocess.rs::crop_region`:

- the score row — three per-character scores, e.g. `50139 50796 78889`; an empty slot's on-screen dash is the token `-`;
- the stage total, e.g. `195601` (the "Pt" suffix and commas are ignored).

Pixels are converted to grayscale with `L = (299R + 587G + 114B + 500) // 1000`, kept at native height (rows 28 px, totals 44 px; never resampled) and cut to a fixed width by dropping columns on the right (rows 720 px, totals 288 px; never padded), then fed as `float32 [1, 1, H, W]` scaled to 0..1. The output `logits [1, 13, W/4]` is decoded greedily with CTC: per column take the most likely of blank + `0123456789 -`, merge repeats, drop blanks. `src/ocrmodel/geometry.py` and `ctc.py` are the contract the Rust side must match.

The models are trained on 720x1280 / 721x1281 captures only. The app rescales any other capture size to 720x1280 before cropping (`src/ocr/preprocess.rs::to_reference_size`, 450 px wide at least); the Python side does not, and rejects such images. After changing a model, re-measure other window sizes with the ignored Rust test `ocr_window_size_sweep` (inputs in its doc comment).

Labels come from the session CSVs (`results.csv`), never from re-running OCR: the row label is the CSV row, and the total label is computed as `c1 + c2 + c3 + floor(max / 5)`. Rows recorded `ok`/`repaired` train; `manual`/`verified` rows (human-checked) are never trained on and form the "gold" evaluation set; sessions listed in `split.json` are held out. Corrections a human has adjudicated live in `label_overrides.csv` (`session,screenshot,stage,c1,c2,c3`, stage 1-based) and take precedence over the CSVs.

## Setup

Requires `uv` and an NVIDIA GPU with a CUDA 12.8-capable driver (training on CPU works but is very slow).

    cd ml/ocr_model
    uv sync
    uv run pytest

Set `PYTHONUTF8=1` when training: on a Windows console with a non-UTF-8 code page (e.g. GBK) the ONNX exporter's progress output otherwise crashes the export.

## Retraining

    uv run python -m ocrmodel.prep --sessions ../../target/release/output --out data
    PYTHONUTF8=1 uv run python -m ocrmodel.train --kind row   --data data --epochs 8 --run data/runs/row_<name>
    PYTHONUTF8=1 uv run python -m ocrmodel.train --kind total --data data --epochs 8 --run data/runs/total_<name>

`prep` writes ~4.3 GB of memory-mapped crops to `data/` (gitignored); re-run it when new sessions exist. Do not re-run `split` — `split.json` is frozen so the replay gate measures the same held-out sessions every time (`--force` exists but invalidates earlier gate results). `train` prints per-epoch held-out accuracy and finally writes `net.pt`, `scorerow.onnx` or `stagetotal.onnx`, `model_card.json` (commit, split hash, accuracies) and `wrong_{hold,gold,train}.json` to the run folder. It also checks that ONNX Runtime reproduces PyTorch's output (`onnx_max_abs_diff`, expect ~1e-6 or less).

Training needs ~3 GB of free RAM and ~3 GB of free GPU memory; run it when other GPU-heavy programs (emulators, games) are idle. If you launch it from a tool that stops jobs by killing the shell, start Python directly (`exec .venv/Scripts/python.exe -m ocrmodel.train ...`) so stopping the job also stops Python.

## Adjudicating disagreements

    uv run python -m ocrmodel.disagreements render --run data/runs/row_<name> --sessions ../../target/release/output

(and the same for the `total_<name>` run). With both models trained, add checksum evidence to the score-row sheet:

    uv run python -m ocrmodel.disagreements hint --run data/runs/row_<name> --total-run data/runs/total_<name> --sessions ../../target/release/output

which fills a `hint` column — the total the total model reads and which reading (`label`, `pred`, `both`, `neither`) satisfies `c1 + c2 + c3 + floor(max / 5) == total`. "both" means the two readings differ by moving units between adjacent numbers; look at the crop. In the first pass every inspected "both" case was a solver mis-repair and the model was right.

Open `data/runs/<name>/sheets/*.png` (each tile shows the screenshot crop, the CSV label, and the model reading, numbered by CSV line) and fill the `verdict` column of `disagreements.csv`: `label` (the CSV is right), `pred` (the model's row reading is right), or the true row as three integers (0 for a dash; required when a total disagreement reveals a wrong row). Then:

    uv run python -m ocrmodel.disagreements apply --run data/runs/<name>

merges the verdicts into `label_overrides.csv`. Commit that file, retrain, and push the corrections into past sessions' CSVs with the app's developer-mode 「ラベル修正を適用」 button on the 設定 tab.

## Replay gate

Before a model replaces the engine in the app, the shipping Rust engine (both models plus `src/ocr/reconcile.rs`) is replayed over every row of the held-out sessions and every human-checked row, and compared with the corrected labels and with the Tesseract results recorded at capture time. Run the commands in the docstring of `src/ocrmodel/replay.py` (`prepare`, then the ignored Rust test `ocr_model_replay`, then `report`). The report prints flagged and silently wrong rows for each engine. It also writes `data/replay/wrong_*.json`, so `disagreements render|hint|apply --run data/replay` adjudicates the stages the model gets wrong and the rows that were never verified. The gate passes when the model flags no more rows than Tesseract did, has zero silently wrong rows, and nothing is left unadjudicated (`docs/EXECPLAN_CUSTOM_OCR_MODEL.md`, M4).

## Shipping a model

Copy each run's `.onnx` to `resources/model/` and its `model_card.json` beside it as `scorerow.card.json` / `stagetotal.card.json`, then regenerate the Rust parity fixture from the shipped models:

    uv run python -m ocrmodel.export_fixtures

which rewrites `src/ocr/testdata/model_parity.json` (input-crop hashes, decoded readings, and three full logit samples for the screenshots in `tests/fixtures/overlap_samples/` and `tests/fixtures/model_parity/`). Run `GAKUMAS_NO_MANIFEST=1 cargo test ocr::model` from the repository root — it must pass — and commit the models, cards, and fixture together. A new model reaches users only through a new app release.
