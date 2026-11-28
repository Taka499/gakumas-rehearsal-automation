from ocrmodel.replay import compare, select, summarize, to_adjudicate

V = [10, 20, 30, 40, 50, 60, 70, 80, 90]


def item(rec, vals=V, session="S", group="hold"):
    return {"session": session, "screenshot": "001.png", "recovery": rec, "values": list(vals), "group": group}


def model(vals=V, flags=("ok", "ok", "ok")):
    return {"stages": [{"scores": vals[3 * s:3 * s + 3], "total": None, "flag": flags[s],
                        "row_text": "", "row_conf": 0.9} for s in range(3)]}


def test_select_gold_anywhere_hold_only_in_holdout():
    items = [item("ok", session="H"), item("flagged", session="H"), item("ok", session="T"),
             item("verified", session="T"), item("manual", session="H")]
    groups = [(it["session"], it["recovery"], it["group"]) for it in select(items, {"H"})]
    assert groups == [("H", "ok", "hold"), ("H", "flagged", "hold"), ("T", "verified", "gold"), ("H", "manual", "gold")]


def test_clean_agreement():
    r = compare(item("ok"), model(), {})
    assert (r["tess_flagged"], r["tess_silent_wrong"], r["model_flagged"], r["model_silent_wrong"],
            r["model_unverified"]) == (False, False, False, False, False)
    assert to_adjudicate(item("ok"), r) == []


def test_model_silently_wrong_on_known_truth():
    bad = V[:3] + [41, 50, 60] + V[6:]
    r = compare(item("repaired"), model(bad), {})
    assert r["model_silent_wrong"] and not r["model_flagged"]
    adj = to_adjudicate(item("repaired"), r)
    assert [(a["stage"], a["label"], a["pred"]) for a in adj] == [(2, "40 50 60", "41 50 60")]


def test_flagged_model_stage_is_never_silent():
    bad = V[:3] + [41, 50, 60] + V[6:]
    r = compare(item("ok"), model(bad, ("ok", "flagged", "ok")), {})
    assert r["model_flagged"] and not r["model_silent_wrong"]
    assert len(to_adjudicate(item("ok"), r)) == 1  # still listed: the truth may be what's wrong


def test_override_marks_tesseract_silent_wrong_and_becomes_truth():
    ov = {("S", "001.png", 1): [11, 20, 30]}
    r = compare(item("ok"), model([11, 20, 30] + V[3:]), ov)
    assert r["tess_silent_wrong"] and not r["model_silent_wrong"]


def test_unknown_truth_is_unverified_until_overridden():
    it = item("flagged")
    r = compare(it, model(), {})
    assert r["tess_flagged"] and r["model_unverified"] and not r["model_silent_wrong"]
    adj = to_adjudicate(it, r)
    assert len(adj) == 3 and all(a["label"] == a["pred"] for a in adj)
    ov = {("S", "001.png", s): V[3 * s - 3:3 * s] for s in (1, 2, 3)}
    r2 = compare(it, model(), ov)
    assert not r2["model_unverified"] and to_adjudicate(it, r2) == []


def test_gold_counts_as_tesseract_flagged():
    assert compare(item("manual", group="gold"), model(), {})["tess_flagged"]


def test_model_error_counts_as_flagged():
    r = compare(item("ok"), {"error": "bad png"}, {})
    assert r["model_flagged"] and not r["model_silent_wrong"]


def test_gate():
    good = compare(item("flagged"), model(V, ("ok", "flagged", "ok")), {})
    s = summarize([good, compare(item("ok"), model(), {})])
    assert s["gate"]["pass"] and s["all"]["model_flagged_rows"] == 1 == s["all"]["tesseract_flagged_rows"]
    worse = compare(item("ok"), model(V, ("flagged", "ok", "ok")), {})
    assert not summarize([good, worse])["gate"]["flagged_ok"]
    silent = compare(item("ok"), model([1] + V[1:]), {})
    assert not summarize([silent])["gate"]["silent_wrong_ok"]
