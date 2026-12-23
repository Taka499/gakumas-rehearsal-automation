//! Apply human-adjudicated score corrections (`ml/ocr_model/label_overrides.csv`)
//! to past sessions' result CSVs (docs/EXECPLAN_CUSTOM_OCR_MODEL.md, D7/D8, M5).
//!
//! The overrides file is written by the training tooling
//! (`python -m ocrmodel.disagreements apply`): header exactly
//! `session,screenshot,stage,c1,c2,c3`, one row per corrected stage, keyed by
//! session folder name, screenshot file name and 1-based stage — never absolute
//! paths. Parsing here is as strict as the Python parser: a malformed file is
//! refused whole, never half-applied.
//!
//! Applying an override to a row (pure, [`apply_to_rows`]):
//! - values differ → the stage gets the override values and the row becomes
//!   `manual` (a human corrected it, `docs/adr/0007`);
//! - values already equal and the row is `flagged`/`repaired` → the row becomes
//!   `verified` (a human confirmed the recorded value);
//! - a flagged row with a zero in a stage no override covers stays `flagged` in
//!   both cases (`ReviewRow::has_unconfirmed_zero`);
//! - otherwise the row is left alone, so pressing the button twice changes nothing.
//!
//! [`apply_to_sessions`] is the I/O wrapper: it loads each named session with
//! `results_edit::load_review_rows`, applies, and saves changed sessions with
//! `save_review_rows` (both CSVs rewritten together, `docs/adr/0009`). The
//! caller regenerates charts for the returned sessions.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use super::results_edit::{
    count_result_records, load_review_rows, raw_state, save_review_rows, RawState, ReviewRow,
    RECOVERY_MANUAL, RECOVERY_VERIFIED,
};

/// The exact header the tooling writes.
pub const OVERRIDE_HEADER: &str = "session,screenshot,stage,c1,c2,c3";

/// One corrected stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Override {
    pub session: String,
    pub screenshot: String,
    /// 1..=3
    pub stage: usize,
    pub scores: [u32; 3],
}

/// A session or screenshot key must be a single plain file-name component, so
/// a hand-edited key can never reach outside the output folder.
fn is_plain_name(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':'])
}

/// Parses the overrides file strictly: exact header, six fields per line, stage
/// 1..3, non-negative integer scores, plain-name keys, no duplicate
/// (session, screenshot, stage).
pub fn parse_overrides(text: &str) -> Result<Vec<Override>> {
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("").trim_start_matches('\u{feff}').trim_end();
    if header != OVERRIDE_HEADER {
        bail!("header must be exactly {OVERRIDE_HEADER:?}, got {header:?}");
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (i, line) in lines.enumerate() {
        let n = i + 2;
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        if f.len() != 6 {
            bail!("line {n}: expected 6 fields, got {}", f.len());
        }
        let (session, screenshot) = (f[0].trim(), f[1].trim());
        if !is_plain_name(session) || !is_plain_name(screenshot) {
            bail!("line {n}: session {session:?} / screenshot {screenshot:?} must be plain file names");
        }
        let stage: usize = match f[2].trim().parse() {
            Ok(s @ 1..=3) => s,
            _ => bail!("line {n}: stage {:?} is not 1..3", f[2]),
        };
        let mut scores = [0u32; 3];
        for c in 0..3 {
            scores[c] = f[3 + c]
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("line {n}: score {:?} is not a non-negative integer", f[3 + c]))?;
        }
        if !seen.insert((session.to_string(), screenshot.to_string(), stage)) {
            bail!("line {n}: duplicate entry for {session}/{screenshot} stage {stage}");
        }
        out.push(Override { session: session.to_string(), screenshot: screenshot.to_string(), stage, scores });
    }
    Ok(out)
}

/// The file name of a screenshot path as stored in `results.csv` (absolute,
/// usually with backslashes; tolerate either separator).
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// What [`apply_to_rows`] did to one session's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowsOutcome {
    /// Rows whose values or recovery changed.
    pub changed: usize,
    /// Overrides whose screenshot matches no row.
    pub unmatched: usize,
    /// Overrides whose screenshot matches more than one row (ambiguous; skipped).
    pub ambiguous: usize,
}

