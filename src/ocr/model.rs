//! Project-trained OCR models (docs/EXECPLAN_CUSTOM_OCR_MODEL.md).
//!
//! Two small CTC networks of the same architecture read the result screen:
//! `scorerow.onnx` reads a stage's score row ("50139 50796 78889", an empty
//! slot's on-screen dash as `-`) and `stagetotal.onnx` reads the stage total
//! ("195601"). Both are embedded in the binary and run on the CPU with
//! `tract-onnx`, so nothing is extracted to disk and no GPU is needed.
//!
//! The preprocessing here is a contract with the Python training code
//! (`ml/ocr_model/src/ocrmodel/geometry.py`, `ctc.py`): crop with the same
//! truncating `f32` arithmetic as `preprocess::crop_region`, convert to
//! grayscale with `L = (299R + 587G + 114B + 500) / 1000` (integer), keep the
//! native height, and cut to a fixed width by dropping columns on the right —
//! never resample, never pad. Captures of any other size than the two trained
//! ones are first rescaled as a whole (`preprocess::to_reference_size`).
//! `src/ocr/testdata/model_parity.json` (written by
//! `python -m ocrmodel.export_fixtures`) pins the exact bytes and outputs.

use std::sync::OnceLock;

use anyhow::{anyhow, bail, Context, Result};
use image::{ImageBuffer, Rgba};
use tract_onnx::prelude::*;

use super::preprocess::{crop_region, to_reference_size, undo_auto_hdr_boost};
use super::reconcile::{reconcile_stage, reconstruct_from_digits, Recovery};
use super::StageReadout;
use crate::automation::config::{OcrRegions, RelativeRect};

/// The score-row model (Git LFS: `resources/model/scorerow.onnx`).
static SCOREROW_ONNX: &[u8] = include_bytes!("../../resources/model/scorerow.onnx");
/// The stage-total model (Git LFS: `resources/model/stagetotal.onnx`).
static STAGETOTAL_ONNX: &[u8] = include_bytes!("../../resources/model/stagetotal.onnx");

/// CTC alphabet: class 0 is the blank, class `i + 1` is `ALPHABET[i]`.
pub const ALPHABET: &[u8; 12] = b"0123456789 -";
/// Number of output classes per time step (blank + alphabet).
pub const NUM_CLASSES: usize = ALPHABET.len() + 1;

/// Which network a crop is for. The two kinds have different input sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropKind {
    /// A stage's three per-character scores.
    Row,
    /// A stage's isolated total.
    Total,
}

impl CropKind {
    /// Model input `(height, width)`.
    pub const fn input_size(self) -> (u32, u32) {
        match self {
            CropKind::Row => (28, 720),
            CropKind::Total => (44, 288),
        }
    }

    /// Native crop widths accepted before the fixed-width cut (720x1280 and
    /// 721x1281 captures). Anything else is an unexpected capture size.
    pub const fn native_widths(self) -> &'static [u32] {
        match self {
            CropKind::Row => &[720, 721],
            CropKind::Total => &[288],
        }
    }

    fn onnx(self) -> &'static [u8] {
        match self {
            CropKind::Row => SCOREROW_ONNX,
            CropKind::Total => STAGETOTAL_ONNX,
        }
    }
}

/// A grayscale crop exactly as the network reads it (row-major, `height * width` bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrayCrop {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Grayscale value of one RGB pixel: `(299R + 587G + 114B + 500) / 1000`, integer.
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((299 * r as u32 + 587 * g as u32 + 114 * b as u32 + 500) / 1000) as u8
}

/// Cut `region` out of a screenshot and turn it into the exact model input for `kind`.
///
/// Errors when the native crop has an unexpected size (a capture other than
/// 720x1280 / 721x1281) instead of silently trimming or padding it.
pub fn preprocess(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    region: &RelativeRect,
    kind: CropKind,
) -> Result<GrayCrop> {
    let crop = crop_region(img, region);
    let (cw, ch) = crop.dimensions();
    let (height, width) = kind.input_size();
    if ch != height || !kind.native_widths().contains(&cw) {
        bail!(
            "{kind:?} crop {cw}x{ch} is not a supported native size (image {}x{})",
            img.width(),
            img.height()
        );
    }
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let p = crop.get_pixel(x, y).0;
            pixels.push(luma(p[0], p[1], p[2]));
        }
    }
    Ok(GrayCrop { width, height, pixels })
}

/// Sideways shifts, in pixels, at which a stage that is still flagged is read
/// again. The row model can drop a digit at one horizontal position and read
/// it a pixel or two away (#59).
const RETRY_SHIFTS: [i32; 2] = [2, -2];

