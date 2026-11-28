"""Crop geometry and pixel preprocessing — the contract shared with the Rust app.

Everything here must match `src/ocr/model.rs` bit for bit (checked by the M2
parity test). Keep it pure: no file I/O.
"""
import numpy as np

# Model input sizes. Crops are taken at native size (no resampling) at the two
# observed capture sizes (720x1280, 721x1281):
#   score rows: int(0.022 * h) = 28 rows; width int(1.0 * w) = 720 or 721
#   totals:     int(0.035 * h) = 44 rows; width int(0.4 * w) = 288 at both
# and then cut to a fixed width by dropping columns on the RIGHT (the extra
# 721st column is background). Training and inference both apply exactly this,
# so the network never sees padding (decision D16).
ROW_H, ROW_W = 28, 720
TOT_H, TOT_W = 44, 288
# Native crop widths accepted before the cut. Anything else means an unexpected
# capture size and is rejected rather than silently trimmed.
NATIVE_WIDTHS = {"row": (720, 721), "total": (288,)}


def crop_box(rect: dict, w: int, h: int) -> tuple[int, int, int, int]:
    """(x0, y0, width, height) in pixels, replicating `preprocess.rs::crop_region`.

    Rust computes `(region.x * w as f32) as u32` — an f32 product truncated
    toward zero, saturating at 0 for negative values — then clamps to the
    image. float32 plus max(0, ...) reproduces it. Non-finite values (which
    Rust would saturate) are rejected as configuration errors instead.
    """
    f = np.float32

    def u32(v: float, scale: int) -> int:
        prod = f(v) * f(scale)
        if not np.isfinite(prod):
            raise ValueError(f"non-finite crop coordinate {v!r}")
        return max(0, int(prod))

    x0 = min(u32(rect["x"], w), w)
    y0 = min(u32(rect["y"], h), h)
    rw = min(u32(rect["width"], w), w - x0)
    rh = min(u32(rect["height"], h), h - y0)
    return x0, y0, rw, rh


def to_gray(rgb: np.ndarray) -> np.ndarray:
    """uint8 HxWx3 (or x4) -> uint8 HxW via L = (299R + 587G + 114B + 500) // 1000."""
    c = rgb[..., :3].astype(np.uint32)
    return ((299 * c[..., 0] + 587 * c[..., 1] + 114 * c[..., 2] + 500) // 1000).astype(np.uint8)


def fit_width(gray: np.ndarray, width: int) -> np.ndarray:
    """Cut a crop to exactly `width` columns by dropping columns on the right.

    Raises ValueError for a crop narrower than `width`: padding would show the
    network pixels it never sees at inference, so it is never done.
    """
    if gray.shape[1] < width:
        raise ValueError(f"crop width {gray.shape[1]} is narrower than the model width {width}")
    return gray[:, :width]


def crop_gray(rgb: np.ndarray, rect: dict) -> np.ndarray:
    """Crop `rect` (fractions of the image) out of an HxWx3 array and grayscale it."""
    h, w = rgb.shape[:2]
    x0, y0, rw, rh = crop_box(rect, w, h)
    return to_gray(rgb[y0:y0 + rh, x0:x0 + rw])


def model_input(rgb: np.ndarray, rect: dict, kind: str) -> np.ndarray:
    """The exact uint8 HxW array the network for `kind` ("row" | "total") reads."""
    g = crop_gray(rgb, rect)
    height, width = (ROW_H, ROW_W) if kind == "row" else (TOT_H, TOT_W)
    if g.shape[0] != height or g.shape[1] not in NATIVE_WIDTHS[kind]:
        raise ValueError(f"{kind} crop {g.shape[1]}x{g.shape[0]} is not a supported native size "
                         f"(image {rgb.shape[1]}x{rgb.shape[0]})")
    return fit_width(g, width)
