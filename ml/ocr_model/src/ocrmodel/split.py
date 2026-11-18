"""Choose the held-out sessions once and freeze them in split.json (checked in).

    uv run python -m ocrmodel.split --data data

Random (not temporal) sessions: the latest sessions contained no overlap
(`repaired`) rows, so a temporal holdout never tests the hard case. Changing the
split invalidates the replay gate, hence --force is required to overwrite.
"""
import argparse
import hashlib
import json
import random
import sys
from pathlib import Path

PROJECT = Path(__file__).resolve().parents[2]
SEED = 20261119


def choose_holdout(sessions: list[str], seed: int = SEED, fraction: int = 7) -> list[str]:
    s = sorted(set(sessions))
    return sorted(random.Random(seed).sample(s, len(s) // fraction))


def split_hash(holdout: list[str]) -> str:
    return hashlib.sha256("\n".join(sorted(holdout)).encode()).hexdigest()[:16]


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", type=Path, default=Path("data"))
    ap.add_argument("--out", type=Path, default=PROJECT / "split.json")
    ap.add_argument("--force", action="store_true")
    a = ap.parse_args()
    if a.out.exists() and not a.force:
        sys.exit(f"{a.out} exists; pass --force to re-split (invalidates earlier gate results)")
    items = json.loads((a.data / "index.json").read_text(encoding="utf-8"))["items"]
    sessions = sorted({it["session"] for it in items})
    hold = choose_holdout(sessions)
    a.out.write_text(json.dumps({"seed": SEED, "sessions_total": len(sessions), "hash": split_hash(hold),
                                 "holdout": hold}, indent=1) + "\n", encoding="utf-8")
    print(f"{len(hold)}/{len(sessions)} sessions held out -> {a.out} (hash {split_hash(hold)})")


if __name__ == "__main__":
    main()