/// `crop` moved `dx` pixels to the right (left when negative), the freed columns
/// filled with the edge column.
fn shift_columns(crop: &GrayCrop, dx: i32) -> GrayCrop {
    let last = crop.width as i32 - 1;
    let pixels = crop
        .pixels
        .chunks_exact(crop.width as usize)
        .flat_map(|row| (0..=last).map(move |x| row[(x - dx).clamp(0, last) as usize]))
        .collect();
    GrayCrop { pixels, ..*crop }
}

type Runnable = Arc<TypedRunnableModel>;

fn load(kind: CropKind) -> Result<Runnable> {
    let (h, w) = kind.input_size();
    // The exporter annotates intermediate/output shapes with the symbolic
    // dimensions it was exported with ("h", "w"); tract will not unify those
    // with the concrete input fact, so ignore the annotations and let the fixed
    // input size drive shape inference.
    tract_onnx::onnx()
        .with_ignore_value_info(true)
        .with_ignore_output_shapes(true)
        .model_for_read(&mut std::io::Cursor::new(kind.onnx()))
        .with_context(|| format!("loading embedded {kind:?} model"))?
        .with_input_fact(0, f32::fact([1, 1, h as usize, w as usize]).into())?
        .into_optimized()?
        .into_runnable()
        .with_context(|| format!("preparing {kind:?} model"))
}

fn model(kind: CropKind) -> Result<&'static Runnable> {
    static ROW: OnceLock<Result<Runnable, String>> = OnceLock::new();
    static TOTAL: OnceLock<Result<Runnable, String>> = OnceLock::new();
    let cell = match kind {
        CropKind::Row => &ROW,
        CropKind::Total => &TOTAL,
    };
    cell.get_or_init(|| load(kind).map_err(|e| format!("{e:#}")))
        .as_ref()
        .map_err(|e| anyhow!("{e}"))
}

/// Run the network for `kind` on a preprocessed crop: one `[f32; NUM_CLASSES]`
/// row of raw logits per time step (`width / 4` steps).
pub fn run_logits(kind: CropKind, crop: &GrayCrop) -> Result<Vec<[f32; NUM_CLASSES]>> {
    let (h, w) = kind.input_size();
    if (crop.height, crop.width) != (h, w) {
        bail!("{kind:?} model expects {w}x{h}, got {}x{}", crop.width, crop.height);
    }
    let input: Tensor = tract_ndarray::Array4::from_shape_fn(
        (1, 1, h as usize, w as usize),
        |(_, _, y, x)| crop.pixels[y * w as usize + x] as f32 / 255.0,
    )
    .into();
    let out = model(kind)?.run(tvec!(input.into()))?;
    let view = out[0].to_plain_array_view::<f32>()?; // [1, NUM_CLASSES, T]
    let shape = view.shape();
    if shape.len() != 3 || shape[0] != 1 || shape[1] != NUM_CLASSES {
        bail!("unexpected {kind:?} model output shape {shape:?}");
    }
    Ok((0..shape[2])
        .map(|t| std::array::from_fn(|k| view[[0, k, t]]))
        .collect())
}

/// Greedy CTC decoding: most likely class per step, merge repeats, drop blanks.
/// Returns the text and the minimum softmax probability among emitted characters
/// (0.0 when nothing is emitted). Mirrors `ocrmodel.ctc.greedy_decode`.
pub fn greedy_decode(logits: &[[f32; NUM_CLASSES]]) -> (String, f32) {
    let mut text = String::new();
    let mut min_conf = f32::INFINITY;
    let mut prev = 0usize;
    for step in logits {
        let max = step.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let sum: f32 = step.iter().map(|&z| (z - max).exp()).sum();
        let (k, &zk) = step
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)))
            .expect("NUM_CLASSES > 0");
        if k != prev && k != 0 {
            text.push(ALPHABET[k - 1] as char);
            min_conf = min_conf.min((zk - max).exp() / sum);
        }
        prev = k;
    }
    let conf = if text.is_empty() { 0.0 } else { min_conf };
    (text, conf)
}

/// Preprocess, run, and decode one crop, shifted sideways by `dx` pixels.
pub fn read_region(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    region: &RelativeRect,
    kind: CropKind,
    dx: i32,
) -> Result<(String, f32)> {
    let crop = shift_columns(&preprocess(img, region, kind)?, dx);
    Ok(greedy_decode(&run_logits(kind, &crop)?))
}

