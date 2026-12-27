//! Score OCR for result-screen screenshots.
//!
//! `model` reads each stage's score row and stage total with two
//! project-trained CRNNs (embedded, run on the CPU with `tract-onnx`), and
//! `reconcile` turns the readings into checksum-verified per-character scores
//! with a recovery flag (docs/EXECPLAN_CUSTOM_OCR_MODEL.md). `preprocess`
//! holds the shared crop arithmetic (`crop_region`), also used by the lineup
//! check. Tesseract, the engine before the models, was removed in that plan's
//! M7.

pub mod model;
pub mod preprocess;
pub mod reconcile;
pub mod support_bonus;

pub use reconcile::Recovery;

/// Per-stage OCR readout: the nine per-character scores, each stage's total as
/// read from the screen (`None` when unreadable), and each stage's recovery
/// flag (`Ok` / `Repaired` / `Flagged`).
#[derive(Clone, Copy, Debug)]
pub struct StageReadout {
    pub scores: [[u32; 3]; 3],
    pub totals: [Option<u32>; 3],
    pub flags: [Recovery; 3],
}
