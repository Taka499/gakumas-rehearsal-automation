"""M4 offline replay gate: the shipping model engine vs. the recorded Tesseract results.

    uv run python -m ocrmodel.replay prepare --sessions ../../target/release/output --out data/replay
    (from the repository root)
    GAKUMAS_NO_MANIFEST=1 CARGO_PROFILE_RELEASE_LTO=false GAKUMAS_REPLAY_IN=ml/ocr_model/data/replay/paths.json \
        GAKUMAS_REPLAY_OUT=ml/ocr_model/data/replay/model.json \
        cargo test --release ocr_model_replay -- --ignored --nocapture
    uv run python -m ocrmodel.replay report --out data/replay

`prepare` selects the replay set — every CSV row of the held-out sessions in split.json
("hold") and every human-checked row (recovery manual/verified) of any session ("gold") —
and writes `items.json` plus `paths.json`, the screenshot list the Rust test reads. The
Rust test runs `ocr::model::read_screenshot_model` (both models + reconcile, exactly what
ships) on each screenshot. `report` compares, per CSV row:

  truth      the CSV values with label_overrides.csv applied. A stage's truth is "known"
             when the row was recorded ok/repaired/manual/verified or an override covers
             the stage; a stage of a `flagged` row with no override is "unknown".
  Tesseract  the baseline is what was recorded at capture time (plan decision D18), not a
             re-run. Row-level, because `recovery` is per row: flagged when recorded
             flagged/manual/verified (human-checked rows were, in practice, reviewed
             because they were flagged); silently wrong when recorded ok/repaired and an
             override changed a value.
  model      flagged when any stage is flagged; silently wrong when no stage is flagged
             and a stage with known truth differs from it; unverified when no stage is
             flagged and a stage's truth is unknown.

Gate (plan D6): model flagged rows <= Tesseract flagged rows, and zero model silently
wrong rows after adjudication. `report` writes wrong_hold.json / wrong_gold.json in the
format `ocrmodel.disagreements` reads — every stage whose model scores differ from the
truth, plus every unflagged model stage whose truth is unknown — so the usual
render / hint / apply loop adjudicates them (`--run data/replay`). For a stage of the
second kind label and pred are equal; verdict `pred` records the model's reading as truth.
"""
import argparse
import json
import sys
from pathlib import Path

from .labels import apply_overrides, parse_overrides, row_text
from .prep import collect, unique_rows
from .samples import GOLD_RECOVERY, TRUSTED_RECOVERY
from .split import PROJECT

KNOWN_RECOVERY = TRUSTED_RECOVERY | GOLD_RECOVERY
TESSERACT_FLAGGED = {"flagged"} | GOLD_RECOVERY


def select(items: list[dict], holdout: set[str]) -> list[dict]:
    """The replay set: human-checked rows of any session (gold), every row of held-out sessions (hold)."""
    out = []
    for it in items:
        if it["recovery"] in GOLD_RECOVERY:
            out.append(it | {"group": "gold"})
        elif it["session"] in holdout:
            out.append(it | {"group": "hold"})
    return out


def compare(item: dict, model: dict, overrides: dict) -> dict:
    """One CSV row against the model's reading of its screenshot (one `model.json` entry)."""
    recorded = item["values"]
    truth, hit = apply_overrides(item["session"], item["screenshot"], recorded, overrides)
    rec = item["recovery"]
    tess_flagged = rec in TESSERACT_FLAGGED
    tess_silent = not tess_flagged and truth != recorded
    if "error" in model:
        return {"group": item["group"], "error": model["error"], "tess_flagged": tess_flagged,
                "tess_silent_wrong": tess_silent, "model_flagged": True, "model_silent_wrong": False,
                "model_unverified": False, "stages": []}
    stages = []
    for s in range(3):
        m = model["stages"][s]
        t = truth[3 * s:3 * s + 3]
        stages.append({"stage": s + 1, "truth": t, "known": rec in KNOWN_RECOVERY or hit[s],
                       "scores": m["scores"], "flag": m["flag"], "wrong": m["scores"] != t,
                       "row_text": m["row_text"], "row_conf": m["row_conf"], "total": m["total"]})
    model_flagged = any(st["flag"] == "flagged" for st in stages)
    return {
        "group": item["group"], "tess_flagged": tess_flagged, "tess_silent_wrong": tess_silent,
        "model_flagged": model_flagged,
        "model_silent_wrong": not model_flagged and any(st["known"] and st["wrong"] for st in stages),
        "model_unverified": not model_flagged and any(not st["known"] for st in stages),
        "stages": stages,
    }


