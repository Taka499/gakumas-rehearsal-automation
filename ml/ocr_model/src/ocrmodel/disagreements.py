"""Render model-vs-label disagreements for human adjudication, then fold verdicts into overrides.

    uv run python -m ocrmodel.disagreements render --run data/runs/<run> --sessions ../../target/release/output
    (fill the `verdict` column of <run>/disagreements.csv, looking at <run>/sheets/*.png)
    uv run python -m ocrmodel.disagreements apply --run data/runs/<run>

Optional, before filling verdicts for a score-row run:
    uv run python -m ocrmodel.disagreements hint --run data/runs/<row run> --total-run data/runs/<total run>         --sessions ../../target/release/output
adds a `hint` column: the stage total read by the total model, and which reading satisfies the
checksum c1 + c2 + c3 + floor(max / 5) == total — "label", "pred", "both", "neither", or
"no-total" (total unreadable). The hint is evidence for the human, not a verdict.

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
from .labels import parse_overrides, parse_row_text, total_value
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


def checksum_hint(label: str, pred: str, total: int | None) -> str:
    """Which score-row reading is consistent with the stage total."""
    if total is None:
        return "no-total"

    def ok(text):
        vals = parse_row_text(text)
        return vals is not None and total_value(vals) == total

    lo, po = ok(label), ok(pred)
    return {(True, False): "label", (False, True): "pred", (True, True): "both"}.get((lo, po), "neither")


def merge_overrides(existing: dict, rows: list[dict]) -> tuple[dict, int]:
    """Fold verdicts into the override table; return (new table, number of keys changed).

    'pred' and typed values install that score row. 'label' never writes:
    it is accepted only when it does not contradict the table — no override
    exists for the stage, or (score rows) the label shown IS the current
    override. A 'label' verdict that contradicts an existing override raises,
    because the sheet cannot tell a deliberate revision from a stale sheet
    applied after a newer correction; the human must type the values they
    want. A stage appearing twice in one sheet raises, whatever the verdicts.
    """
    seen: set = set()
    targets: dict = {}
    for r in rows:
        key = (r["session"], r["screenshot"], int(r["stage"]))
        if key in seen:
            raise ValueError(f"{key}: appears more than once in the sheet")
        seen.add(key)
        vals = verdict_values(r)
        if vals is None:
            if key in existing and (r["kind"] != "row" or parse_row_text(r["label"]) != existing[key]):
                raise ValueError(f"{key}: verdict 'label' contradicts the existing override {existing[key]}; "
                                 "type the score row you want instead of 'label'")
            continue
        targets[key] = vals
    out = dict(existing)
    changed = 0
    for key, vals in targets.items():
        if out.get(key) != vals:
            changed += 1
        out[key] = vals
    return out, changed


def validate_against_run(rows: list[dict], wrong: list[dict]) -> list[str]:
    """Problems with a filled-in sheet, checked against the run's wrong_*.json records.

    Every sheet row must match a recorded disagreement exactly on its identity
    and readings (group, session, screenshot, stage, kind, label, pred), so an
    accidental edit of those columns can never redirect a correction.
    """
    fields = ("group", "session", "screenshot", "stage", "kind", "label", "pred")
    known = {tuple(str(w[f]) for f in fields) for w in wrong}
    problems = []
    for n, r in enumerate(rows, start=2):
        if r.get("stage") not in ("1", "2", "3"):
            problems.append(f"line {n}: stage {r.get('stage')!r} is not 1..3")
        elif tuple(str(r.get(f, "")) for f in fields) not in known:
            problems.append(f"line {n}: does not match any disagreement recorded by this run (edited?)")
    return problems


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


def read_totals(total_run: Path, sessions: Path, config: Path, keys: list[tuple[str, str, int]]) -> dict:
    """Stage totals read by the trained total model for (session, screenshot, stage 1..3) keys."""
    import torch
    from .ctc import greedy_decode
    from .geometry import model_input
    from .net import OcrNet
    regions = json.loads(config.read_text(encoding="utf-8"))["total_regions"]
    net = OcrNet()
    net.load_state_dict(torch.load(total_run / "net.pt", map_location="cpu"))
    net.eval()
    out = {}
    with torch.no_grad():
        for key in keys:
            session, shot, stage = key
            rgb = np.asarray(Image.open(sessions / session / "screenshots" / shot).convert("RGB"))
            g = model_input(rgb, regions[stage - 1], "total")
            x = torch.from_numpy(g).float().div(255.0)[None, None]
            text, _ = greedy_decode(net(x)[0].numpy())
            out[key] = int(text) if text.isdigit() else None
    return out


def hint(run: Path, total_run: Path, sessions: Path, config: Path):
    path = run / "disagreements.csv"
    with open(path, encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    keys = sorted({(r["session"], r["screenshot"], int(r["stage"])) for r in rows if r["kind"] == "row"})
    totals = read_totals(total_run, sessions, config, keys)
    counts: dict[str, int] = {}
    for r in rows:
        if r["kind"] != "row":
            r["hint"] = ""
            continue
        t = totals[(r["session"], r["screenshot"], int(r["stage"]))]
        h = checksum_hint(r["label"], r["pred"], t)
        r["hint"] = f"{h} (total {t})"
        counts[h] = counts.get(h, 0) + 1
    with open(path, "w", encoding="utf-8", newline="") as f:
        w = csv.DictWriter(f, FIELDS + ["hint"])
        w.writeheader()
        for r in rows:
            w.writerow({k: r.get(k, "") for k in FIELDS + ["hint"]})
    print(f"hints written to {path}: {counts}")


def apply(run: Path, overrides_path: Path):
    with open(run / "disagreements.csv", encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    pending = [i + 2 for i, r in enumerate(rows) if not r["verdict"].strip()]
    if pending:
        sys.exit(f"{len(pending)} rows lack a verdict (CSV lines {pending[:10]}...)")
    wrong = []
    for g in ("gold", "hold", "train"):
        p = run / f"wrong_{g}.json"
        if p.exists():
            wrong += [w | {"group": g} for w in json.loads(p.read_text(encoding="utf-8"))]
    problems = validate_against_run(rows, wrong)
    if problems:
        sys.exit("refusing to apply:\n  " + "\n  ".join(problems[:20]))
    existing = parse_overrides(overrides_path.read_text(encoding="utf-8"))
    try:
        merged, added = merge_overrides(existing, rows)
    except ValueError as e:
        sys.exit(f"refusing to apply: {e}")
    # Write a sibling temp file, round-trip it through the strict parser, then
    # atomically replace: an interruption never leaves a truncated override table.
    tmp = overrides_path.with_name(overrides_path.name + ".tmp")
    with open(tmp, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["session", "screenshot", "stage", "c1", "c2", "c3"])
        for (s, shot, st), v in sorted(merged.items()):
            w.writerow([s, shot, st, *v])
    if parse_overrides(tmp.read_text(encoding="utf-8")) != merged:
        sys.exit(f"refusing to apply: {tmp} did not round-trip; {overrides_path} left unchanged")
    tmp.replace(overrides_path)
    print(f"{added} overrides added/changed; {len(merged)} total -> {overrides_path}")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("render")
    r.add_argument("--run", type=Path, required=True)
    r.add_argument("--sessions", type=Path, required=True)
    r.add_argument("--config", type=Path, default=REPO / "config.json")
    h = sub.add_parser("hint")
    h.add_argument("--run", type=Path, required=True)
    h.add_argument("--total-run", type=Path, required=True)
    h.add_argument("--sessions", type=Path, required=True)
    h.add_argument("--config", type=Path, default=REPO / "config.json")
    p = sub.add_parser("apply")
    p.add_argument("--run", type=Path, required=True)
    p.add_argument("--overrides", type=Path, default=PROJECT / "label_overrides.csv")
    a = ap.parse_args()
    if a.cmd == "render":
        render(a.run, a.sessions, a.config)
    elif a.cmd == "hint":
        hint(a.run, a.total_run, a.sessions, a.config)
    else:
        apply(a.run, a.overrides)


if __name__ == "__main__":
    main()
