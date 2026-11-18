"""Crop geometry and pixel preprocessing — the contract shared with the Rust app.

Everything here must match `src/ocr/model.rs` bit for bit (checked by the M2
parity test). Keep it pure: no file I/O.
"""
import numpy as np

# Native crop sizes at the two observed capture sizes (720x1280, 721x1281).
# Score rows: int(0.022 * h) = 28 rows; width int(1.0 * w) = 720 or 721.
# Totals:     int(0.035 * h) = 44 rows; width int(0.4 * w) = 288 at both.
ROW_H, ROW_W = 28, 721
TOT_H, TOT_W = 44, 288


def crop_box(rect: dict, w: int, h: int) -> tuple[int, int, int, int]:
    """(x0, y0, width, height) in pixels, replicating `preprocess.rs::crop_region`.

    Rust computes `(region.x * w as f32) as u32` — an f32 product truncated
    toward zero — then clamps to the image. float32 here reproduces it.
    """
    f = np.float32
    x0 = min(int(f(rect["x"]) * f(w)), w)
    y0 = min(int(f(rect["y"]) * f(h)), h)
    rw = min(int(f(rect["width"]) * f(w)), w - x0)
    rh = min(int(f(rect["height"]) * f(h)), h - y0)
    return x0, y0, rw, rh


def to_gray(rgb: np.ndarray) -> np.ndarray:
    """uint8 HxWx3 (or x4) -> uint8 HxW via L = (299R + 587G + 114B + 500) // 1000."""
    c = rgb[..., :3].astype(np.uint32)
    return ((299 * c[..., 0] + 587 * c[..., 1] + 114 * c[..., 2] + 500) // 1000).astype(np.uint8)


def pad_width(gray: np.ndarray, width: int) -> np.ndarray:
    """Right-pad to `width` by repeating the last column (storage only; inference never pads)."""
    h, w = gray.shape
    if w > width:
        raise ValueError(f"crop width {w} exceeds storage width {width}")
    if w == width:
        return gray
    return np.concatenate([gray, np.repeat(gray[:, -1:], width - w, axis=1)], axis=1)


def crop_gray(rgb: np.ndarray, rect: dict) -> np.ndarray:
    """Crop `rect` (fractions of the image) out of an HxWx3 array and grayscale it."""
    h, w = rgb.shape[:2]
    x0, y0, rw, rh = crop_box(rect, w, h)
    return to_gray(rgb[y0:y0 + rh, x0:x0 + rw])
