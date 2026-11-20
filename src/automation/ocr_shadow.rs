//! Developer-mode shadow comparison: the model engine is primary, Tesseract
//! runs alongside on the same screenshot, and every stage where the two
//! disagree is appended to `<session>/ocr_shadow.csv` for human adjudication
//! (docs/EXECPLAN_CUSTOM_OCR_MODEL.md, M6). Removed with Tesseract in M7.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

use crate::ocr::{Recovery, StageReadout};

/// The `ocr_shadow.csv` header.
pub const SHADOW_HEADER: &str =
    "iteration,screenshot,stage,model_c1,model_c2,model_c3,model_flag,tess_c1,tess_c2,tess_c3,tess_flag";

fn flag_str(r: Recovery) -> &'static str {
    match r {
        Recovery::Ok => "ok",
        Recovery::Repaired => "repaired",
        Recovery::Flagged => "flagged",
    }
}

/// CSV lines (no newline) for each stage whose scores differ between the two
/// engines. Stage numbers are 1-based; `screenshot` is the file name.
pub fn disagreement_lines(iteration: u32, screenshot: &str, model: &StageReadout, tess: &StageReadout) -> Vec<String> {
    (0..3)
        .filter(|&s| model.scores[s] != tess.scores[s])
        .map(|s| {
            let (m, t) = (model.scores[s], tess.scores[s]);
            format!(
                "{iteration},{screenshot},{},{},{},{},{},{},{},{},{}",
                s + 1,
                m[0], m[1], m[2], flag_str(model.flags[s]),
                t[0], t[1], t[2], flag_str(tess.flags[s]),
            )
        })
        .collect()
}

/// Appends `lines` to `path`, writing the header first when the file is new or
/// empty (an earlier first write that failed can leave an empty file).
pub fn append_lines(path: &Path, lines: &[String]) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let new = std::fs::metadata(path).map_or(true, |m| m.len() == 0);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    let mut out = String::new();
    if new {
        out.push_str(SHADOW_HEADER);
        out.push('\n');
    }
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    f.write_all(out.as_bytes()).with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readout(scores: [[u32; 3]; 3], flags: [Recovery; 3]) -> StageReadout {
        StageReadout { scores, totals: [None; 3], bonuses: [None; 3], flags }
    }

    const S: [[u32; 3]; 3] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]];

    #[test]
    fn agreement_writes_nothing_even_if_flags_differ() {
        let m = readout(S, [Recovery::Ok; 3]);
        let t = readout(S, [Recovery::Flagged; 3]);
        assert!(disagreement_lines(1, "001.png", &m, &t).is_empty());
    }

    #[test]
    fn one_line_per_disagreeing_stage() {
        let m = readout(S, [Recovery::Ok; 3]);
        let mut ts = S;
        ts[1] = [4, 50, 6];
        let t = readout(ts, [Recovery::Ok, Recovery::Repaired, Recovery::Ok]);
        assert_eq!(disagreement_lines(7, "007.png", &m, &t), vec!["7,007.png,2,4,5,6,ok,4,50,6,repaired"]);
    }

    #[test]
    fn header_written_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("ocr_shadow.csv");
        append_lines(&p, &[]).unwrap();
        assert!(!p.exists(), "empty append must not create the file");
        std::fs::write(&p, "").unwrap(); // left by a failed first write
        append_lines(&p, &["a".into()]).unwrap();
        append_lines(&p, &["b".into()]).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), format!("{SHADOW_HEADER}\na\nb\n"));
    }
}
