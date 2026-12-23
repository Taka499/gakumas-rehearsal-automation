//! OCR worker thread for processing screenshots.
//!
//! Runs in a separate thread, receiving screenshot paths from the work queue
//! and processing them with OCR. Results are written to a CSV file.
//!
//! The OCR engine is the project-trained model pair (`ocr::model`,
//! docs/EXECPLAN_CUSTOM_OCR_MODEL.md).

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use anyhow::Context;

use crate::automation::config::OcrRegions;
use crate::automation::csv_writer::{append_to_csv, append_to_raw_csv};
use crate::automation::queue::OcrWorkItem;
use crate::ocr::model::ocr_screenshot_model;
use crate::ocr::{Recovery, StageReadout};

/// Worst recovery outcome across the three stages (Flagged > Repaired > Ok).
fn worst_recovery(flags: &[Recovery; 3]) -> Recovery {
    if flags.contains(&Recovery::Flagged) {
        Recovery::Flagged
    } else if flags.contains(&Recovery::Repaired) {
        Recovery::Repaired
    } else {
        Recovery::Ok
    }
}

/// Load one screenshot and read its scores.
fn read_screenshot(path: &Path, regions: &OcrRegions) -> anyhow::Result<StageReadout> {
    let img = image::open(path)
        .with_context(|| format!("loading {}", crate::paths::relative_display(path)))?
        .to_rgba8();
    ocr_screenshot_model(&img, regions)
}

/// The readout recorded when a screenshot could not be read at all: no scores,
/// flagged, so the run asks the user to check it instead of silently losing the row.
const UNREADABLE: StageReadout = StageReadout {
    scores: [[0; 3]; 3],
    totals: [None; 3],
    flags: [Recovery::Flagged; 3],
};

