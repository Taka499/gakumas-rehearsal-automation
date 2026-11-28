import numpy as np
import pytest

from ocrmodel.geometry import ROW_H, ROW_W, TOT_H, TOT_W, crop_box, fit_width, model_input, to_gray

SCORE1 = {"x": 0.0, "y": 0.179, "width": 1.0, "height": 0.022}
TOTAL1 = {"x": 0.29, "y": 0.137, "width": 0.4, "height": 0.035}


@pytest.mark.parametrize("w,h,expected", [
    (720, 1280, (0, 229, 720, ROW_H)),   # 0.179*1280 = 229.12 ; 0.022*1280 = 28.16
    (721, 1281, (0, 229, 721, ROW_H)),
])
def test_score_row_box_at_both_capture_sizes(w, h, expected):
    assert crop_box(SCORE1, w, h) == expected


@pytest.mark.parametrize("w,h,expected", [
    (720, 1280, (208, 175, TOT_W, TOT_H)),  # 0.29*720 = 208.8 truncates to 208
    (721, 1281, (209, 175, TOT_W, TOT_H)),
])
def test_total_box_truncates_like_rust(w, h, expected):
    assert crop_box(TOTAL1, w, h) == expected


def test_crop_box_clamps_to_image():
    assert crop_box({"x": 0.9, "y": 0.9, "width": 0.5, "height": 0.5}, 100, 100) == (90, 90, 10, 10)


def test_crop_box_uses_f32_product():
    # 0.175 * 720 is exactly 126.0 in f32 (Rust's arithmetic) but 125.99999999999999
    # in f64, which would truncate to 125. The crop must follow Rust.
    assert crop_box({"x": 0.175, "y": 0.0, "width": 0.0, "height": 0.0}, 720, 10)[0] == 126


def test_to_gray_formula_and_rounding():
    px = np.array([[[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255], [1, 1, 1], [10, 20, 30]]],
                  dtype=np.uint8)
    # (299*R + 587*G + 114*B + 500) // 1000
    assert to_gray(px).tolist() == [[76, 150, 29, 255, 1, 18]]


def test_to_gray_ignores_alpha():
    rgba = np.array([[[10, 20, 30, 0]]], dtype=np.uint8)
    assert to_gray(rgba).tolist() == [[18]]


def test_fit_width_drops_right_columns_never_pads():
    g = np.array([[1, 2, 3], [4, 5, 6]], dtype=np.uint8)
    assert fit_width(g, 2).tolist() == [[1, 2], [4, 5]]
    assert fit_width(g, 3).tolist() == g.tolist()
    with pytest.raises(ValueError):
        fit_width(g, 4)


def test_crop_box_saturates_negative_like_rust_cast():
    assert crop_box({"x": -0.1, "y": -0.5, "width": 0.5, "height": 0.5}, 100, 100) == (0, 0, 50, 50)


@pytest.mark.parametrize("w,h", [(720, 1280), (721, 1281)])
def test_model_input_shapes_identical_at_both_capture_sizes(w, h):
    rgb = np.zeros((h, w, 3), np.uint8)
    rgb[:, -1] = 255  # the 721st column must not survive
    row = model_input(rgb, SCORE1, "row")
    assert row.shape == (ROW_H, ROW_W)
    assert row[:, -1].max() == (255 if w == 720 else 0)
    assert model_input(rgb, TOTAL1, "total").shape == (TOT_H, TOT_W)


def test_model_input_rejects_unexpected_height():
    with pytest.raises(ValueError):
        model_input(np.zeros((1000, 720, 3), np.uint8), SCORE1, "row")


def test_model_input_rejects_unsupported_native_width():
    # Codex review: a 1000-px-wide capture must not be silently trimmed to 720.
    with pytest.raises(ValueError):
        model_input(np.zeros((1280, 1000, 3), np.uint8), SCORE1, "row")


def test_crop_box_rejects_non_finite_coordinates():
    with pytest.raises(ValueError):
        crop_box({"x": float("nan"), "y": 0.0, "width": 0.5, "height": 0.5}, 100, 100)
