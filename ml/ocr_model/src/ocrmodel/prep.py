"""Extract score-row and stage-total crops from session folders into memory-mapped arrays.

    uv run python -m ocrmodel.prep --sessions ../../target/release/output --out data

Writes into --out:
    rows.npy    uint8 [N, 3, ROW_H, ROW_W]  grayscale score-row crops (stage-major)
    totals.npy  uint8 [N, 3, TOT_H, TOT_W]  grayscale stage-total crops
    index.json  {"items": [{session, screenshot, recovery, values, ok}, ...]} (same order)

Only CSV rows carrying a `recovery` value are kept (older rows may hold silent
overlap misreads). Values are the raw CSV values; overrides are applied at
training time so editing label_overrides.csv never requires re-running prep.
"""
import argparse
import csv
import json
import os
import sys
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from PIL import Image

from .geometry import ROW_H, ROW_W, TOT_H, TOT_W, crop_gray, pad_width
from .labels import parse_values

REPO = Path(__file__).resolve().parents[4]

_regions: dict = {}


def _init(regions):
    _regions.update(regions)


def _crop(path: str):
    try:
        rgb = np.asarray(Image.open(path).convert("RGB"))
    except Exception as e:  # unreadable/truncated PNG: skip the row, keep going
        return path, None, None, str(e)
    rows, tots = [], []
    for s in range(3):
        r = crop_gray(rgb, _regions["score"][s])
        t = crop_gray(rgb, _regions["total"][s])
        if r.shape[0] != ROW_H or t.shape[0] != TOT_H:
            return path, None, None, f"unexpected crop heights {r.shape} {t.shape} (image {rgb.shape})"
        rows.append(pad_width(r, ROW_W))
        tots.append(pad_width(t, TOT_W))
    return path, np.stack(rows), np.stack(tots), None


def collect(sessions_root: Path) -> list[dict]:
    items = []
    for d in sorted(os.listdir(sessions_root)):
        csv_path = sessions_root / d / "results.csv"
        if not csv_path.exists():
            continue
        with open(csv_path, encoding="utf-8-sig", newline="") as f:
            r = csv.reader(f)
            header = next(r, None)
            if not header or "recovery" not in header:
                continue
            ri = header.index("recovery")
            for row in r:
                if len(row) <= ri or not row[ri]:
                    continue
                vals = parse_values(row[3:12])
                if vals is None:
                    continue
                shot = os.path.basename(row[2].replace("\\", "/"))
                path = sessions_root / d / "screenshots" / shot
                if path.exists():
                    items.append({"session": d, "screenshot": shot, "recovery": row[ri],
                                  "values": vals, "_path": str(path)})
    return items


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--sessions", required=True, type=Path, help="folder holding YYYYMMDD_HHMMSS session dirs")
    ap.add_argument("--config", type=Path, default=REPO / "config.json", help="app config with score/total regions")
    ap.add_argument("--out", type=Path, default=Path("data"))
    ap.add_argument("--workers", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    a = ap.parse_args()

    cfg = json.loads(a.config.read_text(encoding="utf-8"))
    regions = {"score": cfg["score_regions"], "total": cfg["total_regions"]}
    items = collect(a.sessions)
    print(f"{len(items)} labelled screenshots in {len(set(i['session'] for i in items))} sessions", flush=True)

    a.out.mkdir(parents=True, exist_ok=True)
    n = len(items)
    rows = np.lib.format.open_memmap(a.out / "rows.npy", "w+", np.uint8, (n, 3, ROW_H, ROW_W))
    tots = np.lib.format.open_memmap(a.out / "totals.npy", "w+", np.uint8, (n, 3, TOT_H, TOT_W))
    ok = np.zeros(n, bool)
    by_path = {it["_path"]: k for k, it in enumerate(items)}
    with Pool(a.workers, initializer=_init, initargs=(regions,)) as pool:
        for done, (path, r, t, err) in enumerate(pool.imap_unordered(_crop, by_path, chunksize=32), 1):
            k = by_path[path]
            if err:
                print(f"skip {path}: {err}", flush=True)
            else:
                rows[k], tots[k], ok[k] = r, t, True
            if done % 5000 == 0:
                print(f"  {done}/{n}", flush=True)
    rows.flush(); tots.flush()
    index = [{kk: vv for kk, vv in it.items() if kk != "_path"} | {"ok": bool(ok[k])}
             for k, it in enumerate(items)]
    (a.out / "index.json").write_text(json.dumps({"items": index}), encoding="utf-8")
    print(f"wrote {int(ok.sum())}/{n} -> {a.out}", flush=True)


if __name__ == "__main__":
    main()
