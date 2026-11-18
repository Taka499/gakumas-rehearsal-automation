import numpy as np

from ocrmodel.ctc import greedy_decode
from ocrmodel.labels import ALPHABET, NUM_CLASSES


def logits_for(path: list[int]) -> np.ndarray:
    """One-hot-ish logits whose argmax per step follows `path` (class ids, 0 = blank)."""
    z = np.zeros((NUM_CLASSES, len(path)), np.float32)
    for t, k in enumerate(path):
        z[k, t] = 10.0
    return z


def cls(ch: str) -> int:
    return ALPHABET.index(ch) + 1


def test_merges_repeats_and_drops_blanks():
    path = [0, cls("1"), cls("1"), 0, cls("1"), cls(" "), cls("-"), cls("-"), 0]
    text, conf = greedy_decode(logits_for(path))
    assert text == "11 -"
    assert conf > 0.99


def test_empty_sequence():
    assert greedy_decode(logits_for([0, 0, 0])) == ("", 0.0)


def test_confidence_is_minimum_over_emitted_chars():
    z = logits_for([cls("5"), 0, cls("7")])
    z[cls("7"), 2] = 1.0           # weak "7": softmax mass spread over many classes
    _, conf = greedy_decode(z)
    assert conf < 0.5
