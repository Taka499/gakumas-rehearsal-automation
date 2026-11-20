"""Write the Rust parity fixture: what the shipped models produce for known screenshots.

    uv run python -m ocrmodel.export_fixtures

Reads the screenshots in tests/fixtures/overlap_samples/ and tests/fixtures/model_parity/
(both capture sizes, 721x1281 and 720x1280) and the shipped models in resources/model/,
and writes src/ocr/testdata/model_parity.json, which `src/ocr/model.rs` tests compare against:

  crops[]   for every screenshot x stage x kind: the SHA-256 of the exact uint8 model input
            (proves Rust preprocessing is byte-identical), the greedy-decoded text and the
            minimum per-character confidence (proves end-to-end agreement);
  logits[]  full logits for three crops (a 721-wide row, a 720-wide row, a total), rounded to
            6 decimals (proves the Rust runtime reproduces ONNX Runtime numerically).
Re-run after shipping a new model; commit the JSON with it.
"""
import hashlib
import json
import sys
from pathlib import Path

import numpy as np
import onnxruntime as ort
from PIL import Image

from .ctc import greedy_decode
from .geometry import model_input
from .prep import REPO

ONNX = {"row": REPO / "resources/model/scorerow.onnx", "total": REPO / "resources/model/stagetotal.onnx"}
FIXTURE_DIRS = [REPO / "tests/fixtures/overlap_samples", REPO / "tests/fixtures/model_parity"]
OUT = REPO / "src/ocr/testdata/model_parity.json"


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    cfg = json.loads((REPO / "config.json").read_text(encoding="utf-8"))
    regions = {"row": cfg["score_regions"], "total": cfg["total_regions"]}
    sess = {k: ort.InferenceSession(str(p), providers=["CPUExecutionProvider"]) for k, p in ONNX.items()}
    crops, logits, want_full = [], [], {}
    for d in FIXTURE_DIRS:
        for png in sorted(d.glob("*.png")):
            rgb = np.asarray(Image.open(png).convert("RGB"))
            for kind in ("row", "total"):
                for stage in range(3):
                    g = model_input(rgb, regions[kind][stage], kind)
                    x = (g.astype(np.float32) / 255.0)[None, None]
                    lg = sess[kind].run(None, {"x": x})[0][0]  # [13, T]
                    text, conf = greedy_decode(lg)
                    rel = png.relative_to(REPO).as_posix()
                    crops.append({"image": rel, "kind": kind, "stage": stage + 1,
                                  "width": int(g.shape[1]), "height": int(g.shape[0]),
                                  "sha256": hashlib.sha256(g.tobytes()).hexdigest(),
                                  "text": text, "min_conf": round(conf, 6)})
                    tag = (kind, rgb.shape[1])
                    if stage == 0 and tag in (("row", 721), ("row", 720), ("total", 721)) and tag not in want_full:
                        want_full[tag] = True
                        logits.append({"image": rel, "kind": kind, "stage": 1,
                                       "logits": np.round(lg.T, 6).tolist()})  # [T][13]
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps({"crops": crops, "logits": logits}, separators=(",", ":")) + "\n", encoding="utf-8")
    print(f"{len(crops)} crops, {len(logits)} full-logit samples -> {OUT} ({OUT.stat().st_size / 1e3:.0f} kB)")


if __name__ == "__main__":
    main()