/// Applies one session's overrides to its rows in place (see the module doc).
pub fn apply_to_rows(rows: &mut [ReviewRow], overrides: &[&Override]) -> RowsOutcome {
    let mut by_shot: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        by_shot.entry(file_name(&r.screenshot)).or_default().push(i);
    }
    let mut out = RowsOutcome::default();
    let mut per_row: BTreeMap<usize, Vec<&Override>> = BTreeMap::new();
    for o in overrides {
        match by_shot.get(o.screenshot.as_str()).map(Vec::as_slice) {
            None => out.unmatched += 1,
            Some([i]) => per_row.entry(*i).or_default().push(o),
            Some(_) => out.ambiguous += 1,
        }
    }
    for (i, os) in per_row {
        let row = &mut rows[i];
        let mut values_changed = false;
        let adjudicated: Vec<usize> = os.iter().map(|o| o.stage - 1).collect();
        for o in os {
            if row.scores[o.stage - 1] != o.scores {
                row.scores[o.stage - 1] = o.scores;
                values_changed = true;
            }
        }
        // The row changes when values moved, or when its recovery does. A flagged
        // row with a zero in a stage no override settles stays flagged.
        let recovery = if row.has_unconfirmed_zero(&adjudicated) {
            None
        } else if values_changed {
            Some(RECOVERY_MANUAL)
        } else if matches!(row.recovery.as_str(), "flagged" | "repaired") {
            Some(RECOVERY_VERIFIED)
        } else {
            None
        };
        if let Some(rec) = recovery {
            row.recovery = rec.to_string();
        }
        if values_changed || recovery.is_some() {
            out.changed += 1;
        }
    }
    out
}

/// What [`apply_to_sessions`] did overall.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    /// Rows changed, summed over sessions.
    pub rows_changed: usize,
    /// Session folders that were rewritten (regenerate their charts).
    pub sessions_changed: Vec<PathBuf>,
    /// Sessions named in the file but absent under the output folder.
    pub missing_sessions: usize,
    /// Overrides whose screenshot matched no row of an existing session.
    pub unmatched: usize,
    /// Overrides whose screenshot matched several rows (skipped).
    pub ambiguous: usize,
    /// Sessions whose `rehearsal_data.csv` disagreed with `results.csv` and was
    /// rewritten (e.g. an earlier save failed between the two files).
    pub resynced: usize,
    /// Every existing session the file names (charts are retried for these
    /// when out of date).
    pub sessions_seen: Vec<PathBuf>,
    /// Sessions that could not be loaded or saved, or were refused, with the reason.
    pub failures: Vec<String>,
}

/// Applies `overrides` to every session they name under `output_dir`.
pub fn apply_to_sessions(output_dir: &Path, overrides: &[Override]) -> ApplyReport {
    let mut by_session: BTreeMap<&str, Vec<&Override>> = BTreeMap::new();
    for o in overrides {
        by_session.entry(o.session.as_str()).or_default().push(o);
    }
    let mut report = ApplyReport::default();
    for (session, os) in by_session {
        let dir = output_dir.join(session);
        if !dir.join("results.csv").is_file() {
            report.missing_sessions += 1;
            continue;
        }
        report.sessions_seen.push(dir.clone());
        let loaded = load_review_rows(&dir).and_then(|rows| Ok((count_result_records(&dir)?, rows)));
        let mut rows = match loaded {
            Ok((records, rows)) if records == rows.len() => rows,
            Ok((records, rows)) => {
                // Saving would rewrite both files from the readable rows only and
                // silently delete the rest: refuse the whole session instead.
                report.failures.push(format!(
                    "{session}: {} of {records} results.csv rows are unreadable; session not modified",
                    records - rows.len()
                ));
                continue;
            }
            Err(e) => {
                report.failures.push(format!("{session}: {e:#}"));
                continue;
            }
        };
        let raw = raw_state(&dir, &rows);
        if raw == RawState::Mismatch {
            report.failures.push(format!(
                "{session}: rehearsal_data.csv is missing or has a different row count than results.csv; session not modified"
            ));
            continue;
        }
        let raw_in_sync = raw == RawState::InSync;
        let outcome = apply_to_rows(&mut rows, &os);
        report.unmatched += outcome.unmatched;
        report.ambiguous += outcome.ambiguous;
        if outcome.changed == 0 && raw_in_sync {
            continue;
        }
        match save_review_rows(&dir, &rows) {
            Ok(()) => {
                report.rows_changed += outcome.changed;
                if !raw_in_sync {
                    report.resynced += 1;
                }
                report.sessions_changed.push(dir);
            }
            Err(e) => report.failures.push(format!("{session}: {e:#}")),
        }
    }
    report
}

