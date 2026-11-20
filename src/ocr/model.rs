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
//! never resample, never pad. `src/ocr/testdata/model_parity.json` (written by
//! `python -m ocrmodel.export_fixtures`) pins the exact bytes and outputs.

use std::sync::OnceLock;

use anyhow::{anyhow, bail, Context, Result};
use image::{ImageBuffer, Rgba};
use tract_onnx::prelude::*;

use super::preprocess::crop_region;
use crate::automation::config::RelativeRect;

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

/// Preprocess, run, and decode one crop.
pub fn read_region(
    img: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    region: &RelativeRect,
    kind: CropKind,
) -> Result<(String, f32)> {
    let crop = preprocess(img, region, kind)?;
    Ok(greedy_decode(&run_logits(kind, &crop)?))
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
            let (text, conf) = read_region(&load_png(&c.image), &region(kind, c.stage), kind).unwrap();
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
            read_region(&img, &r, kind).unwrap(); // load + warm up
            let t = std::time::Instant::now();
            for _ in 0..20 {
                read_region(&img, &r, kind).unwrap();
            }
            println!("{kind:?}: {:.1} ms per crop", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        }
    }
}
