# Rehearsal score OCR model — training pipeline

This folder trains the small neural network that reads rehearsal scores from result-screen screenshots, replacing Tesseract (design and decisions: `docs/EXECPLAN_CUSTOM_OCR_MODEL.md`). It is developer tooling: the app never runs Python. The app embeds the exported `scorerow.onnx` (shipped at `resources/model/scorerow.onnx`, tracked by Git LFS) and runs it in Rust.

## What the model reads

Two crop kinds per stage, cut from the screenshot with the `score_regions` and `total_regions` of the repository-root `config.json`, using the same truncating `f32` arithmetic as `src/ocr/preprocess.rs::crop_region`:

- the score row — three per-character scores, e.g. `50139 50796 78889`; an empty slot's on-screen dash is the token `-`;
- the stage total, e.g. `195601` (the "Pt" suffix and commas are ignored).

Pixels are converted to grayscale with `L = (299R + 587G + 114B + 500) // 1000` and fed at native size (rows 28 px tall, totals 44 px; width free) as `float32 [1, 1, H, W]` scaled to 0..1. The output `logits [1, 13, W/4]` is decoded greedily with CTC: per column take the most likely of blank + `0123456789 -`, merge repeats, drop blanks. `src/ocrmodel/geometry.py` and `ctc.py` are the contract the Rust side must match.

Labels come from the session CSVs (`results.csv`), never from re-running OCR: the row label is the CSV row, and the total label is computed as `c1 + c2 + c3 + floor(max / 5)`. Rows recorded `ok`/`repaired` train; `manual`/`verified` rows (human-checked) are never trained on and form the "gold" evaluation set; sessions listed in `split.json` are held out. Corrections a human has adjudicated live in `label_overrides.csv` (`session,screenshot,stage,c1,c2,c3`, stage 1-based) and take precedence over the CSVs.

## Setup

Requires `uv` and an NVIDIA GPU with a CUDA 12.8-capable driver (training on CPU works but is very slow).

    cd ml/ocr_model
    uv sync
    uv run pytest

Set `PYTHONUTF8=1` when training: on a Windows console with a non-UTF-8 code page (e.g. GBK) the ONNX exporter's progress output otherwise crashes the export.

## Retraining

    uv run python -m ocrmodel.prep --sessions ../../target/release/output --out data
    PYTHONUTF8=1 uv run python -m ocrmodel.train --data data --epochs 8 --run data/runs/<name>

`prep` writes ~4.3 GB of memory-mapped crops to `data/` (gitignored); re-run it when new sessions exist. Do not re-run `split` — `split.json` is frozen so the replay gate measures the same held-out sessions every time (`--force` exists but invalidates earlier gate results). `train` prints per-epoch held-out accuracy and finally writes `net.pt`, `scorerow.onnx`, `model_card.json` (commit, split hash, accuracies) and `wrong_{hold,gold,train}.json` to the run folder. It also checks that ONNX Runtime reproduces PyTorch's output (`onnx_max_abs_diff`, expect ~1e-6 or less).

## Adjudicating disagreements

    uv run python -m ocrmodel.disagreements render --run data/runs/<name> --sessions ../../target/release/output

Open `data/runs/<name>/sheets/*.png` (each tile shows the screenshot crop, the CSV label, and the model reading, numbered by CSV line) and fill the `verdict` column of `disagreements.csv`: `label` (the CSV is right), `pred` (the model's row reading is right), or the true row as three integers (0 for a dash; required when a total disagreement reveals a wrong row). Then:

    uv run python -m ocrmodel.disagreements apply --run data/runs/<name>

merges the verdicts into `label_overrides.csv`. Commit that file, retrain, and push the corrections into past sessions' CSVs with the app's developer-mode 「ラベル修正を適用」 button on the 設定 tab.

## Shipping a model

Copy the run's `scorerow.onnx` to `resources/model/scorerow.onnx` and commit it together with `model_card.json` copied to `resources/model/model_card.json`. A new model reaches users only through a new app release.
