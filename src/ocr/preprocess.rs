//! Crop arithmetic shared by the OCR models (`ocr::model`) and the lineup
//! check (`automation::lineup`). The truncating `f32` math here is part of the
//! model's preprocessing contract with the Python training code
//! (`ml/ocr_model/src/ocrmodel/geometry.py`); do not change it without
//! regenerating the model parity fixture.

use std::borrow::Cow;

use anyhow::{bail, Result};
use image::imageops::FilterType;
use image::{ImageBuffer, Rgba};

use crate::automation::config::RelativeRect;
use crate::capture::hdr::encode_srgb;

/// Crops a sub-region from an image using relative coordinates.
///
/// Converts the relative rect (0.0–1.0) to absolute pixel coordinates,
/// clamps to image bounds, and returns the cropped sub-image.
pub fn crop_region(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    region: &RelativeRect,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let (w, h) = img.dimensions();

    let x0 = ((region.x * w as f32) as u32).min(w);
    let y0 = ((region.y * h as f32) as u32).min(h);
    let rw = ((region.width * w as f32) as u32).min(w - x0);
    let rh = ((region.height * h as f32) as u32).min(h - y0);

    image::imageops::crop_imm(img, x0, y0, rw, rh).to_image()
}

/// Capture sizes the OCR models were trained on; read as they are, never resampled.
const NATIVE_SIZES: [(u32, u32); 2] = [(720, 1280), (721, 1281)];
/// Size every other capture is rescaled to before cropping.
const REFERENCE_SIZE: (u32, u32) = NATIVE_SIZES[0];
/// Largest accepted difference from the reference aspect ratio (relative):
/// room for each side being rounded to whole pixels at the smallest window. At
/// the limit the crops still fit: of 378 stages padded by 6 px, up to 20 were
/// flagged and none silently wrong.
const MAX_ASPECT_ERROR: f32 = 0.005;
/// Narrowest capture that is read. Below it the models start to return wrong
/// scores that pass the total check (`ocr::model`'s `ocr_window_size_sweep`).
const MIN_WIDTH: u32 = 450;
/// Resampling filter of the rescale. The sweep's choice: at 541 px wide the
/// softer `Triangle` leaves about a third of the stages unreadable.
const RESCALE_FILTER: FilterType = FilterType::Lanczos3;

/// The screenshot at a size the OCR models read: unchanged at the two trained
/// sizes, otherwise rescaled to 720x1280.
///
/// Errors when the capture is too small to read reliably, or not the game's
/// portrait shape: stretching it would put the crop regions in the wrong places.
pub fn to_reference_size(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
) -> Result<Cow<'_, ImageBuffer<Rgba<u8>, Vec<u8>>>> {
    let (w, h) = img.dimensions();
    if NATIVE_SIZES.contains(&(w, h)) {
        return Ok(Cow::Borrowed(img));
    }
    let (rw, rh) = REFERENCE_SIZE;
    let aspect = (w as f32 * rh as f32) / (h as f32 * rw as f32);
    if !((aspect - 1.0).abs() <= MAX_ASPECT_ERROR) {
        bail!("capture {w}x{h} does not have the game window's 9:16 shape");
    }
    if w < MIN_WIDTH {
        bail!("capture {w}x{h} is too small to read (at least {MIN_WIDTH} px wide needed)");
    }
    Ok(Cow::Owned(image::imageops::resize(img, rw, rh, RESCALE_FILTER)))
}

/// A copy with the mid-tones about 20 % darker in linear light and white kept
/// white: roughly what Windows' Auto HDR adds, taken away again (#25). The
/// models were trained without Auto HDR and can drop a digit on its brighter
/// background.
pub fn undo_auto_hdr_boost(img: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let table: Vec<u8> = (0..=255u8)
        .map(|v| {
            let v = f32::from(v) / 255.0;
            let light = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            encode_srgb(light / (1.25 - 0.25 * light * light))
        })
        .collect();
    let mut out = img.clone();
    for px in out.pixels_mut() {
        for c in 0..3 {
            px[c] = table[px[c] as usize];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trained_sizes_are_borrowed_and_others_rescaled() {
        for (w, h) in NATIVE_SIZES {
            let img = ImageBuffer::new(w, h);
            assert!(matches!(to_reference_size(&img).unwrap(), Cow::Borrowed(_)), "{w}x{h}");
        }
        for (w, h) in [(541, 961), (720, 1281), (450, 800), (1080, 1920)] {
            let img = ImageBuffer::new(w, h);
            assert_eq!(to_reference_size(&img).unwrap().dimensions(), REFERENCE_SIZE, "{w}x{h}");
        }
    }

    #[test]
    fn other_shapes_and_tiny_windows_are_rejected() {
        for (w, h) in [(720, 1305), (541, 970), (1000, 1280), (1280, 720), (0, 0), (360, 640)] {
            assert!(to_reference_size(&ImageBuffer::new(w, h)).is_err(), "{w}x{h}");
        }
    }

    #[test]
    fn test_crop_region() {
        // 100x200 image
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(100, 200, |x, y| {
            Rgba([x as u8, y as u8, 0, 255])
        });

        let region = RelativeRect { x: 0.1, y: 0.25, width: 0.5, height: 0.1 };
        let cropped = crop_region(&img, &region);

        assert_eq!(cropped.dimensions(), (50, 20));
        // Top-left pixel should be (10, 50) from original
        assert_eq!(cropped.get_pixel(0, 0)[0], 10);
        assert_eq!(cropped.get_pixel(0, 0)[1], 50);
    }

    #[test]
    fn test_crop_region_clamps() {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(100, 100);
        let region = RelativeRect { x: 0.9, y: 0.9, width: 0.5, height: 0.5 };
        let cropped = crop_region(&img, &region);

        // Should clamp to 10x10 (remaining pixels)
        assert_eq!(cropped.dimensions(), (10, 10));
    }
}
