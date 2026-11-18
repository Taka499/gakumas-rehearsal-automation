"""Render model-vs-label disagreements for human adjudication, then fold verdicts into overrides.

    uv run python -m ocrmodel.disagreements render --run data/runs/<run> --sessions ../../target/release/output
    (fill the `verdict` column of <run>/disagreements.csv, looking at <run>/sheets/*.png)
    uv run python -m ocrmodel.disagreements apply --run data/runs/<run>

Verdict values:
    label        the CSV label is right (model wrong) — no override
    pred         the model's score-row reading is right (row disagreements only)
    c1 c2 c3     the true score row, typed by hand (0 for a dash); required to fix a total
    (empty)      not yet adjudicated — `apply` refuses to run while any remain
"""
import argparse
import csv
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from .geometry import crop_box
from .labels import parse_overrides, parse_row_text
from .prep import REPO
from .split import PROJECT

FIELDS = ["group", "tag", "session", "screenshot", "stage", "kind", "label", "pred", "conf", "verdict"]
PER_SHEET = 24
SCALE = 2


def verdict_values(row: dict) -> list[int] | None:
    """The adjudicated true score row for a disagreement, or None when the label stands.

    Raises ValueError for an empty or malformed verdict.
    """
    v = row["verdict"].strip()
    if v == "label":
        return None
    if v == "pred":
        if row["kind"] != "row":
            raise ValueError("verdict 'pred' only applies to score-row disagreements; type the row for totals")
        vals = parse_row_text(row["pred"])
        if vals is None:
            raise ValueError(f"model reading {row['pred']!r} is not three values; type the row instead")
        return vals
    toks = v.split()
    if len(toks) == 3 and all(t.isdigit() for t in toks):
        return [int(t) for t in toks]
    raise ValueError(f"verdict must be 'label', 'pred', or three integers, got {v!r}")


def merge_overrides(existing: dict, rows: list[dict]) -> tuple[dict, int]:
    out = dict(existing)
    added = 0
    for r in rows:
        vals = verdict_values(r)
        if vals is not None:
            key = (r["session"], r["screenshot"], int(r["stage"]))
            if out.get(key) != vals:
                added += 1
            out[key] = vals
    return out, added


def render(run: Path, sessions: Path, config: Path):
    cfg = json.loads(config.read_text(encoding="utf-8"))
    regions = {"row": cfg["score_regions"], "total": cfg["total_regions"]}
    rows = []
    for g in ("gold", "hold", "train"):
        p = run / f"wrong_{g}.json"
        if p.exists():
            rows += [w | {"group": g} for w in json.loads(p.read_text(encoding="utf-8"))]
    out_csv = run / "disagreements.csv"
    if out_csv.exists():
        sys.exit(f"{out_csv} exists (may hold verdicts); move it away to re-render")
    with open(out_csv, "w", encoding="utf-8", newline="") as f:
        w = csv.DictWriter(f, FIELDS)
        w.writeheader()
        for r in rows:
            w.writerow({k: r.get(k, "") for k in FIELDS} | {"verdict": ""})
    sheets = run / "sheets"
    sheets.mkdir(exist_ok=True)
    for page in range(0, len(rows), PER_SHEET):
        tiles = []
        for n, r in enumerate(rows[page:page + PER_SHEET], start=page + 2):  # n = CSV line number
            img = Image.open(sessions / r["session"] / "screenshots" / r["screenshot"]).convert("RGB")
            x0, y0, rw, rh = crop_box(regions[r["kind"]][r["stage"] - 1], *img.size)
            crop = img.crop((max(0, x0 - 4), max(0, y0 - 6), x0 + rw + 4, y0 + rh + 6))
            crop = crop.resize((crop.width * SCALE, crop.height * SCALE), Image.NEAREST)
            tile = Image.new("RGB", (max(crop.width, 900), crop.height + 34), "white")
            tile.paste(crop, (0, 34))
            d = ImageDraw.Draw(tile)
            d.text((4, 2), f"line {n} [{r['group']}/{r['tag']}] {r['session']}/{r['screenshot']} stage {r['stage']} {r['kind']}",
                   fill="black")
            d.text((4, 17), f"label: {r['label']}    model: {r['pred']}  (conf {r['conf']})", fill="firebrick")
            tiles.append(tile)
        sheet = Image.new("RGB", (max(t.width for t in tiles), sum(t.height + 4 for t in tiles)), "gray")
        y = 0
        for t in tiles:
            sheet.paste(t, (0, y)); y += t.height + 4
        sheet.save(sheets / f"sheet_{page // PER_SHEET + 1:03d}.png")
    print(f"{len(rows)} disagreements -> {out_csv}, {sheets}")


def apply(run: Path, overrides_path: Path):
    with open(run / "disagreements.csv", encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    pending = [i + 2 for i, r in enumerate(rows) if not r["verdict"].strip()]
    if pending:
        sys.exit(f"{len(pending)} rows lack a verdict (CSV lines {pending[:10]}...)")
    existing = parse_overrides(overrides_path.read_text(encoding="utf-8"))
    merged, added = merge_overrides(existing, rows)
    with open(overrides_path, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["session", "screenshot", "stage", "c1", "c2", "c3"])
        for (s, shot, st), v in sorted(merged.items()):
            w.writerow([s, shot, st, *v])
    print(f"{added} overrides added/changed; {len(merged)} total -> {overrides_path}")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("render")
    r.add_argument("--run", type=Path, required=True)
    r.add_argument("--sessions", type=Path, required=True)
    r.add_argument("--config", type=Path, default=REPO / "config.json")
    p = sub.add_parser("apply")
    p.add_argument("--run", type=Path, required=True)
    p.add_argument("--overrides", type=Path, default=PROJECT / "label_overrides.csv")
    a = ap.parse_args()
    if a.cmd == "render":
        render(a.run, a.sessions, a.config)
    else:
        apply(a.run, a.overrides)


if __name__ == "__main__":
    main()
