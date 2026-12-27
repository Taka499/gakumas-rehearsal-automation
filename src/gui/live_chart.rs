//! Cache for the live score-distribution figure (nine-box plot + stats table).
//!
//! Owns everything that describes one rendered live figure — the uploaded egui
//! texture, the statistics behind the table, the included/excluded row counts,
//! and the change-detection state — so the pieces can never drift apart. The
//! GUI calls [`LiveChartCache::update`] once per frame; it re-renders only when
//! the live buffer grew or [`LiveChartCache::invalidate`] was called.

use std::path::{Path, PathBuf};

use eframe::egui::{self, TextureHandle};

use crate::analysis::charts::ColumnIcons;
use crate::analysis::statistics::DataSetStats;
use crate::ocr::support_bonus::SessionBonus;

/// Cached live distribution figure. Lives on `GuiApp` (not `GuiState`) because
/// `TextureHandle` is not `Debug`.
pub struct LiveChartCache {
    /// Cached figure texture, rebuilt while a run is in progress.
    tex: Option<TextureHandle>,
    /// Live-buffer row count the cached texture was rendered from; used to
    /// re-render the figure only when new iteration data has arrived.
    rendered_count: usize,
    /// Latest per-column statistics for the live table (parallel to `tex`).
    stats: Option<DataSetStats>,
    /// The runs behind `stats`, for the share card's histogram.
    included: Vec<[[u32; 3]; 3]>,
    /// Flagged-excluded count for the figure's heading.
    excluded: usize,
    /// Forces a re-render on the next frame even if the buffer row count is
    /// unchanged. Set after a review save so manual corrections / verifications
    /// (which can change values or flags without changing the row count) are
    /// reflected.
    dirty: bool,
    /// Portraits cropped from the current session's `start_page.png`, used as
    /// column labels; `None` when that session has no saved start page (text
    /// labels are drawn instead). Reloaded when the session changes or when the
    /// file appears after a run started.
    icons: Option<ColumnIcons>,
    /// Session folder `icons` was loaded from.
    icons_session: Option<PathBuf>,
}

impl LiveChartCache {
    pub fn new() -> Self {
        Self {
            tex: None,
            rendered_count: 0,
            stats: None,
            included: Vec::new(),
            excluded: 0,
            dirty: false,
            icons: None,
            icons_session: None,
        }
    }

    /// Ensure `icons` reflects `session`'s start page (the GUI passes the session
    /// the figure is seeded from: the running one, or the newest on launch).
    /// Cheap: runs only on a re-render (new data / invalidate), and only touches
    /// disk when the session changed or no portraits are loaded yet.
    fn refresh_icons(&mut self, session: Option<&Path>) {
        let session = session.map(Path::to_path_buf);
        if session != self.icons_session || self.icons.is_none() {
            self.icons = session.as_deref().and_then(|dir| {
                let regions = crate::automation::config::get_config().icon_regions;
                crate::automation::lineup::column_icons_for_session(
                    dir,
                    &regions,
                    crate::analysis::charts::LIVE_ICON_HEIGHT,
                )
            });
            self.icons_session = session;
        }
    }

    /// Re-render the live distribution figure (and the statistics behind the
    /// table) when `enabled` and new iteration data has arrived since the last
    /// render. Runs whether or not a run is in progress, so the empty figure is
    /// already visible the moment the user enables it (or on launch when the
    /// preference is on). Flagged rows are excluded from the statistics (kept
    /// in the buffer but not plotted) until verified. Cheap on idle frames
    /// thanks to the row-count guard; only re-renders on a new data point.
    pub fn update(&mut self, ctx: &egui::Context, enabled: bool, session: Option<&Path>) {
        if !enabled {
            return;
        }

        let count = crate::automation::runner::live_score_count();
        if !self.dirty && count == self.rendered_count && self.tex.is_some() {
            return; // No new data and not force-invalidated since the last render.
        }

        let rows = crate::automation::runner::get_live_scores();
        let included: Vec<[[u32; 3]; 3]> = rows
            .iter()
            .filter(|r| !r.flagged)
            .map(|r| r.scores)
            .collect();
        let excluded = rows.len() - included.len();
        let stats = DataSetStats::from_score_rows(&included);
        self.refresh_icons(session);

        match crate::analysis::charts::render_live_box_plot_rgba(&stats, self.icons.as_ref()) {
            Ok((w, h, rgba)) => {
                let color =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                // Mipmaps keep the figure's text and lines clean when a small
                // window shrinks it to a fraction of its size.
                let options = egui::TextureOptions::LINEAR
                    .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                let tex = ctx.load_texture("live_box_plot", color, options);
                self.tex = Some(tex);
                self.included = included;
                self.excluded = excluded;
                self.stats = Some(stats);
                self.rendered_count = count;
                self.dirty = false;
            }
            Err(e) => {
                crate::log(&format!("Live distribution: render failed ({})", e));
            }
        }
    }

    /// Force a re-render on the next `update` call even if the live-buffer row
    /// count is unchanged (e.g. after a review save rewrote values/flags).
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn texture(&self) -> Option<&TextureHandle> {
        self.tex.as_ref()
    }

    /// Portraits behind the current figure (for the native-resolution copy).
    pub fn icons(&self) -> Option<&ColumnIcons> {
        self.icons.as_ref()
    }

    /// Support bonus of the session behind the current figure. Reads its start
    /// pages from disk, so only for an action such as a copy.
    pub fn support_bonus(&self) -> Option<SessionBonus> {
        self.icons_session.as_deref().and_then(crate::automation::lineup::session_bonus)
    }

    pub fn stats(&self) -> Option<&DataSetStats> {
        self.stats.as_ref()
    }

    /// The included runs' scores in column `k` (0 = S1C1 … 8 = S3C3).
    pub fn column_scores(&self, k: usize) -> Vec<u32> {
        self.included.iter().map(|run| run[k / 3][k % 3]).collect()
    }

    /// (included, flagged-excluded) row counts of the current figure.
    pub fn counts(&self) -> (usize, usize) {
        (self.included.len(), self.excluded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_scores_are_those_the_statistics_come_from() {
        let mut cache = LiveChartCache::new();
        cache.included = vec![
            [[11, 12, 13], [21, 22, 23], [31, 32, 33]],
            [[14, 15, 16], [24, 25, 26], [34, 35, 36]],
        ];
        let stats = DataSetStats::from_score_rows(&cache.included);
        for (k, column) in stats.columns.iter().enumerate() {
            let scores = cache.column_scores(k);
            assert_eq!(scores.len(), 2);
            assert_eq!((scores[0], scores[1]), (column.min, column.max), "column {k}");
        }
    }
}
