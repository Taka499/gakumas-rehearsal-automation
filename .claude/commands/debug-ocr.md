Debug OCR crop regions for a screenshot to diagnose score extraction issues.

Usage: /debug-ocr <screenshot_path>

Steps:
1. Run the debug script:
   ```
   uv run scripts/debug_ocr_regions.py $ARGUMENTS --config config.json
   ```
2. Read all generated images from the project root `debug/` folder using the Read tool:
   - `debug/original.png` — copy of the original screenshot for comparison
   - `debug/regions_overlay.png` — full screenshot with the score-row and stage-total region rectangles
   - `debug/stage{1,2,3}_row_crop.png`, `debug/stage{1,2,3}_total_crop.png` — raw cropped sub-images
   - `debug/stage{1,2,3}_row_model.png`, `debug/stage{1,2,3}_total_model.png` — the exact grayscale input the OCR models see (byte-identical to `src/ocr/model.rs` preprocessing)
3. Read what the models make of it: copy the screenshot into an empty folder and run
   ```
   GAKUMAS_NO_MANIFEST=1 GAKUMAS_OCR_DIR=<that folder> cargo test ocr_folder_dump -- --ignored --nocapture
   ```
   which prints, per stage, the raw score-row and total readings with their confidences, the reconciled scores, and the recovery flag.
4. Report:
   - The pixel coordinates of each stage's row and total crop
   - Whether each region covers its numbers without clipping digits, and any `UNSUPPORTED native size` line from the script (the models only accept 28-px-high rows 720/721 px wide and 44-px-high totals 288 px wide; they never resample or pad)
   - The model readings and recovery per stage, and where they disagree with the screenshot
   - Note that `score_regions` / `total_regions` are part of the models' input contract: moving them changes what the models see and needs retraining (`ml/ocr_model/README.md`), not just a config edit
