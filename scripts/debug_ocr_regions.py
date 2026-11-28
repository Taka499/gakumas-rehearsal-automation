# /// script
# requires-python = ">=3.12"
# dependencies = ["pillow"]
# ///
"""Debug tool for visualizing OCR crop regions on gakumas screenshots.

Generates an overlay showing where each stage's score-row and stage-total
regions are cropped, the raw crops, and the exact grayscale input the OCR
models see (docs/EXECPLAN_CUSTOM_OCR_MODEL.md; contract in
ml/ocr_model/src/ocrmodel/geometry.py and src/ocr/model.rs): integer luma
L = (299R + 587G + 114B + 500) // 1000, native height, width cut on the right
to 720 px (rows) / 288 px (totals). It also reports when a crop's native size
is one the models reject (they never resample or pad).

Usage:
    uv run scripts/debug_ocr_regions.py <screenshot_path> [--config <config.json>]
"""

import argparse
import json
import shutil
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

# Colors for each stage overlay (RGBA with semi-transparency)
STAGE_COLORS = [
    (255, 0, 0, 80),    # Red
    (0, 255, 0, 80),    # Green
    (0, 0, 255, 80),    # Blue
]
STAGE_BORDER_COLORS = [
    (255, 0, 0, 255),
    (0, 255, 0, 255),
    (0, 0, 255, 255),
]


def load_config(config_path: Path) -> dict:
    with open(config_path) as f:
        return json.load(f)


def resolve_config(config_arg: str | None, screenshot_path: Path) -> Path:
    """Find config.json: explicit arg > project root > exe dir."""
    if config_arg:
        p = Path(config_arg)
        if p.exists():
            return p
        raise FileNotFoundError(f"Config not found: {p}")

    # Try project root (where this script lives)
    project_root = Path(__file__).resolve().parent.parent
    candidate = project_root / "config.json"
    if candidate.exists():
        return candidate

    # Try next to screenshot
    candidate = screenshot_path.parent / "config.json"
    if candidate.exists():
        return candidate

    raise FileNotFoundError("No config.json found. Use --config to specify path.")


def f32(x: float) -> float:
    """Round to IEEE single precision, as Rust's f32 does."""
    return struct.unpack("f", struct.pack("f", x))[0]


def scaled(rel: float, size: int) -> int:
    """`(rel as f32 * size as f32) as u32`: f32 product, truncated, negatives saturate to 0.

    The exact double product of an f32 and a small integer rounds to the same
    f32 as Rust's f32 multiply, so f32(f32(rel) * size) reproduces it.
    """
    return max(0, int(f32(f32(rel) * size)))


def region_to_pixels(region: dict, img_w: int, img_h: int) -> tuple[int, int, int, int]:
    """Convert relative region to absolute pixel coords (x0, y0, x1, y1).

    Replicates Rust `src/ocr/preprocess.rs::crop_region` exactly (f32 math):
        x0 = (region.x * w) as u32, clamped to w
        y0 = (region.y * h) as u32, clamped to h
        rw = (region.width * w) as u32, clamped to w - x0
        rh = (region.height * h) as u32, clamped to h - y0
    """
    x0 = min(scaled(region["x"], img_w), img_w)
    y0 = min(scaled(region["y"], img_h), img_h)
    rw = min(scaled(region["width"], img_w), img_w - x0)
    rh = min(scaled(region["height"], img_h), img_h - y0)
    return (x0, y0, x0 + rw, y0 + rh)


# Model input geometry (must match src/ocr/model.rs CropKind).
MODEL_SIZE = {"row": (720, 28), "total": (288, 44)}   # (width, height) fed to the model
NATIVE_WIDTHS = {"row": (720, 721), "total": (288,)}   # crop widths the models accept


def model_input(img: Image.Image, kind: str) -> tuple[Image.Image, str]:
    """Grayscale model input for a crop, plus a note when the size is unsupported."""
    rgb = img.convert("RGB")
    w, h = rgb.size
    want_w, want_h = MODEL_SIZE[kind]
    note = ""
    if h != want_h or w not in NATIVE_WIDTHS[kind]:
        note = f"UNSUPPORTED native size {w}x{h} (model expects height {want_h}, width in {NATIVE_WIDTHS[kind]})"
    gray = Image.new("L", (w, h))
    src, dst = rgb.load(), gray.load()
    for y in range(h):
        for x in range(w):
            r, g, b = src[x, y]
            dst[x, y] = (299 * r + 587 * g + 114 * b + 500) // 1000
    return gray.crop((0, 0, min(w, want_w), h)), note


