//! Click a column of the live panel to copy its share card.
//!
//! A column is one object from its box down to its last table row: hovering any
//! part highlights all of it, and a click copies the card
//! (`analysis::card`). A copy mark on every column's label shows that this is
//! possible; the answer to a click is a ✓ in its place and a thumbnail of what is
//! now on the clipboard. Right-clicks are left to `copyable`, which copies the
//! whole figure.

use std::time::Instant;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use super::copyable::{draw_pill, fade_alpha};
use super::live_layout::LiveLayout;
use crate::analysis::charts::{LiveFigureGeometry, STAGE_COLORS};

/// Seconds the thumbnail stays before it fades: long enough to look at.
const HOLD: f32 = 2.0;
/// Widest thumbnail, in points.
const THUMB_W: f32 = 180.0;
/// Room kept for the failure pill, in points.
const FAILURE_W: f32 = 180.0;
/// Smallest copy mark, in points.
const MIN_MARK: f32 = 9.0;
const DONE_COLOR: Color32 = Color32::from_rgb(34, 139, 58);

/// The answer to the last click on a column.
pub struct CardCopy {
    column: usize,
    born: Instant,
    /// What was copied; `None` when it failed.
    thumb: Option<egui::TextureHandle>,
}

/// Adds the column interaction to a figure and table drawn by
/// `render::render_live_figure`. `copy` puts the card of a column (0 = S1C1 …
/// 8 = S3C3) on the clipboard and returns its pixels.
pub fn show(
    ui: &egui::Ui,
    figure: &egui::Response,
    layout: &LiveLayout,
    geometry: &LiveFigureGeometry,
    last: &mut Option<CardCopy>,
    copy: impl FnOnce(usize) -> anyhow::Result<(u32, u32, Vec<u8>)>,
) {
    // A second click area, not one over both: the figure's own response must keep
    // getting its right-clicks.
    let table = ui.interact(layout.table, ui.id().with("live_table"), Sense::click());

    let hovered = [figure, &table]
        .into_iter()
        .find_map(|r| r.hover_pos())
        .and_then(|pos| column_at(layout, pos));
    let clicked = [figure, &table]
        .into_iter()
        .find(|r| r.clicked())
        .and_then(|r| r.interact_pointer_pos())
        .and_then(|pos| column_at(layout, pos));

    if let Some(column) = clicked {
        let thumb = copy(column).map(|(w, h, rgba)| {
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            let options = egui::TextureOptions::LINEAR
                .with_mipmap_mode(Some(egui::TextureFilter::Linear));
            ui.ctx().load_texture("share_card", image, options)
        });
        if let Err(e) = &thumb {
            crate::log(&format!("GUI: share card copy failed: {:#}", e));
        }
        *last = Some(CardCopy { column, born: Instant::now(), thumb: thumb.ok() });
    }

    if let Some(k) = hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let rect = column_rect(layout, k);
        ui.painter().rect(
            rect,
            4.0,
            stage_color(k).gamma_multiply(0.14),
            Stroke::new(1.5, stage_color(k).gamma_multiply(0.9)),
        );
    }

    let alpha = last.as_ref().and_then(|c| fade_alpha(c.born.elapsed().as_secs_f32(), HOLD));
    if alpha.is_none() {
        *last = None;
    }
    for k in 0..9 {
        let done = last.as_ref().is_some_and(|c| c.column == k && c.thumb.is_some());
        draw_mark(ui.painter(), mark_rect(layout, geometry, k), k, hovered == Some(k), done);
    }
    if let (Some(answer), Some(alpha)) = (last, alpha) {
        draw_answer(ui, layout, geometry, answer, alpha);
        // Keep frames coming while it fades, even with no input.
        ui.ctx().request_repaint();
    }
}

/// Screen area of column `k`, from the top of the figure to the last table row.
fn column_rect(layout: &LiveLayout, k: usize) -> Rect {
    let y = egui::Rangef::new(layout.figure.top(), layout.table.bottom());
    Rect::from_x_y_ranges(layout.column(k), y)
}

/// The column under `pos`, if any; the figure's axis and the row names are none.
fn column_at(layout: &LiveLayout, pos: Pos2) -> Option<usize> {
    (0..9).find(|k| column_rect(layout, *k).contains(pos))
}

/// Centre for something `width` wide, on column `k` but inside the figure's sides.
fn centre_x(layout: &LiveLayout, k: usize, width: f32) -> f32 {
    let half = (width.min(layout.figure.width())) / 2.0;
    layout.column(k).center().clamp(layout.figure.left() + half, layout.figure.right() - half)
}

