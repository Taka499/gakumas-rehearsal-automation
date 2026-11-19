import pytest

from ocrmodel.disagreements import merge_overrides, verdict_values


def d(kind="row", pred="505525 408101 520252", verdict="pred", stage="1"):
    return {"session": "S", "screenshot": "a.png", "stage": stage, "kind": kind, "pred": pred, "verdict": verdict}


def test_label_verdict_means_no_override():
    assert verdict_values(d(verdict="label")) is None


def test_pred_verdict_uses_model_row():
    assert verdict_values(d()) == [505525, 408101, 520252]
    assert verdict_values(d(pred="1001 - -")) == [1001, 0, 0]


def test_pred_verdict_rejected_for_totals_and_garbled_reads():
    with pytest.raises(ValueError):
        verdict_values(d(kind="total", pred="1916133"))
    with pytest.raises(ValueError):  # even a three-token total reading must not become a row
        verdict_values(d(kind="total", pred="1 2 3"))
    with pytest.raises(ValueError):
        verdict_values(d(pred="7637042812 219466"))


def test_typed_verdict_and_bad_verdicts():
    assert verdict_values(d(kind="total", verdict=" 1 2 3 ")) == [1, 2, 3]
    for bad in ("", "1 2", "a b c", "PRED"):
        with pytest.raises(ValueError):
            verdict_values(d(verdict=bad))


def test_merge_counts_only_real_changes():
    existing = {("S", "a.png", 1): [505525, 408101, 520252]}
    merged, added = merge_overrides(existing, [d(), d(stage="2", verdict="1 2 3"), d(stage="3", verdict="label")])
    assert added == 1
    assert merged == {("S", "a.png", 1): [505525, 408101, 520252], ("S", "a.png", 2): [1, 2, 3]}


def test_checksum_hint_picks_the_consistent_reading():
    from ocrmodel.disagreements import checksum_hint
    # 505,525 + 408,101 + 520,252 + floor(520,252 / 5) = 1,537,928
    assert checksum_hint("505524 408102 520252", "505525 408101 520252", 1537928) == "both"  # ±1 swap keeps the sum
    assert checksum_hint("121659 - -", "121661 - -", 121661 + 121661 // 5) == "pred"
    assert checksum_hint("121661 - -", "121659 - -", 121661 + 121661 // 5) == "label"
    assert checksum_hint("1 2 3", "4 5 6", 999) == "neither"
    assert checksum_hint("1 2 3", "7637042812 3", 3) == "neither"   # unparseable reading never matches
    assert checksum_hint("1 2 3", "4 5 6", None) == "no-total"