def try_load_font(size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    """Try to load a TrueType font, fall back to default."""
    for name in ["arial.ttf", "Arial.ttf", "DejaVuSans.ttf", "segoeui.ttf"]:
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default()


def create_overlay(img: Image.Image, regions: list[tuple[str, dict]]) -> Image.Image:
    """Create full screenshot with semi-transparent colored rectangles and labels."""
    overlay = img.copy().convert("RGBA")
    img_w, img_h = overlay.size

    # Create transparent layer for filled rectangles
    fill_layer = Image.new("RGBA", (img_w, img_h), (0, 0, 0, 0))
    fill_draw = ImageDraw.Draw(fill_layer)

    font = try_load_font(20)
    small_font = try_load_font(14)

    for i, (label, region) in enumerate(regions):
        x0, y0, x1, y1 = region_to_pixels(region, img_w, img_h)
        color = STAGE_COLORS[i % len(STAGE_COLORS)]
        border = STAGE_BORDER_COLORS[i % len(STAGE_BORDER_COLORS)]

        # Semi-transparent fill
        fill_draw.rectangle([x0, y0, x1, y1], fill=color)

        # Border on fill layer too
        fill_draw.rectangle([x0, y0, x1, y1], outline=border[:3] + (255,), width=2)

        # Label
        coords = f"({x0}, {y0}) → ({x1}, {y1})  [{x1 - x0}x{y1 - y0}]"
        label_y = y0 - 24 if y0 > 30 else y1 + 4
        fill_draw.text((x0 + 4, label_y), label, fill=border[:3] + (255,), font=font)
        fill_draw.text((x0 + 4, label_y + 22), coords, fill=(255, 255, 255, 220), font=small_font)

    return Image.alpha_composite(overlay, fill_layer)


def main():
    parser = argparse.ArgumentParser(description="Debug OCR crop regions on gakumas screenshots")
    parser.add_argument("screenshot", type=Path, help="Path to screenshot PNG")
    parser.add_argument("--config", type=str, default=None, help="Path to config.json")
    args = parser.parse_args()

    screenshot_path = args.screenshot.resolve()
    if not screenshot_path.exists():
        print(f"Error: Screenshot not found: {screenshot_path}", file=sys.stderr)
        sys.exit(1)

    # Load config
    config_path = resolve_config(args.config, screenshot_path)
    config = load_config(config_path)
    print(f"Config: {config_path}")

    score_regions = config.get("score_regions", [])
    if not score_regions:
        print("Error: No score_regions in config", file=sys.stderr)
        sys.exit(1)

    total_regions = config.get("total_regions", [])

    # Load screenshot
    img = Image.open(screenshot_path)
    img_w, img_h = img.size
    print(f"Screenshot: {img_w}x{img_h}")

    # Create output directory at project root
    project_root = Path(__file__).resolve().parent.parent
    debug_dir = project_root / "debug"
    debug_dir.mkdir(exist_ok=True)
    print(f"Output: {debug_dir}")
    print()

    # Copy original screenshot for side-by-side comparison
    original_copy = debug_dir / "original.png"
    shutil.copy2(screenshot_path, original_copy)
    print(f"Saved: {original_copy}")

    # Generate overlay
    labelled = [(f"Stage {i + 1} row", r) for i, r in enumerate(score_regions)]
    labelled += [(f"Stage {i + 1} total", r) for i, r in enumerate(total_regions)]
    overlay = create_overlay(img, labelled)
    overlay_path = debug_dir / "regions_overlay.png"
    overlay.save(overlay_path)
    print(f"Saved: {overlay_path}")

    # Per-stage crops and the model inputs, for score rows and stage totals
    img_rgba = img.convert("RGBA")
    written = 2
    for kind, regions in (("row", score_regions), ("total", total_regions)):
        for i, region in enumerate(regions):
            stage_num = i + 1
            x0, y0, x1, y1 = region_to_pixels(region, img_w, img_h)
            print(f"\nStage {stage_num} {kind}: ({x0}, {y0}) -> ({x1}, {y1})  crop={x1 - x0}x{y1 - y0}")
            cropped = img_rgba.crop((x0, y0, x1, y1))
            crop_path = debug_dir / f"stage{stage_num}_{kind}_crop.png"
            cropped.save(crop_path)
            print(f"  Saved: {crop_path}")
            model_img, note = model_input(cropped, kind)
            model_path = debug_dir / f"stage{stage_num}_{kind}_model.png"
            model_img.save(model_path)
            print(f"  Saved: {model_path}" + (f"  ** {note}" if note else ""))
            written += 2

    print(f"\nDone. {written} images written to {debug_dir}")

if __name__ == "__main__":
    main()