/// A decoded score row → three values (`-` = empty slot = 0), or `None` unless
/// it is exactly three space-separated tokens.
pub fn parse_row(text: &str) -> Option<[u32; 3]> {
    let toks: Vec<&str> = text.split(' ').collect();
    if toks.len() != 3 {
        return None;
    }
    let mut out = [0u32; 3];
    for (slot, tok) in out.iter_mut().zip(&toks) {
        *slot = match *tok {
            "-" => 0,
            t if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => t.parse().ok()?,
            _ => return None,
        };
    }
    Some(out)
}

/// A decoded stage total → its value, or `None` unless it is a plain number.
pub fn parse_total(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Turn one stage's decoded readings into final scores and a recovery flag.
///
/// A row of three values goes through `reconcile_stage` against the total (the
/// checksum; the bonus is no longer read — plan D2). A row that is not three
/// tokens (typically two numbers merged, the separating space lost) is rebuilt
/// from its digit stream by `reconstruct_from_digits`, guided by the total. If
/// neither yields anything the stage is `Flagged` with zeros.
pub fn stage_from_readings(row_text: &str, total_text: &str) -> ([u32; 3], Option<u32>, Recovery) {
    let total = parse_total(total_text);
    let (scores, flag) = match parse_row(row_text) {
        Some(raw) => reconcile_stage(raw, total, None),
        None => reconstruct_from_digits(row_text, total, None).unwrap_or(([0; 3], Recovery::Flagged)),
    };
    (scores, total, flag)
}

/// High-level model OCR: screenshot → per-stage readout (replaced the Tesseract
/// `ocr_screenshot`; same return type so callers are unchanged). `bonuses` are
/// always `None` (plan D2).
pub fn ocr_screenshot_model(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    regions: &OcrRegions,
) -> Result<StageReadout> {
    let (readout, raw) = read_screenshot_model(img, regions)?;
    for s in 0..3 {
        let r = &raw[s];
        let what = match readout.flags[s] {
            Recovery::Ok => "ok".to_string(),
            Recovery::Repaired => format!("REPAIRED from {:?}", r.row_text),
            Recovery::Flagged => format!("FLAGGED, read {:?}, total read {:?}", r.row_text, r.total_text),
        };
        crate::log(&format!(
            "OCR stage {}: scores={:?} total={:?} ({what}) [model conf row {:.2} total {:.2}]",
            s + 1,
            readout.scores[s],
            readout.totals[s],
            r.row_conf,
            r.total_conf
        ));
    }
    Ok(readout)
}

/// What the two models read for one stage, before reconciliation.
#[derive(Clone, Debug, Default)]
pub struct RawStage {
    pub row_text: String,
    pub row_conf: f32,
    pub total_text: String,
    pub total_conf: f32,
}

/// `ocr_screenshot_model` without logging, also returning the raw model readings.
/// Used directly by the offline replay (`ocr_model_replay`), which reads thousands
/// of screenshots and must not flood the log.
pub fn read_screenshot_model(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    regions: &OcrRegions,
) -> Result<(StageReadout, [RawStage; 3])> {
    let img = &*to_reference_size(img)?;
    let mut readout = StageReadout {
        scores: [[0; 3]; 3],
        totals: [None; 3],
        flags: [Recovery::Ok; 3],
    };
    let mut raw: [RawStage; 3] = Default::default();
    let mut darker = None;
    for s in 0..3 {
        let (mut stage, mut reading) = read_stage(img, regions, s, 0)?;
        if stage.2 == Recovery::Flagged {
            // The screenshot may carry Auto HDR's brightness boost: read it without.
            let darker = darker.get_or_insert_with(|| undo_auto_hdr_boost(img));
            let retries = std::iter::once((&*darker, 0)).chain(RETRY_SHIFTS.map(|dx| (img, dx)));
            for (source, dx) in retries {
                let (again, again_reading) = read_stage(source, regions, s, dx)?;
                // Another reading counts only when the total confirms it.
                if again.2 == Recovery::Ok && total_confirms(again.0, again.1) {
                    (stage, reading) = (again, again_reading);
                    break;
                }
            }
        }
        (readout.scores[s], readout.totals[s], readout.flags[s]) = stage;
        raw[s] = reading;
    }
    Ok((readout, raw))
}

/// Scores, total and recovery of one stage.
type StageResult = ([u32; 3], Option<u32>, Recovery);

/// Reads stage `s` (0-based) of a screenshot at the reference size, its crops
/// shifted sideways by `dx` pixels.
fn read_stage(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    regions: &OcrRegions,
    s: usize,
    dx: i32,
) -> Result<(StageResult, RawStage)> {
    let (row_text, row_conf) = read_region(img, &regions.score[s], CropKind::Row, dx)?;
    let (total_text, total_conf) = read_region(img, &regions.total[s], CropKind::Total, dx)?;
    let stage = stage_from_readings(&row_text, &total_text);
    Ok((stage, RawStage { row_text, row_conf, total_text, total_conf }))
}

/// Whether the stage total is exactly what the scores add up to, bonus included.
fn total_confirms(scores: [u32; 3], total: Option<u32>) -> bool {
    let max = scores.iter().copied().max().unwrap_or(0);
    total == Some(scores.iter().sum::<u32>() + max / 5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::config::AutomationConfig;
    use serde::Deserialize;
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};

    #[derive(Deserialize)]
    struct Fixture {
        crops: Vec<CropCase>,
        logits: Vec<LogitCase>,
    }

    #[derive(Deserialize)]
    struct CropCase {
        image: String,
        kind: String,
        stage: usize,
        sha256: String,
        text: String,
        min_conf: f32,
    }

    #[derive(Deserialize)]
    struct LogitCase {
        image: String,
        kind: String,
        stage: usize,
        logits: Vec<Vec<f32>>,
    }

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn fixture() -> Fixture {
        let text = std::fs::read_to_string(repo().join("src/ocr/testdata/model_parity.json"))
            .expect("model_parity.json (run `python -m ocrmodel.export_fixtures`)");
        serde_json::from_str(&text).expect("parse model_parity.json")
    }

    fn kind_of(s: &str) -> CropKind {
        match s {
            "row" => CropKind::Row,
            "total" => CropKind::Total,
            other => panic!("unknown kind {other}"),
        }
    }

    /// Regions come from the repository `config.json`, which the training data used.
    fn region(kind: CropKind, stage: usize) -> RelativeRect {
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap())
                .unwrap();
        let r = match kind {
            CropKind::Row => &cfg.score_regions,
            CropKind::Total => &cfg.total_regions,
        };
        r[stage - 1]
    }

    fn load_png(rel: &str) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
        let path = repo().join(Path::new(rel));
        image::open(&path)
            .unwrap_or_else(|e| panic!("open {} (Git LFS fixture present?): {e}", path.display()))
            .to_rgba8()
    }

    #[test]
    fn embedded_models_are_real_onnx_not_lfs_pointers() {
        for (name, bytes) in [("scorerow", SCOREROW_ONNX), ("stagetotal", STAGETOTAL_ONNX)] {
            assert!(
                !bytes.starts_with(b"version https://git-lfs"),
                "{name}.onnx is a Git LFS pointer — run `git lfs pull` before building"
            );
            assert!(bytes.len() > 1_000_000, "{name}.onnx is only {} bytes", bytes.len());
        }
    }

    #[test]
    fn luma_matches_python_formula() {
        // Same cases as ml/ocr_model/tests/test_geometry.py::test_to_gray_formula_and_rounding.
        let cases = [((255, 0, 0), 76), ((0, 255, 0), 150), ((0, 0, 255), 29), ((255, 255, 255), 255), ((1, 1, 1), 1), ((10, 20, 30), 18)];
        for ((r, g, b), want) in cases {
            assert_eq!(luma(r, g, b), want, "luma({r},{g},{b})");
        }
    }

    #[test]
    fn preprocessing_is_byte_identical_to_python() {
        for c in fixture().crops {
            let kind = kind_of(&c.kind);
            let crop = preprocess(&load_png(&c.image), &region(kind, c.stage), kind).unwrap();
            let hash = format!("{:x}", Sha256::digest(&crop.pixels));
            assert_eq!(hash, c.sha256, "{} {} stage {}", c.image, c.kind, c.stage);
        }
    }

    #[test]
    fn logits_match_onnx_runtime() {
        for c in fixture().logits {
            let kind = kind_of(&c.kind);
            let crop = preprocess(&load_png(&c.image), &region(kind, c.stage), kind).unwrap();
            let got = run_logits(kind, &crop).unwrap();
            assert_eq!(got.len(), c.logits.len(), "{} time steps", c.image);
            let mut worst = 0.0f32;
            for (g, w) in got.iter().zip(&c.logits) {
                for (a, b) in g.iter().zip(w) {
                    worst = worst.max((a - b).abs());
                }
            }
            assert!(worst < 1e-3, "{} {}: max |diff| {worst}", c.image, c.kind);
        }
    }

    #[test]
    fn decoded_text_matches_python_for_every_fixture_crop() {
        for c in fixture().crops {
            let kind = kind_of(&c.kind);
            let (text, conf) = read_region(&load_png(&c.image), &region(kind, c.stage), kind, 0).unwrap();
            assert_eq!(text, c.text, "{} {} stage {}", c.image, c.kind, c.stage);
            assert!((conf - c.min_conf).abs() < 1e-3, "{} conf {conf} vs {}", c.image, c.min_conf);
        }
    }

    fn step(k: usize) -> [f32; NUM_CLASSES] {
        let mut z = [0.0; NUM_CLASSES];
        z[k] = 10.0;
        z
    }

    fn cls(c: u8) -> usize {
        ALPHABET.iter().position(|&a| a == c).unwrap() + 1
    }

    #[test]
    fn greedy_decode_merges_repeats_and_drops_blanks() {
        let seq = [step(0), step(cls(b'1')), step(cls(b'1')), step(0), step(cls(b'1')), step(cls(b' ')), step(cls(b'-')), step(cls(b'-'))];
        let (text, conf) = greedy_decode(&seq);
        assert_eq!(text, "11 -");
        assert!(conf > 0.99);
        assert_eq!(greedy_decode(&[step(0), step(0)]), (String::new(), 0.0));
    }

    #[test]
    fn preprocess_rejects_unsupported_capture_size() {
        let img = ImageBuffer::from_pixel(1000, 1280, Rgba([0, 0, 0, 255]));
        assert!(preprocess(&img, &region(CropKind::Row, 1), CropKind::Row).is_err());
    }

    /// Manual: `GAKUMAS_NO_MANIFEST=1 cargo test --release model_inference_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn model_inference_timing() {
        let img = load_png("tests/fixtures/model_parity/720x1280_001_20260621_153829.png");
        for kind in [CropKind::Row, CropKind::Total] {
            let r = region(kind, 1);
            read_region(&img, &r, kind, 0).unwrap(); // load + warm up
            let t = std::time::Instant::now();
            for _ in 0..20 {
                read_region(&img, &r, kind, 0).unwrap();
            }
            println!("{kind:?}: {:.1} ms per crop", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        }
    }

    #[test]
    fn parse_row_and_total() {
        assert_eq!(parse_row("50139 50796 78889"), Some([50139, 50796, 78889]));
        assert_eq!(parse_row("323424 - -"), Some([323424, 0, 0]));
        for bad in ["7637042812 219466", "1 2 3 4", "1  2 3", "", "1 2 x"] {
            assert_eq!(parse_row(bad), None, "{bad:?}");
        }
        assert_eq!(parse_total("195601"), Some(195601));
        for bad in ["", "1 2", "12-", "99999999999"] {
            assert_eq!(parse_total(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn clean_row_matching_total_is_ok() {
        // sample_rehearsal_result_page.png stage 1: 50,139 50,796 78,889 -> 195,601 Pt
        assert_eq!(stage_from_readings("50139 50796 78889", "195601"), ([50139, 50796, 78889], Some(195601), Recovery::Ok));
    }

    #[test]
    fn merged_row_is_rebuilt_from_digits_with_the_total() {
        // A real row_v1 holdout miss: "229668 76370 42812" read with the last space lost.
        let total = 229668 + 76370 + 42812 + 229668 / 5;
        let (scores, t, flag) = stage_from_readings("229668 7637042812", &total.to_string());
        assert_eq!((scores, t), ([229668, 76370, 42812], Some(total)));
        assert_ne!(flag, Recovery::Flagged);
    }

    #[test]
    fn unreadable_row_without_total_is_flagged() {
        assert_eq!(stage_from_readings("229668 7637042812", ""), ([0; 3], None, Recovery::Flagged));
        assert_eq!(stage_from_readings("", "195601").2, Recovery::Flagged);
    }

    #[test]
    fn readable_row_with_unreadable_total_is_flagged() {
        // The scores are kept as read for the review, but nothing verified them (#23).
        for total in ["", "12-"] {
            assert_eq!(stage_from_readings("9 782 186081", total), ([9, 782, 186081], None, Recovery::Flagged));
        }
    }

    /// The overlap fixtures the former Tesseract e2e test (`ocr_overlap_recovery_e2e`, removed in M7)
    /// pins, read by the models. Tesseract needed the solver for five of six;
    /// the models read every one directly (`Ok`). Not `#[ignore]`d: no
    /// Tesseract involved, ~0.5 s.
    #[test]
    fn model_reads_overlap_fixtures_and_720_capture() {
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        let stage2: [(&str, [u32; 3]); 6] = [
            ("tests/fixtures/overlap_samples/003_20260618_101738.png", [1327533, 1151661, 0]),
            ("tests/fixtures/overlap_samples/005_20260618_101804.png", [1083349, 1062741, 0]),
            ("tests/fixtures/overlap_samples/gakumas_20260618_102842.png", [1172665, 1161196, 1093518]),
            ("tests/fixtures/overlap_samples/gakumas_20260618_102623.png", [912127, 1171024, 1004816]),
            ("tests/fixtures/overlap_samples/iter009_two_collisions.png", [1314245, 1206537, 1103897]),
            ("tests/fixtures/overlap_samples/iter018_single_collision.png", [1240513, 1178565, 455013]),
        ];
        for (path, want) in stage2 {
            let r = ocr_screenshot_model(&load_png(path), &regions).unwrap();
            assert_eq!((r.scores[1], r.flags[1]), (want, Recovery::Ok), "{path}");
        }
        let r = ocr_screenshot_model(&load_png("tests/fixtures/model_parity/720x1280_001_20260621_153829.png"), &regions).unwrap();
        assert_eq!(r.scores, [[287405, 295752, 490577], [954919, 804199, 589858], [439154, 422280, 496620]]);
        assert_eq!(r.flags, [Recovery::Ok; 3]);
        assert_eq!(r.totals, [Some(1171849), Some(2539959), Some(1457378)]);
    }

    /// Field regressions first pinned on the Tesseract pipeline, now read by the
    /// models: two 2026-07-04 captures Tesseract misread at its primary threshold
    /// (one silently mis-repaired in the field), and six 2026-09-16 captures of
    /// the game's shrink-to-fit layout for scores ≥ 1,000,000 (one with a
    /// 3,048,901 total). Every listed stage must read exactly and `Ok`.
    #[test]
    fn model_reads_retry_and_shrink_to_fit_fixtures() {
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        let retry: [(&str, [u32; 3]); 2] = [
            ("tests/fixtures/score_retry_samples/107_20260704_053916.png", [568601, 276981, 0]),
            ("tests/fixtures/score_retry_samples/045_20260704_052733.png", [510531, 601171, 0]),
        ];
        for (path, want) in retry {
            let r = ocr_screenshot_model(&load_png(path), &regions).unwrap();
            assert_eq!((r.scores[0], r.flags[0]), (want, Recovery::Ok), "{path}");
        }
        let shrink: [(&str, [[u32; 3]; 3], [u32; 3]); 6] = [
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144043.png",
             [[219787, 1035439, 492676], [256580, 254859, 153139], [358884, 220838, 176316]], [1954989, 715894, 827814]),
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144127.png",
             [[1089490, 530135, 539739], [193657, 419680, 171961], [183226, 84080, 503427]], [2377262, 869234, 871418]),
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144145.png",
             [[897530, 337814, 667944], [349914, 294748, 229898], [362351, 184553, 555915]], [2082794, 944542, 1214002]),
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144239.png",
             [[1314262, 544578, 927209], [146368, 405667, 127780], [289038, 288985, 218925]], [3048901, 760948, 854755]),
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144259.png",
             [[1254823, 516395, 123774], [328230, 223163, 551473], [268150, 360284, 194625]], [2145956, 1213160, 895115]),
            ("tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144402.png",
             [[604627, 1059468, 602973], [507479, 352470, 309899], [247179, 176304, 183216]], [2478961, 1271343, 656134]),
        ];
        for (path, want_scores, want_totals) in shrink {
            let r = ocr_screenshot_model(&load_png(path), &regions).unwrap();
            assert_eq!(r.scores, want_scores, "{path}");
            assert_eq!(r.totals, want_totals.map(Some), "{path}");
            assert_eq!(r.flags, [Recovery::Ok; 3], "{path}");
        }
    }

    /// A capture with Windows' Auto HDR on (#25): the brighter background made the
    /// model drop the last digit of 1,018,867 until flagged stages were read again
    /// with the boost taken away.
    #[test]
    fn model_reads_an_auto_hdr_capture() {
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let img = load_png("tests/fixtures/auto_hdr_samples/007_20261223_233656.png");
        let r = read_screenshot_model(&img, &cfg.ocr_regions()).unwrap().0;
        assert_eq!(r.scores, [[1124924, 473307, 0], [501224, 0, 0], [1018867, 1370648, 0]]);
        assert_eq!(r.flags, [Recovery::Ok; 3]);
    }

    /// 720x1280 captures on which the row model drops the last digit of a 7-digit
    /// score left of another one, with and without Auto HDR's boost, until the
    /// crops are shifted (#59). The second has two such scores in one stage.
    #[test]
    fn model_reads_adjacent_seven_digit_scores_at_720() {
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let captures: [(&str, [[u32; 3]; 3]); 2] = [
            ("tests/fixtures/dropped_digit_samples/447_20261231_011407.png",
             [[1272850, 1022044, 672864], [400351, 177091, 238193], [1656950, 1461514, 1138757]]),
            ("tests/fixtures/dropped_digit_samples/677_20261231_022140.png",
             [[1104397, 465207, 274679], [364762, 162871, 365555], [1401455, 1397355, 1543550]]),
        ];
        for (path, want) in captures {
            let r = read_screenshot_model(&load_png(path), &cfg.ocr_regions()).unwrap().0;
            assert_eq!(r.scores, want, "{path}");
            assert_eq!(r.flags, [Recovery::Ok; 3], "{path}");
        }
    }

    #[test]
    fn shifting_a_crop_repeats_its_edge_column() {
        let crop = GrayCrop { width: 4, height: 2, pixels: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        assert_eq!(shift_columns(&crop, 0), crop);
        assert_eq!(shift_columns(&crop, 2).pixels, [1, 1, 1, 2, 5, 5, 5, 6]);
        assert_eq!(shift_columns(&crop, -2).pixels, [3, 4, 4, 4, 7, 8, 8, 8]);
    }

    #[test]
    fn a_total_confirms_only_the_exact_sum() {
        assert!(total_confirms([1018867, 1370648, 0], Some(2663644)));
        assert!(!total_confirms([101886, 1370648, 0], Some(2663644)));
        assert!(!total_confirms([500000, 0, 0], None));
    }

    /// A game window of another size is read too (#21: v0.13.0 rejected 541x961):
    /// the fixtures, shrunk or enlarged to other window sizes, read as at 720x1280.
    #[test]
    fn model_reads_other_window_sizes() {
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        for path in [
            "tests/fixtures/model_parity/720x1280_001_20260621_153829.png",
            "tests/fixtures/shrink_to_fit_samples/gakumas_20260916_144239.png",
        ] {
            let img = load_png(path);
            let want = read_screenshot_model(&img, &regions).unwrap().0;
            assert_eq!(want.flags, [Recovery::Ok; 3], "{path}");
            for (w, h) in [(541, 961), (1080, 1920)] {
                let other = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
                let got = read_screenshot_model(&other, &regions).unwrap().0;
                assert_eq!((got.scores, got.totals, got.flags), (want.scores, want.totals, want.flags), "{path} at {w}x{h}");
            }
        }
    }

    /// Window-size sweep (#21): shrink or enlarge real 720x1280 screenshots to other
    /// window sizes and count how the shipping engine reads them. The truth is
    /// the native-size reading, for screenshots where all three stages are `Ok`.
    /// `GAKUMAS_SWEEP_IN` is a JSON array of image paths, `GAKUMAS_SWEEP_WIDTHS`
    /// a comma-separated list of window widths.
    #[test]
    #[ignore = "measurement; set GAKUMAS_SWEEP_IN and GAKUMAS_SWEEP_WIDTHS"]
    fn ocr_window_size_sweep() {
        let input = std::env::var("GAKUMAS_SWEEP_IN").expect("set GAKUMAS_SWEEP_IN");
        let widths: Vec<u32> = std::env::var("GAKUMAS_SWEEP_WIDTHS").expect("set GAKUMAS_SWEEP_WIDTHS")
            .split(',').map(|w| w.trim().parse().expect("width")).collect();
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        let paths: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&input).unwrap()).unwrap();
        // Per width: stages read, repaired, flagged, silently wrong.
        let sweep = |part: &[String]| -> Vec<[u32; 4]> {
            let mut counts = vec![[0u32; 4]; widths.len()];
            for path in part {
                let img = image::open(path).unwrap_or_else(|e| panic!("open {path}: {e}")).to_rgba8();
                let truth = read_screenshot_model(&img, &regions).unwrap().0;
                if truth.flags != [Recovery::Ok; 3] {
                    continue;
                }
                for (count, &w) in counts.iter_mut().zip(&widths) {
                    let h = (w as f32 * 16.0 / 9.0).round() as u32;
                    let other = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
                    let got = read_screenshot_model(&other, &regions).unwrap().0;
                    for s in 0..3 {
                        count[0] += 1;
                        count[1] += (got.flags[s] == Recovery::Repaired) as u32;
                        count[2] += (got.flags[s] == Recovery::Flagged) as u32;
                        count[3] += (got.flags[s] != Recovery::Flagged && got.scores[s] != truth.scores[s]) as u32;
                    }
                }
            }
            counts
        };
        let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1));
        let parts: Vec<Vec<[u32; 4]>> = std::thread::scope(|scope| {
            let handles: Vec<_> = paths
                .chunks(paths.len().div_ceil(threads).max(1))
                .map(|part| scope.spawn(|| sweep(part)))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        println!("width stages repaired flagged silently_wrong");
        for (i, w) in widths.iter().enumerate() {
            let n: [u32; 4] = std::array::from_fn(|k| parts.iter().map(|p| p[i][k]).sum());
            println!("{w} {} {} {} {}", n[0], n[1], n[2], n[3]);
        }
    }

    /// Ad-hoc folder dump (used by `/debug-ocr`): set GAKUMAS_OCR_DIR to a folder
    /// of result-screen PNGs; prints each stage's raw model readings, confidences,
    /// reconciled scores, total and recovery for checking by eye. Never asserts.
    #[test]
    #[ignore = "ad-hoc dump; set GAKUMAS_OCR_DIR and run with --ignored --nocapture"]
    fn ocr_folder_dump() {
        let Ok(dir) = std::env::var("GAKUMAS_OCR_DIR") else {
            println!("GAKUMAS_OCR_DIR not set; skipping");
            return;
        };
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .expect("read GAKUMAS_OCR_DIR")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
            .collect();
        paths.sort();
        for path in paths {
            let img = image::open(&path).unwrap_or_else(|e| panic!("open {}: {e}", path.display())).to_rgba8();
            let (r, raw) = read_screenshot_model(&img, &regions).unwrap_or_else(|e| panic!("ocr {}: {e}", path.display()));
            println!("{}", path.display());
            for s in 0..3 {
                println!(
                    "  stage{} row {:?} (conf {:.2}) total {:?} (conf {:.2}) -> scores={:?} total={:?} flag={:?}",
                    s + 1, raw[s].row_text, raw[s].row_conf, raw[s].total_text, raw[s].total_conf,
                    r.scores[s], r.totals[s], r.flags[s]
                );
            }
        }
    }

    /// M4 offline replay (docs/EXECPLAN_CUSTOM_OCR_MODEL.md § Plan of Work): read every
    /// screenshot listed in `$GAKUMAS_REPLAY_IN` (a JSON array of image paths, written by
    /// `python -m ocrmodel.replay prepare`) with the shipping engine — models + reconcile —
    /// and write the per-stage results to `$GAKUMAS_REPLAY_OUT` for `ocrmodel.replay report`.
    #[test]
    #[ignore]
    fn ocr_model_replay() {
        let input = std::env::var("GAKUMAS_REPLAY_IN").expect("set GAKUMAS_REPLAY_IN");
        let output = std::env::var("GAKUMAS_REPLAY_OUT").expect("set GAKUMAS_REPLAY_OUT");
        crate::automation::config::init_config();
        let cfg: AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo().join("config.json")).unwrap()).unwrap();
        let regions = cfg.ocr_regions();
        let paths: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&input).unwrap()).unwrap();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).max(1));
        let started = std::time::Instant::now();
        let done = std::sync::atomic::AtomicUsize::new(0);
        let read_one = |path: &String| -> serde_json::Value {
            let result = image::open(path)
                .map_err(anyhow::Error::from)
                .and_then(|img| read_screenshot_model(&img.to_rgba8(), &regions));
            let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n % 500 == 0 {
                eprintln!("  {n}/{} ({:.0} s)", paths.len(), started.elapsed().as_secs_f32());
            }
            match result {
                Err(e) => serde_json::json!({"path": path, "error": format!("{e:#}")}),
                Ok((r, raw)) => {
                    let stages: Vec<_> = (0..3)
                        .map(|s| {
                            let flag = match r.flags[s] {
                                Recovery::Ok => "ok",
                                Recovery::Repaired => "repaired",
                                Recovery::Flagged => "flagged",
                            };
                            serde_json::json!({
                                "scores": r.scores[s], "total": r.totals[s], "flag": flag,
                                "row_text": raw[s].row_text, "row_conf": raw[s].row_conf,
                                "total_text": raw[s].total_text, "total_conf": raw[s].total_conf,
                            })
                        })
                        .collect();
                    serde_json::json!({"path": path, "stages": stages})
                }
            }
        };
        let chunk = paths.len().div_ceil(threads).max(1);
        let results: Vec<serde_json::Value> = std::thread::scope(|scope| {
            let handles: Vec<_> = paths
                .chunks(chunk)
                .map(|part| scope.spawn(|| part.iter().map(read_one).collect::<Vec<_>>()))
                .collect();
            handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        std::fs::write(&output, serde_json::to_string(&results).unwrap()).unwrap();
        eprintln!(
            "replayed {} screenshots on {threads} threads in {:.0} s -> {output}",
            results.len(),
            started.elapsed().as_secs_f32()
        );
    }
}
