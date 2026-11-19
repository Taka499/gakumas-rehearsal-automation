import pytest

from ocrmodel.labels import (ALPHABET, apply_overrides, encode, parse_overrides, parse_row_text,
                             parse_values, row_text, total_value)


def test_row_text_renders_zero_as_dash():
    assert row_text([323424, 0, 0]) == "323424 - -"
    assert row_text([50139, 50796, 78889]) == "50139 50796 78889"


def test_total_value_matches_on_screen_checksum():
    # sample_rehearsal_result_page.png stage 1: 50,139 50,796 78,889 -> 195,601 Pt
    assert total_value([50139, 50796, 78889]) == 195601
    # stage 2: 64,937 148,808 128,450 -> 371,956 Pt
    assert total_value([64937, 148808, 128450]) == 371956


def test_parse_values_rejects_non_integers():
    assert parse_values(["1"] * 9) == [1] * 9
    assert parse_values(["1"] * 8) is None
    assert parse_values(["1"] * 8 + ["x"]) is None
    assert parse_values(["1"] * 8 + [""]) is None


def test_encode_is_one_based_with_blank_zero():
    assert encode("0 -") == [1, ALPHABET.index(" ") + 1, ALPHABET.index("-") + 1]
    assert min(encode("0123456789 -")) == 1


@pytest.mark.parametrize("text,expected", [
    ("1 22 333", [1, 22, 333]),
    ("323424 - -", [323424, 0, 0]),
    ("7637042812 219466", None),        # merged tokens: only two
    ("1 2 3 4", None),
    ("1  2 3", None),                   # empty token
])
def test_parse_row_text(text, expected):
    assert parse_row_text(text) == expected


OVR = "session,screenshot,stage,c1,c2,c3\n20260628_071057,286_20260628_130903.png,1,505525,408101,520252\n"


def test_parse_and_apply_overrides():
    o = parse_overrides(OVR)
    vals = [505524, 408102, 520252] + [1, 2, 3] + [4, 5, 6]
    out, hit = apply_overrides("20260628_071057", "286_20260628_130903.png", vals, o)
    assert out[:3] == [505525, 408101, 520252] and out[3:] == vals[3:]
    assert hit == [True, False, False]
    same, nohit = apply_overrides("other", "286_20260628_130903.png", vals, o)
    assert same == vals and nohit == [False] * 3


def test_parse_overrides_rejects_bad_stage():
    with pytest.raises(ValueError):
        parse_overrides("session,screenshot,stage,c1,c2,c3\ns,f.png,0,1,2,3\n")


@pytest.mark.parametrize("line", [
    "s,f.png,1,-5,2,3",          # negative score
    "s,f.png,1,1.5,2,3",         # not an integer
    "s,f.png,x,1,2,3",           # stage not a number
])
def test_parse_overrides_rejects_bad_values(line):
    with pytest.raises(ValueError):
        parse_overrides("session,screenshot,stage,c1,c2,c3\n" + line + "\n")


def test_parse_overrides_rejects_duplicate_keys():
    with pytest.raises(ValueError):
        parse_overrides("session,screenshot,stage,c1,c2,c3\ns,f.png,1,1,2,3\ns,f.png,1,4,5,6\n")


@pytest.mark.parametrize("text", [
    "session,screenshot,stage,c1,c1,c2,c3\ns,f.png,1,1,2,3,4\n",   # duplicated column (Codex review)
    "session,screenshot,stage,c1,c2\ns,f.png,1,1,2\n",             # missing column
    "session,screenshot,stage,c1,c2,c3\ns,f.png,1,1,2,3,99\n",     # surplus field on a row
    "session,screenshot,stage,c1,c2,c3\ns,f.png,1,1,2\n",          # short row
])
def test_parse_overrides_rejects_malformed_table(text):
    with pytest.raises(ValueError):
        parse_overrides(text)


def test_parse_overrides_accepts_header_only_file():
    assert parse_overrides("session,screenshot,stage,c1,c2,c3\n") == {}
