import numpy as np
import pytest

from ocrmodel.geometry import ROW_H, TOT_H, TOT_W, crop_box, pad_width, to_gray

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


def test_pad_width_repeats_last_column():
    g = np.array([[1, 2], [3, 4]], dtype=np.uint8)
    assert pad_width(g, 4).tolist() == [[1, 2, 2, 2], [3, 4, 4, 4]]
    assert pad_width(g, 2) is g


def test_pad_width_rejects_wider_crop():
    with pytest.raises(ValueError):
        pad_width(np.zeros((2, 5), np.uint8), 4)