def summarize(records: list[dict]) -> dict:
    out = {}
    for g in ("hold", "gold", "all"):
        rs = [r for r in records if g == "all" or r["group"] == g]
        sts = [st for r in rs for st in r["stages"]]
        out[g] = {
            "rows": len(rs),
            "errors": sum("error" in r for r in rs),
            "tesseract_flagged_rows": sum(r["tess_flagged"] for r in rs),
            "tesseract_silent_wrong_rows": sum(r["tess_silent_wrong"] for r in rs),
            "model_flagged_rows": sum(r["model_flagged"] for r in rs),
            "model_silent_wrong_rows": sum(r["model_silent_wrong"] for r in rs),
            "model_unverified_rows": sum(r["model_unverified"] for r in rs),
            "model_stages": {f: sum(st["flag"] == f for st in sts) for f in ("ok", "repaired", "flagged")},
            "model_wrong_stages": sum(st["wrong"] for st in sts),
        }
    a = out["all"]
    out["gate"] = {
        "no_errors": a["errors"] == 0,
        "flagged_ok":a["model_flagged_rows"] <= a["tesseract_flagged_rows"],
        "silent_wrong_ok": a["model_silent_wrong_rows"] == 0,
        "unadjudicated": a["model_silent_wrong_rows"] + a["model_unverified_rows"],
    }
    g = out["gate"]
    g["pass"] = g["no_errors"] and g["flagged_ok"] and g["silent_wrong_ok"] and g["unadjudicated"] == 0
    return out


def to_adjudicate(item: dict, rec: dict) -> list[dict]:
    """Records for ocrmodel.disagreements: stages the model got wrong, or read unflagged with unknown truth."""
    out = []
    for st in rec["stages"]:
        if st["wrong"] or (not st["known"] and st["flag"] != "flagged"):
            out.append({"session": item["session"], "screenshot": item["screenshot"], "stage": st["stage"],
                        "kind": "row", "tag": f"{item['recovery']}->{st['flag']}",
                        "label": row_text(st["truth"]), "pred": row_text(st["scores"]),
                        "conf": round(st["row_conf"], 4), "raw": st["row_text"], "total": st["total"]})
    return out


def prepare(sessions: Path, out: Path):
    holdout = set(json.loads((PROJECT / "split.json").read_text(encoding="utf-8"))["holdout"])
    items, dropped = unique_rows(*collect(sessions.resolve()))  # absolute: the Rust test runs from the repo root
    chosen = select(items, holdout)
    out.mkdir(parents=True, exist_ok=True)
    (out / "items.json").write_text(json.dumps(chosen), encoding="utf-8")
    (out / "paths.json").write_text(json.dumps([it["_path"] for it in chosen]), encoding="utf-8")
    n = {g: sum(it["group"] == g for it in chosen) for g in ("hold", "gold")}
    print(f"{len(chosen)} rows ({n}); {dropped} rows sharing a screenshot dropped -> {out}")


def report(out: Path, overrides_path: Path):
    items = json.loads((out / "items.json").read_text(encoding="utf-8"))
    model = {m["path"]: m for m in json.loads((out / "model.json").read_text(encoding="utf-8"))}
    overrides = parse_overrides(overrides_path.read_text(encoding="utf-8"))
    missing = [it["_path"] for it in items if it["_path"] not in model]
    if missing:
        sys.exit(f"{len(missing)} screenshots missing from model.json (stale? re-run the Rust replay): {missing[:3]}")
    records, wrong = [], {"hold": [], "gold": []}
    for it in items:
        rec = compare(it, model[it["_path"]], overrides)
        records.append(rec)
        wrong[it["group"]] += to_adjudicate(it, rec)
    summary = summarize(records)
    for g, w in wrong.items():
        (out / f"wrong_{g}.json").write_text(json.dumps(w, indent=0), encoding="utf-8")
    (out / "report.json").write_text(json.dumps(summary, indent=1), encoding="utf-8")
    print(json.dumps(summary, indent=1))
    print(f"to adjudicate: hold {len(wrong['hold'])}, gold {len(wrong['gold'])} stages -> {out}/wrong_*.json")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("--sessions", required=True, type=Path)
    p.add_argument("--out", type=Path, default=Path("data/replay"))
    r = sub.add_parser("report")
    r.add_argument("--out", type=Path, default=Path("data/replay"))
    r.add_argument("--overrides", type=Path, default=PROJECT / "label_overrides.csv")
    a = ap.parse_args()
    if a.cmd == "prepare":
        prepare(a.sessions, a.out)
    else:
        report(a.out, a.overrides)


if __name__ == "__main__":
    main()
