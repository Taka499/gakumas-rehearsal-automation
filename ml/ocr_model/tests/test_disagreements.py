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


ORIG = "505524 408102 520252"


def test_label_verdict_contradicting_an_override_is_refused():
    # Codex review, round 1: apply 'pred', then revise to 'label' -> must not silently keep the override.
    # Round 2: the same shape arises from a STALE sheet applied after a newer correction -> must not
    # silently revert it either. Both are refused; the human types the values they want.
    from ocrmodel.disagreements import merge_overrides
    first, _ = merge_overrides({}, [d() | {"label": ORIG}])
    assert first[("S", "a.png", 1)] == [505525, 408101, 520252]
    with pytest.raises(ValueError, match="type the score row"):
        merge_overrides(first, [d(verdict="label") | {"label": ORIG}])
    typed, changed = merge_overrides(first, [d(verdict="505524 408102 520252") | {"label": ORIG}])
    assert typed[("S", "a.png", 1)] == [505524, 408102, 520252] and changed == 1


def test_total_kind_label_contradicting_an_override_is_refused():
    from ocrmodel.disagreements import merge_overrides
    existing = {("S", "a.png", 1): [1, 2, 3]}
    with pytest.raises(ValueError):
        merge_overrides(existing, [d(kind="total", verdict="label") | {"label": "999"}])


def test_label_verdict_consistent_with_table_is_a_no_op():
    from ocrmodel.disagreements import merge_overrides
    merged, changed = merge_overrides({}, [d(verdict="label") | {"label": "1 2 3"}])
    assert merged == {} and changed == 0
    existing = {("S", "a.png", 1): [1, 2, 3]}  # sheet from a run trained WITH the override shows it as the label
    merged, changed = merge_overrides(existing, [d(verdict="label") | {"label": "1 2 3"}])
    assert merged == existing and changed == 0


def test_stage_twice_in_one_sheet_rejected_whatever_the_verdicts():
    from ocrmodel.disagreements import merge_overrides
    for second in (d(verdict="1 2 3"), d(verdict="label") | {"label": ORIG}, d()):
        with pytest.raises(ValueError):
            merge_overrides({}, [d(), second])


def test_validate_against_run_rejects_edited_identity_or_reading():
    from ocrmodel.disagreements import validate_against_run
    rec = {"group": "hold", "session": "S", "screenshot": "a.png", "stage": 1, "kind": "row",
           "label": "1 2 3", "pred": "1 2 4"}
    good = {k: str(v) for k, v in rec.items()} | {"verdict": "pred"}
    assert validate_against_run([good], [rec]) == []
    for field, bad in (("screenshot", "b.png"), ("stage", "2"), ("pred", "9 9 9"), ("stage", "4")):
        assert validate_against_run([good | {field: bad}], [rec]), field
