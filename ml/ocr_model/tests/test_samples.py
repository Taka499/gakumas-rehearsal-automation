from ocrmodel.samples import build_samples


def item(session, rec, vals, shot="001.png", ok=True):
    return {"session": session, "screenshot": shot, "recovery": rec, "values": vals, "ok": ok}


V = [1, 2, 3, 4, 5, 6, 7, 8, 9]


def rows_of(groups, g):
    return [(s.item, s.stage, s.text, s.tag) for s in groups[g] if s.kind == "row"]


def test_grouping_by_recovery_and_holdout():
    items = [item("A", "ok", V), item("B", "repaired", V), item("H", "ok", V),
             item("A", "verified", V), item("A", "flagged", V)]
    g = build_samples(items, holdout={"H"}, overrides={})
    assert {s.item for s in g["train"]} == {0, 1}
    assert {s.item for s in g["hold"]} == {2}
    assert {s.item for s in g["gold"]} == {3}          # gold wins over train
    assert all(s.item != 4 for grp in g.values() for s in grp)  # flagged dropped


def test_gold_from_holdout_session_is_still_gold():
    g = build_samples([item("H", "manual", V)], holdout={"H"}, overrides={})
    assert len(g["gold"]) == 6 and not g["hold"]


def test_each_stage_yields_row_and_total():
    g = build_samples([item("A", "ok", [10, 0, 0, 1, 2, 3, 4, 5, 6])], set(), {})
    texts = [(s.stage, s.kind, s.text) for s in g["train"]]
    assert (0, "row", "10 - -") in texts
    assert (0, "total", str(10 + 10 // 5)) in texts
    assert len(texts) == 6


def test_override_rescues_a_flagged_stage_only():
    ovr = {("A", "001.png", 2): [40, 50, 60]}
    g = build_samples([item("A", "flagged", V)], set(), ovr)
    assert rows_of(g, "train") == [(0, 1, "40 50 60", "override")]


def test_override_replaces_gold_label():
    ovr = {("A", "001.png", 1): [11, 22, 33]}
    g = build_samples([item("A", "verified", V)], set(), ovr)
    assert rows_of(g, "gold")[0] == (0, 0, "11 22 33", "override")


def test_unreadable_screenshot_and_empty_stage_skipped():
    g = build_samples([item("A", "ok", V, ok=False), item("A", "ok", [0, 0, 0] + V[3:])], set(), {})
    assert {(s.item, s.stage) for s in g["train"]} == {(1, 1), (1, 2)}