/// Screen area of column `k`'s copy mark.
fn mark_rect(layout: &LiveLayout, geometry: &LiveFigureGeometry, k: usize) -> Rect {
    let (x, y, side) = geometry.copy_mark(k);
    Rect::from_center_size(
        layout.figure.min + Vec2::new(x, y) * layout.scale,
        Vec2::splat((side * layout.scale).max(MIN_MARK)),
    )
}

fn stage_color(k: usize) -> Color32 {
    let c = STAGE_COLORS[k / 3];
    Color32::from_rgb(c.0, c.1, c.2)
}

/// Two overlapping squares, the usual sign for "copy"; a ✓ once copied. Painted,
/// not text, because the UI's font may lack the glyphs.
fn draw_mark(painter: &egui::Painter, rect: Rect, k: usize, hovered: bool, done: bool) {
    let side = rect.width();
    let (back, ink) = match (done, hovered) {
        (true, _) => (DONE_COLOR, Color32::WHITE),
        (false, true) => (stage_color(k), Color32::WHITE),
        (false, false) => (Color32::from_white_alpha(215), Color32::from_gray(110)),
    };
    let edge = Stroke::new(1.0, if done || hovered { back } else { Color32::from_gray(190) });
    painter.rect(rect, side * 0.22, back, edge);

    let at = |x: f32, y: f32| rect.min + Vec2::new(x, y) * side;
    if done {
        let tick = vec![at(0.24, 0.52), at(0.43, 0.71), at(0.77, 0.31)];
        painter.add(egui::Shape::line(tick, Stroke::new(side * 0.13, ink)));
        return;
    }
    let stroke = Stroke::new((side * 0.075).max(1.0), ink);
    let rounding = Rounding::same(side * 0.07);
    painter.rect_stroke(Rect::from_min_max(at(0.22, 0.22), at(0.60, 0.60)), rounding, stroke);
    painter.rect(Rect::from_min_max(at(0.40, 0.40), at(0.78, 0.78)), rounding, back, stroke);
}

/// The thumbnail of the copied card above its column's label, or the failure pill.
fn draw_answer(
    ui: &egui::Ui,
    layout: &LiveLayout,
    geometry: &LiveFigureGeometry,
    answer: &CardCopy,
    alpha: f32,
) {
    let mark = mark_rect(layout, geometry, answer.column);
    let Some(thumb) = &answer.thumb else {
        let x = centre_x(layout, answer.column, FAILURE_W);
        let centre = Pos2::new(x, layout.figure.center().y);
        draw_pill(ui, centre, "コピーに失敗しました", true, alpha);
        return;
    };

    let painter = ui.painter();
    let text = painter.layout_no_wrap(
        "コピーしました".to_owned(),
        egui::FontId::proportional(14.0),
        Color32::WHITE,
    );
    let pad = 8.0;
    let space = mark.top() - layout.figure.top() - text.size().y - pad * 4.0;
    let size = thumb.size_vec2();
    let size = size * (THUMB_W / size.x).min(space.max(40.0) / size.y);
    let frame = Vec2::new(size.x.max(text.size().x), size.y + pad + text.size().y)
        + Vec2::splat(pad * 2.0);
    let x = centre_x(layout, answer.column, frame.x);
    let frame = Align2::CENTER_BOTTOM.anchor_size(Pos2::new(x, mark.top() - pad), frame);

    painter.rect_filled(frame, 8.0, Color32::from_gray(40).gamma_multiply(0.95 * alpha));
    let image = Align2::CENTER_TOP.anchor_size(Pos2::new(x, frame.top() + pad), size);
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(thumb.id(), image, uv, Color32::WHITE.gamma_multiply(alpha));
    let text_at = Align2::CENTER_TOP.anchor_size(Pos2::new(x, image.bottom() + pad), text.size());
    painter.galley_with_override_text_color(
        text_at.min,
        text,
        Color32::WHITE.gamma_multiply(alpha),
    );
}

#[cfg(test)]
mod tests {
    use super::super::render;
    use super::*;
    use crate::analysis::charts::live_figure_geometry;
    use crate::analysis::statistics::DataSetStats;
    use egui::{Event, PointerButton};

    /// The live panel in a 1000 × 800 window, driven by pointer events.
    struct Panel {
        ctx: egui::Context,
        stats: DataSetStats,
        last: Option<CardCopy>,
        fail: bool,
    }

    struct Frame {
        layout: LiveLayout,
        copied: Option<usize>,
        figure_right_clicked: bool,
        cursor: egui::CursorIcon,
    }

    impl Panel {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let mut fonts = egui::FontDefinitions::default();
            render::add_table_fonts(&mut fonts);
            ctx.set_fonts(fonts);
            let stats = DataSetStats::from_score_rows(&[[[500_000; 3]; 3]; 5]);
            let mut panel = Self { ctx, stats, last: None, fail: false };
            panel.frame(vec![]);
            panel
        }

