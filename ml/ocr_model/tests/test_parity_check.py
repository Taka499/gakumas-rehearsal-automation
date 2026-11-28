import numpy as np
import pytest

from ocrmodel.train import check_parity


def logits(t, value=0.0):
    return np.full((1, 13, t), value, np.float32)


def test_matching_output_passes():
    check_parity(logits(180), logits(180) + 1e-5, 720)


@pytest.mark.parametrize("ref,got,width", [
    (logits(180), logits(180) + 0.01, 720),         # beyond tolerance
    (logits(180), logits(179), 720),                # shape mismatch
    (logits(180), logits(180), 724),                # wrong time steps for this width
    (logits(180), logits(180, np.nan), 720),        # NaN must not slip through a max()
])
def test_bad_output_raises(ref, got, width):
    with pytest.raises(RuntimeError):
        check_parity(ref, got, width)
