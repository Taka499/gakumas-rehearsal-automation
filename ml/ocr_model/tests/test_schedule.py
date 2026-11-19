import pytest

from ocrmodel.train import lr_factor


def test_warmup_is_short_and_linear():
    assert lr_factor(0, 10_000) == pytest.approx(1 / 300)
    assert lr_factor(149, 10_000) == pytest.approx(0.5)
    assert lr_factor(299, 10_000) == pytest.approx(1.0)


def test_cosine_decay_after_warmup():
    assert lr_factor(300, 10_000) == pytest.approx(1.0)
    mid = 300 + (10_000 - 300) // 2
    assert lr_factor(mid, 10_000) == pytest.approx(0.5, abs=1e-3)
    assert lr_factor(10_000, 10_000) == pytest.approx(0.0, abs=1e-9)
    assert lr_factor(20_000, 10_000) == pytest.approx(0.0, abs=1e-9)  # clamps past the end
