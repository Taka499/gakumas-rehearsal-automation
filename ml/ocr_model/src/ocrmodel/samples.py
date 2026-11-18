"""Turn the prep index into labelled training/evaluation samples. Pure logic.

Groups:
  gold  — stages of human-checked rows (recovery manual/verified), any session. Never trained on.
  hold  — stages from held-out sessions (split.json). Never trained on.
  train — everything else whose label is trustworthy: recovery ok/repaired, or any stage
          with an adjudicated override.
Stages of `flagged` rows without an override are dropped (their values are unverified).
Each kept stage yields two samples: the score row and the stage total.
"""
from dataclasses import dataclass

from .labels import OverrideKey, apply_overrides, row_text, total_value

GOLD_RECOVERY = {"manual", "verified"}
TRUSTED_RECOVERY = {"ok", "repaired"}


@dataclass(frozen=True)
class Sample:
    item: int      # index into index.json items / the crop arrays
    stage: int     # 0..2
    kind: str      # "row" | "total"
    text: str      # CTC target
    tag: str       # recovery value, or "override" when an override supplied the label


def build_samples(items: list[dict], holdout: set[str],
                  overrides: dict[OverrideKey, list[int]]) -> dict[str, list[Sample]]:
    groups: dict[str, list[Sample]] = {"train": [], "hold": [], "gold": []}
    for i, it in enumerate(items):
        if not it.get("ok", True):
            continue
        vals, hit = apply_overrides(it["session"], it["screenshot"], it["values"], overrides)
        rec = it["recovery"]
        for s in range(3):
            stage_vals = vals[3 * s:3 * s + 3]
            if sum(stage_vals) == 0:
                continue
            if rec in GOLD_RECOVERY:
                group = "gold"
            elif not (rec in TRUSTED_RECOVERY or hit[s]):
                continue
            elif it["session"] in holdout:
                group = "hold"
            else:
                group = "train"
            tag = "override" if hit[s] else rec
            groups[group].append(Sample(i, s, "row", row_text(stage_vals), tag))
            groups[group].append(Sample(i, s, "total", str(total_value(stage_vals)), tag))
    return groups
