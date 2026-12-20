//! Where the live panel's figure and statistics table go.
//!
//! The table is always whole: the figure gives up height to it, and below the
//! size where the table's font is at its largest, figure and table shrink
//! together. Nothing scrolls. Each table column sits under its box, because both
//! take their position from `charts::column_x_range`.

use eframe::egui::{Pos2, Rangef, Rect, Vec2};

use crate::analysis::charts::column_x_range;

/// Rows of the statistics table: the column names and six metrics.
pub const TABLE_ROWS: usize = 7;
/// Largest table font, in points.
const MAX_FONT: f32 = 16.0;
/// Row height, as a multiple of the font size.
const ROW_PER_FONT: f32 = 1.5;
/// Smallest column width, as a multiple of the font size: the widest value
/// (`1199k`) takes 3, and the rest keeps neighbours apart.
const COLUMN_PER_FONT: f32 = 3.5;
/// Space between the figure and the table, in points.
const GAP: f32 = 6.0;

/// The panel's layout, in screen points.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveLayout {
    pub figure: Rect,
    pub table: Rect,
    /// Screen points per figure pixel.
    pub scale: f32,
    /// Table font size.
    pub font: f32,
}

impl LiveLayout {
    /// Horizontal extent of score column `k` (0 = S1C1 … 8 = S3C3).
    pub fn column(&self, k: usize) -> Rangef {
        let (left, right) = column_x_range(k);
        Rangef::new(
            self.figure.left() + left * self.scale,
            self.figure.left() + right * self.scale,
        )
    }

    /// Table cell of `row` in the score column `k`, or in the row-name column.
    pub fn cell(&self, row: usize, k: Option<usize>) -> Rect {
        let x = match k {
            Some(k) => self.column(k),
            None => Rangef::new(self.table.left(), self.column(0).min),
        };
        Rect::from_x_y_ranges(x, self.row(row).y_range())
    }

    /// The whole of table row `row`.
    pub fn row(&self, row: usize) -> Rect {
        let h = self.table.height() / TABLE_ROWS as f32;
        Rect::from_min_size(
            Pos2::new(self.table.left(), self.table.top() + row as f32 * h),
            Vec2::new(self.table.width(), h),
        )
    }
}

/// Fits a figure of `figure_px` pixels and its table into `avail`.
pub fn layout_live_panel(avail: Rect, figure_px: Vec2) -> LiveLayout {
    let (left, right) = column_x_range(0);
    // The font follows the column width until it reaches its largest size.
    let font_per_scale = (right - left) / COLUMN_PER_FONT;
    let table_per_font = TABLE_ROWS as f32 * ROW_PER_FONT;
    let height = (avail.height() - GAP).max(0.0);
    // Height used is figure·s + table(s), where table(s) grows with s and then
    // stays at its largest, so the scale that fills it is the larger solution.
    let fill_height = (height / (figure_px.y + table_per_font * font_per_scale))
        .max((height - table_per_font * MAX_FONT) / figure_px.y);
    let scale = (avail.width() / figure_px.x).min(fill_height).max(0.0);
    let font = (font_per_scale * scale).min(MAX_FONT);

    let size = figure_px * scale;
    let figure = Rect::from_min_size(
        Pos2::new(avail.center().x - size.x / 2.0, avail.top()),
        size,
    );
    let table = Rect::from_min_size(
        Pos2::new(figure.left(), figure.bottom() + GAP),
        Vec2::new(size.x, table_per_font * font),
    );
    LiveLayout { figure, table, scale, font }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIGURE: Vec2 = Vec2::new(1200.0, 670.0);

    fn at(w: f32, h: f32) -> (Rect, LiveLayout) {
        let avail = Rect::from_min_size(Pos2::new(500.0, 90.0), Vec2::new(w, h));
        (avail, layout_live_panel(avail, FIGURE))
    }

    #[test]
    fn table_is_whole_at_every_panel_shape() {
        for w in (240..=2400).step_by(40) {
            for h in (100..=1600).step_by(20) {
                let (avail, l) = at(w as f32, h as f32);
                let grown = avail.expand(0.01);
                assert!(grown.contains_rect(l.figure), "{w}x{h}: figure {:?}", l.figure);
                assert!(grown.contains_rect(l.table), "{w}x{h}: table {:?}", l.table);
                assert!(l.figure.bottom() <= l.table.top(), "{w}x{h}: overlap");
                assert!(l.scale > 0.0, "{w}x{h}: figure vanished");
                assert!((l.figure.aspect_ratio() - FIGURE.x / FIGURE.y).abs() < 0.01);
            }
        }
    }

    #[test]
    fn panel_is_filled_in_the_tighter_direction() {
        for (w, h) in [(744.0, 1200.0), (744.0, 345.0), (2000.0, 500.0), (364.0, 345.0)] {
            let (avail, l) = at(w, h);
            let fills = (l.figure.width() - avail.width()).abs() < 0.1
                || (l.table.bottom() - avail.bottom()).abs() < 0.1;
            assert!(fills, "{w}x{h} leaves room both ways: {l:?}");
        }
    }

    #[test]
    fn table_font_is_full_size_when_there_is_room_and_fits_its_column_when_not() {
        assert_eq!(at(744.0, 1200.0).1.font, MAX_FONT);
        assert_eq!(at(3000.0, 2000.0).1.font, MAX_FONT);
        for (w, h) in [(364.0, 345.0), (244.0, 900.0), (744.0, 200.0)] {
            let (_, l) = at(w, h);
            assert!(l.font < MAX_FONT);
            assert!((l.column(0).span() / l.font - COLUMN_PER_FONT).abs() < 0.01);
        }
    }

    #[test]
    fn cells_tile_the_table_under_their_boxes() {
        let (_, l) = at(744.0, 600.0);
        assert_eq!(l.cell(0, None).left(), l.table.left());
        assert_eq!(l.cell(0, None).right(), l.cell(0, Some(0)).left());
        for k in 0..8 {
            assert!((l.cell(3, Some(k)).right() - l.cell(3, Some(k + 1)).left()).abs() < 0.01);
        }
        for k in 0..9 {
            let (a, b) = column_x_range(k);
            let box_centre = l.figure.left() + (a + b) / 2.0 * l.scale;
            assert!((l.cell(6, Some(k)).center().x - box_centre).abs() < 0.01);
        }
        assert!((l.row(6).bottom() - l.table.bottom()).abs() < 0.01);
    }

    #[test]
    fn no_room_at_all_does_not_panic() {
        let (_, l) = at(0.0, 0.0);
        assert_eq!((l.scale, l.font), (0.0, 0.0));
    }
}
