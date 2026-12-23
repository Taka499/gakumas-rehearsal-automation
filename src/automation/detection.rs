//! Loading state detection via histogram comparison and brightness analysis.
//!
//! This module provides functions to detect when the game finishes loading
//! by monitoring screen regions using:
//! - Histogram comparison: Detect when Skip button appears (matches reference image)
//! - Brightness analysis: Detect when Skip button becomes enabled (not dimmed)
//!
//! The histogram comparison is resolution-independent: captured regions are resized
//! to match the reference image dimensions before comparison.

use anyhow::{anyhow, Result};
use image::{ImageBuffer, Rgba};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

use crate::automation::config::{AutomationConfig, RelativeRect};
use crate::automation::input::click_at_relative;
use crate::capture::region::capture_region;
use crate::capture::screenshot::captured_on_hdr_display;

/// Which blocking wait expired (see `WaitTimeout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    /// `wait_for_start_page`: the rehearsal start page (開始する) never showed.
    StartPage,
    /// `wait_for_loading`: the Skip button never appeared / never enabled.
    Loading,
    /// `wait_for_result`: the result page (終了) never showed.
    Result,
}

/// A wait ran past its configured limit. Returned (inside `anyhow::Error`) by
/// the three wait functions so the state machine can tell a timeout apart
/// from any other failure and render it as a pointed Japanese message
/// (`timeout_message_ja`). `Display` keeps the English text for `session.log`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitTimeout {
    pub kind: WaitKind,
    /// The limit that tripped, in milliseconds (`loading_timeout_ms` for
    /// `StartPage` and `Loading`, `result_timeout_ms` for `Result`).
    pub limit_ms: u64,
}

impl std::fmt::Display for WaitTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.kind {
            WaitKind::StartPage => "rehearsal page",
            WaitKind::Loading => "Skip button",
            WaitKind::Result => "result page",
        };
        write!(f, "Timeout waiting for {} after {}ms", what, self.limit_ms)
    }
}

impl std::error::Error for WaitTimeout {}

/// Renders a millisecond limit for humans: whole seconds as `30秒`, otherwise
/// one decimal (`1.5秒`).
pub fn format_seconds_ja(ms: u64) -> String {
    if ms % 1000 == 0 {
        format!("{}秒", ms / 1000)
    } else {
        format!("{:.1}秒", ms as f64 / 1000.0)
    }
}

/// The user-facing status text for an expired wait: names the wait that
/// tripped, the limit, and the 設定-tab field that raises it.
pub fn timeout_message_ja(t: &WaitTimeout) -> String {
    let secs = format_seconds_ja(t.limit_ms);
    match t.kind {
        WaitKind::Loading => format!(
            "スキップボタン待ちがタイムアウトしました（{}）。設定タブの「読み込み待ちタイムアウト」で延ばせます",
            secs
        ),
        WaitKind::StartPage => format!(
            "開始画面待ちがタイムアウトしました（{}）。設定タブの「読み込み待ちタイムアウト」で延ばせます",
            secs
        ),
        WaitKind::Result => format!(
            "結果画面待ちがタイムアウトしました（{}）。設定タブの「結果画面待ちタイムアウト」で延ばせます",
            secs
        ),
    }
}