/// Runs the OCR worker loop.
///
/// Processes items from the queue until the channel is closed (sender dropped).
/// Each screenshot is loaded, processed with OCR, and results appended to CSV.
///
/// This function blocks until the channel closes, so it should be run in a
/// dedicated thread.
pub fn run_ocr_worker(
    receiver: Receiver<OcrWorkItem>,
    csv_path: PathBuf,
    regions: OcrRegions,
) {
    crate::log("OCR worker started (model engine)");

    loop {
        match receiver.recv() {
            Ok(work_item) => {
                crate::log(&format!(
                    "OCR worker: processing iteration {} ({})",
                    work_item.iteration,
                    crate::paths::relative_display(&work_item.screenshot_path)
                ));

                let readout = read_screenshot(&work_item.screenshot_path, &regions)
                    .unwrap_or_else(|e| {
                        crate::log(&format!(
                            "OCR worker: OCR failed for iteration {}: {:#}",
                            work_item.iteration, e
                        ));
                        UNREADABLE
                    });
                let scores = readout.scores;

                // Log the extracted scores
                crate::log(&format!(
                    "OCR complete for iteration {}: Stage1={:?}, Stage2={:?}, Stage3={:?}",
                    work_item.iteration, scores[0], scores[1], scores[2]
                ));

                // Overlap-reconstruction outcome (worst of the three stages).
                let recovery = worst_recovery(&readout.flags);
                let recovery_str = match recovery {
                    Recovery::Ok => "ok",
                    Recovery::Repaired => "repaired",
                    Recovery::Flagged => "flagged",
                };
                match recovery {
                    Recovery::Flagged => crate::log(&format!(
                        "OCR worker: iteration {} FLAGGED for review — {} (scores={:?}, flags={:?})",
                        work_item.iteration,
                        crate::paths::relative_display(&work_item.screenshot_path),
                        scores,
                        readout.flags
                    )),
                    Recovery::Repaired => crate::log(&format!(
                        "OCR worker: iteration {} scores repaired (flags={:?})",
                        work_item.iteration, readout.flags
                    )),
                    Recovery::Ok => {}
                }

                // Feed the live distribution buffer (read by the GUI to render the
                // in-run box plot). Done before the CSV write so the live view does
                // not depend on disk success. Flagged rows are kept but excluded
                // from live stats until verified.
                crate::automation::runner::record_live_score(
                    scores,
                    matches!(recovery, Recovery::Flagged),
                );

                // Append to CSV
                if let Err(e) = append_to_csv(&csv_path, &work_item, &scores, recovery_str) {
                    crate::log(&format!(
                        "OCR worker: failed to write CSV for iteration {}: {}",
                        work_item.iteration, e
                    ));
                    // Continue anyway - the screenshot is saved for manual retry
                }

                // Append to raw CSV (just scores, no header)
                let raw_csv_path = csv_path.with_file_name("rehearsal_data.csv");
                if let Err(e) = append_to_raw_csv(&raw_csv_path, &scores) {
                    crate::log(&format!(
                        "OCR worker: failed to write raw CSV for iteration {}: {}",
                        work_item.iteration, e
                    ));
                }

            }
            Err(_) => {
                // Channel closed, sender was dropped
                crate::log("OCR worker: channel closed, exiting");
                break;
            }
        }
    }

    crate::log("OCR worker finished");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::csv_writer::init_csv;
    use crate::automation::queue::create_work_queue;
    use std::thread;
    use tempfile::tempdir;

    #[test]
    fn test_worker_exits_when_channel_closes() {
        use crate::automation::config::RelativeRect;

        let dir = tempdir().unwrap();
        let csv_path = dir.path().join("test.csv");
        init_csv(&csv_path).unwrap();

        let (sender, receiver) = create_work_queue();

        let score_regions = [
            RelativeRect { x: 0.0, y: 0.165, width: 1.0, height: 0.035 },
            RelativeRect { x: 0.0, y: 0.418, width: 1.0, height: 0.035 },
            RelativeRect { x: 0.0, y: 0.670, width: 1.0, height: 0.035 },
        ];
        let regions = OcrRegions {
            score: score_regions,
            total: score_regions,
        };

        // Spawn worker
        let csv_path_clone = csv_path.clone();
        let handle = thread::spawn(move || {
            run_ocr_worker(receiver, csv_path_clone, regions);
        });

        // Drop sender to close channel
        drop(sender);

        // Worker should exit
        handle.join().expect("Worker thread panicked");
    }

    /// The worker records the MODEL engine's reading (M6): a real capture goes
    /// through the queue and lands in both CSVs as the model's values with its
    /// recovery. The fixture is an overlap screenshot the former Tesseract
    /// engine could only read via the repair solver (`repaired`), while the
    /// model reads it cleanly (`ok`).
    #[test]
    fn worker_records_model_reading() {
        crate::automation::config::init_config();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let cfg: crate::automation::config::AutomationConfig =
            serde_json::from_str(&std::fs::read_to_string(repo.join("config.json")).unwrap()).unwrap();
        let dir = tempdir().unwrap();
        let csv_path = dir.path().join("results.csv");
        init_csv(&csv_path).unwrap();
        let (sender, receiver) = create_work_queue();
        let csv_clone = csv_path.clone();
        let regions = cfg.ocr_regions();
        let handle = thread::spawn(move || run_ocr_worker(receiver, csv_clone, regions));
        sender
            .send(OcrWorkItem {
                screenshot_path: repo.join("tests/fixtures/overlap_samples/iter009_two_collisions.png"),
                iteration: 1,
                captured_at: chrono::Local::now(),
            })
            .unwrap();
        drop(sender);
        handle.join().expect("Worker thread panicked");
        let rows = crate::automation::results_edit::load_review_rows(dir.path()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].scores[1], [1314245, 1206537, 1103897]);
        assert_eq!(rows[0].recovery, "ok");
        let raw = std::fs::read_to_string(dir.path().join("rehearsal_data.csv")).unwrap();
        let want: Vec<String> = rows[0].scores.iter().flatten().map(|v| v.to_string()).collect();
        assert_eq!(raw.trim(), want.join(","));
    }

    /// A screenshot that cannot be read still gets its row, flagged for review
    /// (#21: such rows used to vanish and the run looked fine).
    #[test]
    fn unreadable_screenshot_is_recorded_as_flagged() {
        use crate::automation::config::RelativeRect;

        let dir = tempdir().unwrap();
        let csv_path = dir.path().join("results.csv");
        init_csv(&csv_path).unwrap();
        let landscape = dir.path().join("landscape.png");
        image::RgbaImage::new(1280, 720).save(&landscape).unwrap();
        let (sender, receiver) = create_work_queue();
        for (i, path) in [landscape, dir.path().join("missing.png")].into_iter().enumerate() {
            sender.send(OcrWorkItem::new(path, i as u32 + 1)).unwrap();
        }
        drop(sender);
        let region = [RelativeRect { x: 0.0, y: 0.1, width: 1.0, height: 0.022 }; 3];
        run_ocr_worker(receiver, csv_path, OcrRegions { score: region, total: region });
        let rows = crate::automation::results_edit::load_review_rows(dir.path()).unwrap();
        let got: Vec<_> = rows.iter().map(|r| (r.iteration, r.scores, r.recovery.as_str())).collect();
        assert_eq!(got, [(1, [[0; 3]; 3], "flagged"), (2, [[0; 3]; 3], "flagged")]);
        let raw = std::fs::read_to_string(dir.path().join("rehearsal_data.csv")).unwrap();
        assert_eq!(raw.lines().count(), 2);
    }
}
