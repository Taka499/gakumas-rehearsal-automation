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

from .geometry import ROW_H, ROW_W, TOT_H, TOT_W, model_input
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
    try:
        rows = [model_input(rgb, _regions["score"][s], "row") for s in range(3)]
        tots = [model_input(rgb, _regions["total"][s], "total") for s in range(3)]
    except ValueError as e:  # unexpected capture size
        return path, None, None, str(e)
    return path, np.stack(rows), np.stack(tots), None


def unique_rows(items: list[dict], counts: dict[str, int]) -> tuple[list[dict], int]:
    """Drop EVERY kept row whose screenshot appears in more than one CSV row.

    `counts` must count every CSV data row naming the screenshot, including rows
    `collect` discarded (no recovery value, unparseable scores): a screenshot
    with two CSV rows has two competing labels whichever of them is valid.
    Crops are written per screenshot, so keeping one would silently pick a label
    (and could move a human-checked row into training under another's label).
    """
    kept = [it for it in items if counts.get(it["_path"], 0) == 1]
    return kept, len(items) - len(kept)


def collect(sessions_root: Path) -> tuple[list[dict], dict[str, int]]:
    """(labelled rows, number of CSV data rows naming each screenshot path)."""
    items = []
    counts: dict[str, int] = {}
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
                if len(row) < 3:
                    continue
                shot = os.path.basename(row[2].replace("\\", "/"))
                path = sessions_root / d / "screenshots" / shot
                counts[str(path)] = counts.get(str(path), 0) + 1
                if len(row) <= ri or not row[ri]:
                    continue
                vals = parse_values(row[3:12])
                if vals is None:
                    continue
                if path.exists():
                    items.append({"session": d, "screenshot": shot, "recovery": row[ri],
                                  "values": vals, "_path": str(path)})
    return items, counts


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
    items, dropped = unique_rows(*collect(a.sessions))
    if dropped:
        print(f"dropped {dropped} CSV rows that share a screenshot with another row", flush=True)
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
