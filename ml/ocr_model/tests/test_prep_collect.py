from ocrmodel.prep import collect, unique_rows

HEADER = "iteration,timestamp,screenshot,s1c1,s1c2,s1c3,s2c1,s2c2,s2c3,s3c1,s3c2,s3c3,recovery\n"


def make_session(root, rows, shots):
    s = root / "20260101_000000"
    (s / "screenshots").mkdir(parents=True)
    for name in shots:
        (s / "screenshots" / name).write_bytes(b"png")
    (s / "results.csv").write_text(HEADER + "".join(rows), encoding="utf-8")


def test_duplicate_counted_even_when_the_other_row_was_discarded(tmp_path):
    make_session(tmp_path, [
        "1,t,C:\\x\\a.png,1,2,3,4,5,6,7,8,9,verified\n",
        "2,t,C:\\x\\a.png,x,2,3,4,5,6,7,8,9,ok\n",      # unparseable -> discarded, but still names a.png
        "3,t,C:\\x\\b.png,1,2,3,4,5,6,7,8,9,ok\n",      # control: unique, must survive
    ], ["a.png", "b.png"])
    kept, dropped = unique_rows(*collect(tmp_path))
    assert [k["screenshot"] for k in kept] == ["b.png"]
    assert dropped == 1