        fn frame(&mut self, events: Vec<Event>) -> Frame {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let geometry = live_figure_geometry(None);
            let px = Vec2::new(geometry.width as f32, geometry.height as f32);
            let (mut seen, mut copied) = (None, None);
            let out = self.ctx.clone().run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let live = Some((egui::TextureId::default(), px, &self.stats));
                    let (figure, layout) = render::render_live_figure(ui, live).unwrap();
                    show(ui, &figure, &layout, &geometry, &mut self.last, |k| {
                        copied = Some(k);
                        anyhow::ensure!(!self.fail, "clipboard is busy");
                        Ok((2, 2, vec![255; 16]))
                    });
                    seen = Some((layout, figure.secondary_clicked()));
                });
            });
            let (layout, figure_right_clicked) = seen.unwrap();
            Frame { layout, copied, figure_right_clicked, cursor: out.platform_output.cursor_icon }
        }

        fn click(&mut self, pos: Pos2, button: PointerButton) -> Frame {
            let event = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![event(true)]);
            self.frame(vec![event(false)])
        }
    }

    #[test]
    fn a_click_anywhere_on_a_column_copies_that_column() {
        let mut panel = Panel::new();
        let layout = panel.frame(vec![]).layout;
        for k in 0..9 {
            let x = layout.column(k).center();
            let figure = layout.figure;
            for pos in [
                Pos2::new(x, figure.top() + 5.0),
                Pos2::new(x, figure.bottom() - 10.0),
                Pos2::new(x, (figure.bottom() + layout.table.top()) / 2.0),
                layout.cell(0, Some(k)).center(),
                layout.cell(6, Some(k)).center(),
            ] {
                let frame = panel.click(pos, PointerButton::Primary);
                assert_eq!(frame.copied, Some(k), "click at {pos:?}");
                assert_eq!(frame.cursor, egui::CursorIcon::PointingHand, "at {pos:?}");
                let last = panel.last.as_ref().unwrap();
                assert!(last.column == k && last.thumb.is_some());
            }
        }
    }

    #[test]
    fn the_axis_and_the_row_names_belong_to_no_column() {
        let mut panel = Panel::new();
        let layout = panel.frame(vec![]).layout;
        for pos in [
            Pos2::new(layout.figure.left() + 10.0, layout.figure.center().y),
            layout.cell(3, None).center(),
            layout.table.right_bottom() + Vec2::new(0.0, 30.0),
        ] {
            let frame = panel.click(pos, PointerButton::Primary);
            assert_eq!(frame.copied, None, "click at {pos:?}");
            assert_eq!(frame.cursor, egui::CursorIcon::Default, "at {pos:?}");
        }
    }

    #[test]
    fn a_right_click_on_a_column_is_still_the_figures() {
        let mut panel = Panel::new();
        let layout = panel.frame(vec![]).layout;
        let pos = Pos2::new(layout.column(4).center(), layout.figure.center().y);
        let frame = panel.click(pos, PointerButton::Secondary);
        assert!(frame.figure_right_clicked);
        assert_eq!(frame.copied, None);
    }

    #[test]
    fn answers_stay_inside_the_figure() {
        let layout = Panel::new().frame(vec![]).layout;
        let figure = layout.figure;
        for k in 0..9 {
            let x = centre_x(&layout, k, 200.0);
            assert!(x - 100.0 >= figure.left() - 0.01 && x + 100.0 <= figure.right() + 0.01, "{k}");
        }
        assert_eq!(centre_x(&layout, 4, 200.0), layout.column(4).center());
        assert_eq!(centre_x(&layout, 0, 9_999.0), figure.center().x);
    }

    #[test]
    fn a_failed_copy_shows_no_tick() {
        let mut panel = Panel::new();
        panel.fail = true;
        let layout = panel.frame(vec![]).layout;
        panel.click(layout.cell(2, Some(1)).center(), PointerButton::Primary);
        assert!(panel.last.as_ref().is_some_and(|c| c.column == 1 && c.thumb.is_none()));
    }

    #[test]
    fn the_answer_goes_away() {
        let mut panel = Panel::new();
        let layout = panel.frame(vec![]).layout;
        panel.click(layout.cell(2, Some(1)).center(), PointerButton::Primary);
        let Some(earlier) = Instant::now().checked_sub(std::time::Duration::from_secs(4)) else {
            return; // the machine started less than 4 s ago
        };
        panel.last.as_mut().unwrap().born = earlier;
        panel.frame(vec![]);
        assert!(panel.last.is_none());
    }
}
