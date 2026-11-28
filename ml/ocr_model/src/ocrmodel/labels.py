"""Label construction and label overrides. Pure functions, no file I/O."""
import csv
import io

# CTC alphabet. Index 0 is the CTC blank; ALPHABET[i] is class i + 1.
# "-" is the on-screen em-dash in an empty character slot (stored as 0 in CSVs).
ALPHABET = "0123456789 -"
NUM_CLASSES = len(ALPHABET) + 1


def parse_values(cells: list[str]) -> list[int] | None:
    """Nine CSV score cells -> ints, or None if any cell is not a plain integer."""
    if len(cells) != 9 or not all(c.isdigit() for c in cells):
        return None
    return [int(c) for c in cells]


def row_text(stage_vals: list[int]) -> str:
    """Score-row label: three values separated by spaces, 0 rendered as '-'."""
    return " ".join("-" if v == 0 else str(v) for v in stage_vals)


def total_value(stage_vals: list[int]) -> int:
    """Stage total shown on screen: c1 + c2 + c3 + floor(max / 5) (src/ocr/reconcile.rs)."""
    return sum(stage_vals) + max(stage_vals) // 5


def encode(text: str) -> list[int]:
    return [ALPHABET.index(ch) + 1 for ch in text]


def parse_row_text(text: str) -> list[int] | None:
    """Decoded score-row text -> three ints (dash = 0), or None if it isn't three tokens."""
    toks = text.split(" ")
    if len(toks) != 3:
        return None
    out = []
    for t in toks:
        if t == "-":
            out.append(0)
        elif t.isdigit():
            out.append(int(t))
        else:
            return None
    return out


OverrideKey = tuple[str, str, int]  # (session folder, screenshot file name, stage 1..3)
OVERRIDE_HEADER = ["session", "screenshot", "stage", "c1", "c2", "c3"]


def parse_overrides(text: str) -> dict[OverrideKey, list[int]]:
    """Parse label_overrides.csv (header session,screenshot,stage,c1,c2,c3; stage is 1-based)."""
    out: dict[OverrideKey, list[int]] = {}
    rows = csv.DictReader(io.StringIO(text))
    if rows.fieldnames != OVERRIDE_HEADER:
        raise ValueError(f"label_overrides.csv header must be {','.join(OVERRIDE_HEADER)}, got {rows.fieldnames}")
    for n, r in enumerate(rows, start=2):
        if None in r or None in r.values():
            raise ValueError(f"label_overrides.csv line {n}: expected exactly {len(OVERRIDE_HEADER)} fields")
        if r["stage"] not in ("1", "2", "3"):
            raise ValueError(f"label_overrides.csv line {n}: stage must be 1..3, got {r['stage']!r}")
        cells = [r["c1"], r["c2"], r["c3"]]
        if not all(c is not None and c.isdigit() for c in cells):
            raise ValueError(f"label_overrides.csv line {n}: scores must be non-negative integers, got {cells}")
        key = (r["session"], r["screenshot"], int(r["stage"]))
        if key in out:
            raise ValueError(f"label_overrides.csv line {n}: duplicate entry for {key}")
        out[key] = [int(c) for c in cells]
    return out


def apply_overrides(session: str, screenshot: str, vals: list[int],
                    overrides: dict[OverrideKey, list[int]]) -> tuple[list[int], list[bool]]:
    """Return (values with overrides applied, per-stage 'was overridden' flags)."""
    out = list(vals)
    hit = [False, False, False]
    for s in range(3):
        o = overrides.get((session, screenshot, s + 1))
        if o is not None:
            out[3 * s:3 * s + 3] = o
            hit[s] = True
    return out, hit