/// Calculates the average brightness (luminance) of an image.
///
/// Uses the ITU-R BT.601 luma formula: Y = 0.299*R + 0.587*G + 0.114*B
/// Returns a value from 0.0 (black) to 255.0 (white).
pub fn calculate_brightness(img: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> f32 {
    if img.width() == 0 || img.height() == 0 {
        return 0.0;
    }

    let mut total: f64 = 0.0;
    let pixel_count = (img.width() * img.height()) as f64;

    for pixel in img.pixels() {
        let r = pixel[0] as f64;
        let g = pixel[1] as f64;
        let b = pixel[2] as f64;
        let luminance = 0.299 * r + 0.587 * g + 0.114 * b;
        total += luminance;
    }

    (total / pixel_count) as f32
}

/// Calculates a grayscale histogram for an image.
///
/// Returns an array of 256 bins representing the distribution of pixel intensities.
/// Each bin is normalized to [0.0, 1.0] range.
fn calculate_histogram(img: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> [f32; 256] {
    let mut histogram = [0u32; 256];
    let pixel_count = (img.width() * img.height()) as f32;

    if pixel_count == 0.0 {
        return [0.0; 256];
    }

    for pixel in img.pixels() {
        // Convert to grayscale using luminance formula
        let gray = (0.299 * pixel[0] as f32
            + 0.587 * pixel[1] as f32
            + 0.114 * pixel[2] as f32) as u8;
        histogram[gray as usize] += 1;
    }

    // Normalize to [0.0, 1.0]
    let mut normalized = [0.0f32; 256];
    for i in 0..256 {
        normalized[i] = histogram[i] as f32 / pixel_count;
    }
    normalized
}

/// Calculates histogram similarity using Bhattacharyya coefficient.
///
/// Returns a value from 0.0 (completely different) to 1.0 (identical).
/// This metric is robust to lighting changes and works well for template matching.
fn histogram_similarity(hist1: &[f32; 256], hist2: &[f32; 256]) -> f32 {
    let mut bc = 0.0f32;
    for i in 0..256 {
        bc += (hist1[i] * hist2[i]).sqrt();
    }
    bc
}

/// Reference image data including histogram and dimensions for resolution-independent matching.
pub struct ReferenceImage {
    /// Normalized grayscale histogram (256 bins)
    pub histogram: [f32; 256],
    /// Original image dimensions (width, height)
    pub dimensions: (u32, u32),
    /// Grayscale pixels in row order, for `shape_match`
    luma: Vec<f32>,
}

/// Lowest contrast, relative to the reference, at which a shape match counts.
/// Below it the button is still fading in or dimmed. Auto HDR raises contrast:
/// ready buttons measured 1.01-1.09 under it, the dimmed Skip button 0.48-0.69,
/// and a button faded in to 80 % would be at 0.94.
const MIN_SHAPE_CONTRAST: f32 = 0.95;

/// How well a captured region shows the reference's button (0.0 to 1.0).
///
/// This is the histogram similarity. On an HDR display it is the shape match
/// when that is higher: Windows' Auto HDR brightens the game by a few percent,
/// and a histogram of a mostly flat button then shares almost nothing with the
/// reference (0.17 for the ready Skip button, whose shape matches at 0.99; #25).
fn button_similarity(region: &ImageBuffer<Rgba<u8>, Vec<u8>>, reference: &ReferenceImage, hdr: bool) -> f32 {
    let resized = resize_to_match(region, reference.dimensions.0, reference.dimensions.1);
    let similarity = histogram_similarity(&reference.histogram, &calculate_histogram(&resized));
    if !hdr {
        return similarity;
    }
    let (shape, contrast) = shape_match(&reference.luma, &luma_pixels(&resized));
    if shape >= SHAPE_LOG_MIN {
        crate::log(&format!("HDR button match: histogram {similarity:.3}, shape {shape:.3}, contrast {contrast:.3}"));
    }
    if contrast >= MIN_SHAPE_CONTRAST { similarity.max(shape) } else { similarity }
}

/// Shape matches below this are other pages and are not worth a log line.
const SHAPE_LOG_MIN: f32 = 0.7;

fn luma_pixels(img: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> Vec<f32> {
    img.pixels()
        .map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32)
        .collect()
}

/// Compares two grayscale images of the same size regardless of their overall
/// brightness: the correlation of their pixels (1.0 = same shape), and the
/// contrast of `current` relative to `reference` (the slope of the line fitted
/// through the pixel pairs). A flat image matches nothing.
fn shape_match(reference: &[f32], current: &[f32]) -> (f32, f32) {
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let (mr, mc) = (mean(reference), mean(current));
    let (mut rr, mut cc, mut rc) = (0.0f32, 0.0f32, 0.0f32);
    for (r, c) in reference.iter().zip(current) {
        let (r, c) = (r - mr, c - mc);
        rr += r * r;
        cc += c * c;
        rc += r * c;
    }
    if rr <= 0.0 || cc <= 0.0 {
        return (0.0, 0.0);
    }
    (rc / (rr * cc).sqrt(), rc / rr)
}

/// Information needed to retry a click on the *previous* button during detection polling.
///
/// When a detection function polls for a new page element, it can optionally check
/// whether the previous button is still visible and retry the click if needed.
/// This eliminates the blocking 800ms verification wait after each click.
pub struct ClickRetryInfo<'a> {
    /// Window handle for clicking and capturing
    pub hwnd: HWND,
    /// Relative X position of the button to retry
    pub button_x: f32,
    /// Relative Y position of the button to retry
    pub button_y: f32,
    /// Region to capture for similarity check
    pub button_region: &'a RelativeRect,
    /// Reference image to compare against
    pub ref_img: &'a ReferenceImage,
    /// Similarity threshold above which the button is considered still visible
    pub histogram_threshold: f32,
    /// Maximum number of retry clicks allowed
    pub max_retries: u32,
}

/// Checks if the previous button is still visible and retries the click if needed.
///
/// Returns `true` if a retry click was performed, `false` otherwise.
fn maybe_retry_click(
    info: &ClickRetryInfo<'_>,
    elapsed_since_click: Duration,
    retries_used: &mut u32,
) -> bool {
    // Only check after 2 seconds have passed since the last click
    if elapsed_since_click < Duration::from_secs(2) {
        return false;
    }

    // No retries remaining
    if *retries_used >= info.max_retries {
        return false;
    }

    // Check if previous button is still visible
    match check_button_similarity(info.hwnd, info.button_region, info.ref_img) {
        Ok(similarity) => {
            if similarity >= info.histogram_threshold {
                *retries_used += 1;
                crate::log(&format!(
                    "Previous button still visible (similarity = {:.3}), retry click {}/{}",
                    similarity, *retries_used, info.max_retries
                ));
                if let Err(e) = click_at_relative(info.hwnd, info.button_x, info.button_y) {
                    crate::log(&format!("Warning: Retry click failed: {}", e));
                }
                true
            } else {
                crate::log(&format!(
                    "Previous button gone (similarity = {:.3}), no retry needed",
                    similarity
                ));
                false
            }
        }
        Err(e) => {
            crate::log(&format!(
                "Warning: Could not check previous button: {}", e
            ));
            false
        }
    }
}

/// Loads a reference image from disk and returns its histogram and dimensions.
///
/// The dimensions are stored so captured regions can be resized to match,
/// enabling resolution-independent histogram comparison. The error gives the
/// cause only: the caller names the file, without the user's full path.
pub fn load_reference_histogram(path: &Path) -> Result<ReferenceImage> {
    let img = image::open(path)?.to_rgba8();
    let dimensions = (img.width(), img.height());
    Ok(ReferenceImage {
        histogram: calculate_histogram(&img),
        dimensions,
        luma: luma_pixels(&img),
    })
}

/// Resizes an image to target dimensions for resolution-independent comparison.
fn resize_to_match(img: &ImageBuffer<Rgba<u8>, Vec<u8>>, target_width: u32, target_height: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    if img.width() == target_width && img.height() == target_height {
        return img.clone();
    }

    // Use image crate's resize with triangle (bilinear) filter for speed
    let resized = image::imageops::resize(
        img,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    resized
}

/// Saves the current start button region as a reference image.
pub fn save_start_button_reference(hwnd: HWND, config: &AutomationConfig, path: &Path) -> Result<()> {
    let region_img = capture_region(hwnd, &config.start_button_region)?;
    region_img.save(path)
        .map_err(|e| anyhow!("Failed to save reference image: {}", e))?;
    crate::log(&format!("Saved Start button reference to {}", crate::paths::relative_display(path)));
    Ok(())
}

/// Saves the current skip button region as a reference image.
pub fn save_skip_button_reference(hwnd: HWND, config: &AutomationConfig, path: &Path) -> Result<()> {
    let region_img = capture_region(hwnd, &config.skip_button_region)?;
    region_img.save(path)
        .map_err(|e| anyhow!("Failed to save reference image: {}", e))?;
    crate::log(&format!("Saved Skip button reference to {}", crate::paths::relative_display(path)));
    Ok(())
}

/// Saves the current end button region as a reference image.
pub fn save_end_button_reference(hwnd: HWND, config: &AutomationConfig, path: &Path) -> Result<()> {
    let region_img = capture_region(hwnd, &config.end_button_region)?;
    region_img.save(path)
        .map_err(|e| anyhow!("Failed to save reference image: {}", e))?;
    crate::log(&format!("Saved End button reference to {}", crate::paths::relative_display(path)));
    Ok(())
}

/// Waits for loading to complete using two-phase detection.
///
/// Phase 1: Wait for Skip button to appear (histogram matches reference image)
/// Phase 2: Wait for Skip button to become enabled (brightness exceeds threshold)
///
/// `ref_img` is the Skip button reference.
///
/// `abort` is polled inside the wait loops; when it returns true the wait ends
/// with an error (injected by the caller so this module has no dependency on
/// the global abort flag).
pub fn wait_for_loading(
    hwnd: HWND,
    config: &AutomationConfig,
    ref_img: &ReferenceImage,
    click_retry: Option<ClickRetryInfo<'_>>,
    abort: &dyn Fn() -> bool,
) -> Result<()> {
    let start = Instant::now();
    let timeout = Duration::from_millis(config.loading_timeout_ms);
    let mut retries_used: u32 = 0;
    let last_click_time = Instant::now();

    // Phase 1: Wait for Skip button to appear
    crate::log("Phase 1: Waiting for Skip button to appear...");
    let confirm_needed = config.detection_confirm_count.max(1);
    let mut consecutive_matches: u32 = 0;
    loop {
        if abort() {
            return Err(anyhow!("Abort requested"));
        }

        if start.elapsed() > timeout {
            return Err(WaitTimeout {
                kind: WaitKind::Loading,
                limit_ms: config.loading_timeout_ms,
            }
            .into());
        }

        let region_img = capture_region(hwnd, &config.skip_button_region)?;
        let similarity = button_similarity(&region_img, ref_img, captured_on_hdr_display());

        if similarity >= config.histogram_threshold {
            consecutive_matches += 1;
            crate::log(&format!(
                "Phase 1: similarity = {:.3} - match {}/{} (threshold = {:.3})",
                similarity, consecutive_matches, confirm_needed, config.histogram_threshold
            ));
            if consecutive_matches >= confirm_needed {
                crate::log("Skip button detected (histogram match confirmed)");
                break;
            }
        } else {
            if consecutive_matches > 0 {
                crate::log(&format!(
                    "Phase 1: similarity = {:.3} - match streak reset (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            } else {
                crate::log(&format!(
                    "Phase 1: similarity = {:.3} (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            }
            consecutive_matches = 0;

            // Retry previous button click if needed (only in Phase 1)
            if let Some(ref retry_info) = click_retry {
                maybe_retry_click(retry_info, last_click_time.elapsed(), &mut retries_used);
            }
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    // Phase 2: Wait for Skip button to become enabled (brightness)
    crate::log("Phase 2: Waiting for Skip button to become enabled...");
    loop {
        if abort() {
            return Err(anyhow!("Abort requested"));
        }

        if start.elapsed() > timeout {
            return Err(WaitTimeout {
                kind: WaitKind::Loading,
                limit_ms: config.loading_timeout_ms,
            }
            .into());
        }

        let region_img = capture_region(hwnd, &config.skip_button_region)?;
        let brightness = calculate_brightness(&region_img);

        crate::log(&format!(
            "Phase 2: brightness = {:.2} (threshold = {:.2})",
            brightness, config.brightness_threshold
        ));

        if brightness > config.brightness_threshold {
            crate::log("Skip button enabled (brightness exceeded threshold)");
            return Ok(());
        }

        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Captures a region and returns its brightness value.
///
/// This is a convenience function for calibration - it captures the specified
/// region and calculates its brightness without any threshold checking.
pub fn measure_region_brightness(hwnd: HWND, config: &AutomationConfig) -> Result<f32> {
    let region_img = capture_region(hwnd, &config.skip_button_region)?;
    Ok(calculate_brightness(&region_img))
}

/// Waits for the result page to appear by detecting the "終了" (End) button.
///
/// Uses histogram comparison against `ref_img`, the End button reference.
/// Returns Ok(()) when the End button is detected, or Err on timeout or abort.
///
/// `abort` is polled inside the wait loop; see `wait_for_loading`.
pub fn wait_for_result(
    hwnd: HWND,
    config: &AutomationConfig,
    ref_img: &ReferenceImage,
    click_retry: Option<ClickRetryInfo<'_>>,
    abort: &dyn Fn() -> bool,
) -> Result<()> {
    let start = Instant::now();
    let timeout = Duration::from_millis(config.result_timeout_ms);
    let mut retries_used: u32 = 0;
    let last_click_time = Instant::now();

    // Wait for End button to appear (histogram comparison)
    crate::log("Waiting for End button to appear (result page)...");
    let confirm_needed = config.detection_confirm_count.max(1);
    let mut consecutive_matches: u32 = 0;
    loop {
        if abort() {
            return Err(anyhow!("Abort requested"));
        }

        if start.elapsed() > timeout {
            return Err(WaitTimeout {
                kind: WaitKind::Result,
                limit_ms: config.result_timeout_ms,
            }
            .into());
        }

        let region_img = capture_region(hwnd, &config.end_button_region)?;
        let similarity = button_similarity(&region_img, ref_img, captured_on_hdr_display());

        if similarity >= config.histogram_threshold {
            consecutive_matches += 1;
            crate::log(&format!(
                "Result page detection: similarity = {:.3} - match {}/{} (threshold = {:.3})",
                similarity, consecutive_matches, confirm_needed, config.histogram_threshold
            ));
            if consecutive_matches >= confirm_needed {
                crate::log("End button detected (result page loaded, confirmed)");
                return Ok(());
            }
        } else {
            if consecutive_matches > 0 {
                crate::log(&format!(
                    "Result page detection: similarity = {:.3} - match streak reset (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            } else {
                crate::log(&format!(
                    "Result page detection: similarity = {:.3} (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            }
            consecutive_matches = 0;

            // Retry previous button click if needed
            if let Some(ref retry_info) = click_retry {
                maybe_retry_click(retry_info, last_click_time.elapsed(), &mut retries_used);
            }
        }

        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits for the rehearsal start page to appear by detecting the "開始する" (Start) button.
///
/// Uses histogram comparison against `ref_img`, the Start button reference.
/// Returns Ok(()) when the Start button is detected, or Err on timeout or abort.
///
/// `abort` is polled inside the wait loop; see `wait_for_loading`.
pub fn wait_for_start_page(
    hwnd: HWND,
    config: &AutomationConfig,
    ref_img: &ReferenceImage,
    click_retry: Option<ClickRetryInfo<'_>>,
    abort: &dyn Fn() -> bool,
) -> Result<()> {
    let start = Instant::now();
    let timeout = Duration::from_millis(config.loading_timeout_ms);
    let mut retries_used: u32 = 0;
    let last_click_time = Instant::now();

    // Wait for Start button to appear (histogram comparison)
    crate::log("Waiting for Start button to appear (rehearsal page)...");
    let confirm_needed = config.detection_confirm_count.max(1);
    let mut consecutive_matches: u32 = 0;
    loop {
        if abort() {
            return Err(anyhow!("Abort requested"));
        }

        if start.elapsed() > timeout {
            return Err(WaitTimeout {
                kind: WaitKind::StartPage,
                limit_ms: config.loading_timeout_ms,
            }
            .into());
        }

        let region_img = capture_region(hwnd, &config.start_button_region)?;
        let similarity = button_similarity(&region_img, ref_img, captured_on_hdr_display());

        if similarity >= config.histogram_threshold {
            consecutive_matches += 1;
            crate::log(&format!(
                "Rehearsal page detection: similarity = {:.3} - match {}/{} (threshold = {:.3})",
                similarity, consecutive_matches, confirm_needed, config.histogram_threshold
            ));
            if consecutive_matches >= confirm_needed {
                crate::log("Start button detected (rehearsal page loaded, confirmed)");
                return Ok(());
            }
        } else {
            if consecutive_matches > 0 {
                crate::log(&format!(
                    "Rehearsal page detection: similarity = {:.3} - match streak reset (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            } else {
                crate::log(&format!(
                    "Rehearsal page detection: similarity = {:.3} (threshold = {:.3})",
                    similarity, config.histogram_threshold
                ));
            }
            consecutive_matches = 0;

            // Retry previous button click if needed
            if let Some(ref retry_info) = click_retry {
                maybe_retry_click(retry_info, last_click_time.elapsed(), &mut retries_used);
            }
        }

        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Checks the current histogram similarity of a button region against a reference image.
///
/// Returns the similarity score (0.0 to 1.0). Useful for post-click verification
/// to check whether a button has disappeared from screen.
pub fn check_button_similarity(
    hwnd: HWND,
    region: &RelativeRect,
    ref_img: &ReferenceImage,
) -> Result<f32> {
    let region_img = capture_region(hwnd, region)?;
    Ok(button_similarity(&region_img, ref_img, captured_on_hdr_display()))
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn seconds_format_whole_and_fractional() {
        assert_eq!(format_seconds_ja(30000), "30秒");
        assert_eq!(format_seconds_ja(1500), "1.5秒");
    }

    #[test]
    fn messages_name_the_wait_and_the_setting() {
        let t = |kind| WaitTimeout { kind, limit_ms: 30000 };
        assert_eq!(
            timeout_message_ja(&t(WaitKind::Loading)),
            "スキップボタン待ちがタイムアウトしました（30秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます"
        );
        assert_eq!(
            timeout_message_ja(&t(WaitKind::StartPage)),
            "開始画面待ちがタイムアウトしました（30秒）。設定タブの「読み込み待ちタイムアウト」で延ばせます"
        );
        assert_eq!(
            timeout_message_ja(&t(WaitKind::Result)),
            "結果画面待ちがタイムアウトしました（30秒）。設定タブの「結果画面待ちタイムアウト」で延ばせます"
        );
    }

    #[test]
    fn display_keeps_english_log_text() {
        let t = WaitTimeout { kind: WaitKind::StartPage, limit_ms: 5000 };
        assert_eq!(t.to_string(), "Timeout waiting for rehearsal page after 5000ms");
    }
}

#[cfg(test)]
mod button_match_tests {
    use super::*;

    type Image = ImageBuffer<Rgba<u8>, Vec<u8>>;

    fn reference(name: &str) -> (Image, ReferenceImage) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("resources/template/rehearsal/{name}_button_ref.png"));
        (image::open(&path).unwrap().to_rgba8(), load_reference_histogram(&path).unwrap())
    }

    /// Every channel value through `f`.
    fn mapped(img: &Image, f: impl Fn(f32) -> f32) -> Image {
        let mut out = img.clone();
        for p in out.pixels_mut() {
            for c in 0..3 {
                p[c] = f(p[c] as f32).round().clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    /// Roughly what Auto HDR does to 8-bit values (72 -> 80, 130 -> 144, 207 -> 243).
    fn auto_hdr(v: f32) -> f32 {
        v * if v < 150.0 { 1.11 } else { 1.17 }
    }

    #[test]
    fn auto_hdr_buttons_match_only_on_an_hdr_display() {
        let (img, skip) = reference("skip");
        let seen = mapped(&img, auto_hdr);
        assert!(button_similarity(&seen, &skip, false) < 0.5, "the histogram alone misses it");
        assert!(button_similarity(&seen, &skip, true) > 0.95);
        // Without Auto HDR nothing changes on either display.
        assert!(button_similarity(&img, &skip, false) > 0.999);
        assert!(button_similarity(&img, &skip, true) > 0.999);
    }

    #[test]
    fn a_button_fading_in_does_not_match_by_shape() {
        let (img, skip) = reference("skip");
        for alpha in [0.2, 0.5, 0.8] {
            let faded = mapped(&img, |v| 100.0 + (v - 100.0) * alpha);
            assert!(button_similarity(&faded, &skip, true) < 0.85, "alpha {alpha}");
            let boosted = mapped(&faded, auto_hdr);
            assert!(button_similarity(&boosted, &skip, true) < 0.85, "alpha {alpha} under Auto HDR");
        }
    }

    #[test]
    fn other_buttons_and_flat_regions_do_not_match_on_an_hdr_display() {
        let buttons = ["start", "skip", "end"].map(reference);
        for (i, (img, _)) in buttons.iter().enumerate() {
            for (j, (_, other)) in buttons.iter().enumerate() {
                let s = button_similarity(&mapped(img, auto_hdr), other, true);
                assert_eq!(s >= 0.85, i == j, "image {i} against reference {j}: {s}");
            }
        }
        let flat = Image::from_pixel(158, 51, Rgba([80, 85, 86, 255]));
        assert!(button_similarity(&flat, &buttons[1].1, true) < 0.85);
    }
}