/// The default overrides file for a build running from the repository's
/// `target/release` (or `target/debug`): `<exe>/../../ml/ocr_model/label_overrides.csv`.
pub fn default_overrides_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join("..").join("..").join("ml").join("ocr_model").join("label_overrides.csv")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "session,screenshot,stage,c1,c2,c3\n";

    fn row(shot: &str, scores: [[u32; 3]; 3], rec: &str) -> ReviewRow {
        ReviewRow {
            iteration: 1,
            timestamp: "2026-06-19T00:50:44".into(),
            screenshot: format!(r"C:\x\output\S\screenshots\{shot}"),
            scores,
            recovery: rec.into(),
        }
    }

    fn ov(shot: &str, stage: usize, scores: [u32; 3]) -> Override {
        Override { session: "S".into(), screenshot: shot.into(), stage, scores }
    }

    const V: [[u32; 3]; 3] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]];

    #[test]
    fn parses_valid_file() {
        let got = parse_overrides(&format!("{HEADER}S,001.png,2,10,0,30\n\n")).unwrap();
        assert_eq!(got, vec![ov("001.png", 2, [10, 0, 30])]);
    }

    #[test]
    fn rejects_malformed_files() {
        for (text, why) in [
            ("session,screenshot,stage,c1,c2\nS,a,1,1,2,3\n".to_string(), "header"),
            (format!("{HEADER}S,a,4,1,2,3\n"), "stage"),
            (format!("{HEADER}S,a,1,1,2\n"), "fields"),
            (format!("{HEADER}S,a,1,1,-2,3\n"), "negative"),
            (format!("{HEADER}S,a,1,1,2,3\nS,a,1,4,5,6\n"), "duplicate"),
            (format!("{HEADER},a,1,1,2,3\n"), "empty session"),
            (format!("{HEADER}..,a,1,1,2,3\n"), "parent session"),
            (format!("{HEADER}..\\other,a,1,1,2,3\n"), "traversal"),
            (format!("{HEADER}C:,a,1,1,2,3\n"), "drive"),
            (format!("{HEADER}S,sub/a.png,1,1,2,3\n"), "screenshot path"),
        ] {
            assert!(parse_overrides(&text).is_err(), "{why} accepted");
        }
    }

    #[test]
    fn changed_values_become_manual() {
        let mut rows = vec![row("001.png", V, "ok")];
        let o = ov("001.png", 2, [4, 50, 6]);
        let out = apply_to_rows(&mut rows, &[&o]);
        assert_eq!(out.changed, 1);
        assert_eq!(rows[0].scores, [[1, 2, 3], [4, 50, 6], [7, 8, 9]]);
        assert_eq!(rows[0].recovery, "manual");
    }

    #[test]
    fn unread_row_stays_flagged_until_every_stage_has_scores() {
        let mut rows = vec![row("001.png", [[0; 3]; 3], "flagged")];
        let stage = |stage| Override { session: "s".into(), screenshot: "001.png".into(), stage, scores: [7, 8, 9] };
        assert_eq!(apply_to_rows(&mut rows, &[&stage(1)]).changed, 1);
        assert_eq!(rows[0].recovery, "flagged");
        assert_eq!(apply_to_rows(&mut rows, &[&stage(1)]).changed, 0, "idempotent");
        assert_eq!(rows[0].recovery, "flagged");
        assert_eq!(apply_to_rows(&mut rows, &[&stage(2), &stage(3)]).changed, 1);
        assert_eq!(rows[0].recovery, "manual");
        // Partly typed in the review window: the other stages' zeros still count.
        let mut rows = vec![row("001.png", [[1, 0, 0], [2, 0, 0], [3, 0, 0]], "flagged")];
        apply_to_rows(&mut rows, &[&stage(1)]);
        assert_eq!(rows[0].recovery, "flagged");
        // A zero the override itself sets is a real empty slot.
        let mut rows = vec![row("001.png", [[0; 3], [4, 5, 6], [7, 8, 9]], "flagged")];
        apply_to_rows(&mut rows, &[&Override { scores: [7, 8, 0], ..stage(1) }]);
        assert_eq!(rows[0].recovery, "manual");
    }

    #[test]
    fn confirmed_flagged_value_becomes_verified_without_value_change() {
        for rec in ["flagged", "repaired"] {
            let mut rows = vec![row("001.png", V, rec)];
            let o = ov("001.png", 1, [1, 2, 3]);
            assert_eq!(apply_to_rows(&mut rows, &[&o]).changed, 1);
            assert_eq!((rows[0].scores, rows[0].recovery.as_str()), (V, "verified"));
        }
    }

    #[test]
    fn second_apply_changes_nothing() {
        let mut rows = vec![row("001.png", V, "flagged"), row("002.png", V, "ok")];
        let a = ov("001.png", 1, [1, 2, 3]);
        let b = ov("002.png", 3, [7, 8, 90]);
        assert_eq!(apply_to_rows(&mut rows, &[&a, &b]).changed, 2);
        let snapshot = rows.clone();
        assert_eq!(apply_to_rows(&mut rows, &[&a, &b]).changed, 0);
        assert_eq!(rows, snapshot);
    }

    #[test]
    fn equal_values_leave_ok_manual_verified_rows_alone() {
        for rec in ["ok", "manual", "verified"] {
            let mut rows = vec![row("001.png", V, rec)];
            let o = ov("001.png", 1, [1, 2, 3]);
            assert_eq!(apply_to_rows(&mut rows, &[&o]).changed, 0, "{rec}");
            assert_eq!(rows[0].recovery, rec);
        }
    }

    #[test]
    fn several_stages_of_one_row_count_once() {
        let mut rows = vec![row("001.png", V, "flagged")];
        let a = ov("001.png", 1, [1, 2, 30]);
        let b = ov("001.png", 3, [7, 8, 90]);
        assert_eq!(apply_to_rows(&mut rows, &[&a, &b]).changed, 1);
        assert_eq!(rows[0].scores, [[1, 2, 30], [4, 5, 6], [7, 8, 90]]);
        assert_eq!(rows[0].recovery, "manual");
    }

    #[test]
    fn unmatched_and_ambiguous_screenshots_are_skipped() {
        let mut rows = vec![row("001.png", V, "ok"), row("002.png", V, "ok"), row("002.png", V, "ok")];
        let missing = ov("999.png", 1, [0, 0, 0]);
        let dup = ov("002.png", 1, [9, 9, 9]);
        let out = apply_to_rows(&mut rows, &[&missing, &dup]);
        assert_eq!(out, RowsOutcome { changed: 0, unmatched: 1, ambiguous: 1 });
        assert!(rows.iter().all(|r| r.scores == V));
    }

    #[test]
    fn matches_forward_slash_paths_too() {
        let mut rows = vec![row("001.png", V, "ok")];
        rows[0].screenshot = "C:/x/output/S/screenshots/001.png".into();
        let o = ov("001.png", 1, [9, 2, 3]);
        assert_eq!(apply_to_rows(&mut rows, &[&o]).changed, 1);
    }

    fn session_with(rows: &[ReviewRow]) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let s = tmp.path().join("S");
        std::fs::create_dir_all(&s).unwrap();
        save_review_rows(&s, rows).unwrap();
        (tmp, s)
    }

    #[test]
    fn session_with_unreadable_rows_is_refused_untouched() {
        let (tmp, s) = session_with(&[row("001.png", V, "ok")]);
        let csv = s.join("results.csv");
        let mut text = std::fs::read_to_string(&csv).unwrap();
        text.push_str("2,ts,C:\\x\\002.png,not,a,number,0,0,0,0,0,0,ok\n");
        std::fs::write(&csv, &text).unwrap();
        let report = apply_to_sessions(tmp.path(), &[ov("001.png", 1, [9, 9, 9])]);
        assert_eq!((report.rows_changed, report.failures.len()), (0, 1), "{report:?}");
        assert_eq!(std::fs::read_to_string(&csv).unwrap(), text);
    }

    #[test]
    fn stale_rehearsal_data_is_resynced_even_with_nothing_to_apply() {
        let (tmp, s) = session_with(&[row("001.png", V, "ok")]);
        std::fs::write(s.join("rehearsal_data.csv"), "0,0,0,0,0,0,0,0,0\n").unwrap();
        let report = apply_to_sessions(tmp.path(), &[ov("001.png", 1, [1, 2, 3])]);
        assert_eq!((report.rows_changed, report.resynced, report.sessions_changed.len()), (0, 1, 1));
        assert_eq!(raw_state(&s, &load_review_rows(&s).unwrap()), RawState::InSync);
        let again = apply_to_sessions(tmp.path(), &[ov("001.png", 1, [1, 2, 3])]);
        assert_eq!(again.sessions_changed.len(), 0);
    }

    #[test]
    fn extra_raw_rows_refuse_the_session_untouched() {
        let (tmp, s) = session_with(&[row("001.png", V, "ok")]);
        let raw = s.join("rehearsal_data.csv");
        let mut text = std::fs::read_to_string(&raw).unwrap();
        text.push_str("9,9,9,9,9,9,9,9,9
");
        std::fs::write(&raw, &text).unwrap();
        let report = apply_to_sessions(tmp.path(), &[ov("001.png", 1, [5, 5, 5])]);
        assert_eq!((report.rows_changed, report.failures.len()), (0, 1), "{report:?}");
        assert_eq!(std::fs::read_to_string(&raw).unwrap(), text);
        assert_eq!(load_review_rows(&s).unwrap()[0].scores, V);
    }

    #[test]
    fn sessions_round_trip_through_both_csvs() {
        let tmp = tempfile::tempdir().unwrap();
        let s = tmp.path().join("S");
        std::fs::create_dir_all(&s).unwrap();
        let rows = vec![row("001.png", V, "flagged"), row("002.png", V, "ok")];
        save_review_rows(&s, &rows).unwrap();
        let overrides = vec![
            ov("001.png", 2, [4, 5, 60]),
            Override { session: "GONE".into(), screenshot: "x.png".into(), stage: 1, scores: [1, 1, 1] },
        ];
        let report = apply_to_sessions(tmp.path(), &overrides);
        assert_eq!((report.rows_changed, report.missing_sessions, report.failures.len()), (1, 1, 0));
        assert_eq!(report.sessions_changed, vec![s.clone()]);
        let back = load_review_rows(&s).unwrap();
        assert_eq!((back[0].scores[1], back[0].recovery.as_str()), ([4, 5, 60], "manual"));
        let raw = std::fs::read_to_string(s.join("rehearsal_data.csv")).unwrap();
        assert!(raw.lines().next().unwrap().contains("60"), "rehearsal_data.csv not rewritten: {raw}");
        let again = apply_to_sessions(tmp.path(), &overrides);
        assert_eq!((again.rows_changed, again.sessions_changed.len()), (0, 0));
    }
}

/// Dry run against the real data, on copies: `GAKUMAS_NO_MANIFEST=1 cargo test
/// label_overrides_dry_run -- --ignored --nocapture`. Copies the two CSVs of every
/// session named in the repository's overrides file from `target/release/output`
/// into a temp folder, applies, prints the report, checks a second apply is a no-op.
#[cfg(test)]
mod dry_run {
    use super::*;

    #[test]
    #[ignore]
    fn label_overrides_dry_run() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(repo.join("ml/ocr_model/label_overrides.csv")).unwrap();
        let overrides = parse_overrides(&text).unwrap();
        let src = repo.join("target/release/output");
        let tmp = tempfile::tempdir().unwrap();
        let sessions: HashSet<&str> = overrides.iter().map(|o| o.session.as_str()).collect();
        let mut before = HashMap::new();
        for s in &sessions {
            let (from, to) = (src.join(s), tmp.path().join(s));
            if !from.join("results.csv").is_file() {
                continue;
            }
            std::fs::create_dir_all(&to).unwrap();
            for f in ["results.csv", "rehearsal_data.csv"] {
                std::fs::copy(from.join(f), to.join(f)).unwrap();
            }
            before.insert(s.to_string(), load_review_rows(&to).unwrap());
        }
        let report = apply_to_sessions(tmp.path(), &overrides);
        eprintln!("{} overrides, {} sessions: {report:?}", overrides.len(), sessions.len());
        let mut recov: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (s, old) in &before {
            let new = load_review_rows(&tmp.path().join(s)).unwrap();
            assert_eq!(old.len(), new.len());
            for (a, b) in old.iter().zip(&new) {
                if a != b {
                    *recov.entry((a.recovery.clone(), b.recovery.clone())).or_default() += 1;
                }
            }
        }
        eprintln!("recovery transitions: {recov:?}");
        assert!(report.failures.is_empty());
        let again = apply_to_sessions(tmp.path(), &overrides);
        assert_eq!(again.rows_changed, 0, "second apply changed rows");
    }
}
