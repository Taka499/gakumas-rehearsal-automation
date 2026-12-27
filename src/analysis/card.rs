//! The share card: one idol column as an image that explains itself to someone
//! who has never seen the app (docs/EXECPLAN_SHARE_COLUMN_CARD.md).
//!
//! Header: portrait, stage (`ステージ2`), run count and support bonus. Below it the column's box plot
//! and a histogram of its runs on one scale, and beside them the name and full value
//! of each part. The average stands among them in score order, larger and in a box
//! of its own; a diamond marks it in the box plot and beside its name.
//!
//! With a portrait the card is square, and the average is never at its edge:
//! Discord crops the pictures of a message with several to about squares.

use super::charts::{
    draw_box, rgb_to_rgba, BoxStrokes, ColumnIcon, BOX_HALF_WIDTH, CAP_HALF_WIDTH, STAGE_COLORS,
};
use super::fonts;
use super::statistics::ColumnStats;
use crate::ocr::support_bonus::SessionBonus;
use anyhow::{Context, Result};
use plotters::coord::Shift;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

/// Card width in pixels. The portraits are about 82 × 109 px in a captured start
/// page, so a larger card would show them blurred or tiny.
pub const CARD_W: u32 = 640;
const MARGIN: i32 = 32;
/// Header height without a portrait; with one, the portrait's height.
const TEXT_HEADER_H: i32 = 56;
/// From the header to the top of the box plot.
const HEADER_GAP: i32 = 36;
/// Makes the card with a portrait (96 px high) as high as it is wide.
const PLOT_H: i32 = 444;

/// Width of the box. The area it is drawn in is wider, by the share of a column
/// the box leaves free.
const BOX_W: i32 = 60;
const BOX_AREA_W: i32 = (BOX_W as f64 / (2.0 * BOX_HALF_WIDTH)) as i32;
/// The histogram beside the box: its base line and its longest bar.
const BARS_X: i32 = 114;
const BARS_W: i32 = 160;
/// Most bars the histogram gets; fewer runs get fewer, wider ones.
const MAX_BARS: usize = 26;
/// Left edge of the names; the values end at the right margin.
const NAME_X: i32 = 330;

const STAGE_PX: u32 = 44;
const COUNT_PX: u32 = 34;
/// The support bonus under the stage and the run count: both rows' distance from the
/// middle of the header, the text sizes, and the height of its picture.
const HEADER_ROW_DY: i32 = 25;
const BONUS_NAME_PX: u32 = 24;
const BONUS_PX: u32 = 30;
const BONUS_PICTURE_H: u32 = 48;
const NAME_PX: u32 = 30;
const VALUE_PX: u32 = 36;
/// Smallest distance between the centres of two rows of text.
const ROW_GAP: f32 = 46.0;
/// The same between the average's row and the next.
const MEAN_ROW_GAP: f32 = 59.0;

/// The average's box: its left and right edge and its height.
const MEAN_BOX_X: (i32, i32) = (312, 620);
const MEAN_BOX_H: i32 = 66;
/// Centre of the diamond before the average's name, and the name's left edge.
const MEAN_KEY_X: i32 = 334;
const MEAN_NAME_X: i32 = 354;
const MEAN_VALUE_PX: u32 = 48;
/// Widest value beside the name; a wider one, from a mistyped score, is drawn smaller.
const MEAN_VALUE_W: i32 = 190;
/// From the diamond's centre to its corners, and its outline.
const DIAMOND_R: f32 = 13.0;
const DIAMOND_OUTLINE: f32 = 3.0;
/// How strong the stage's colour is behind the average.
const MEAN_BOX_OPACITY: f64 = 0.22;

const INK: RGBColor = RGBColor(30, 30, 30);
const LEADER_COLOR: RGBColor = RGBColor(170, 170, 170);

/// Renders the share card of one column: `(width, height, rgba_bytes)`. `scores`
/// are the runs `col` was calculated from, `bonus` the support bonus they ran with.
pub fn render_column_card_rgba(
    col: &ColumnStats,
    scores: &[u32],
    icon: Option<&ColumnIcon>,
    bonus: Option<&SessionBonus>,
) -> Result<(u32, u32, Vec<u8>)> {
    fonts::register()?;
    let icon = icon.filter(|(w, h, _)| *w > 0 && *h > 0);
    let header_h = icon.map_or(TEXT_HEADER_H, |(_, h, _)| *h as i32);
    let plot_top = MARGIN + header_h + HEADER_GAP;
    let height = (plot_top + PLOT_H + MARGIN) as u32;

    let mut rgb = vec![0u8; (CARD_W * height * 3) as usize];
    {
        let root = BitMapBackend::with_buffer(&mut rgb, (CARD_W, height)).into_drawing_area();
        root.fill(&WHITE).context("Failed to fill card background")?;
        draw_header(&root, col, icon, bonus, MARGIN + header_h / 2)?;

        let (parts, mean_at) = draw_column_box(&root, col, plot_top)?;
        let (text_ys, mean_y) = row_ys(col, &parts.each_ref().map(|p| p.y), mean_at.1, plot_top);
        for (part, text_y) in parts.iter().zip(text_ys) {
            // Shows through the histogram's bars, which are drawn over it.
            root.draw(&PathElement::new(
                vec![
                    (part.right + 8, part.y),
                    (NAME_X - 48, part.y),
                    (NAME_X - 20, text_y),
                    (NAME_X - 10, text_y),
                ],
                LEADER_COLOR.stroke_width(2),
            ))?;
            draw_row(&root, part.name, part.value, text_y)?;
        }
        draw_histogram(&root, col, scores, plot_top)?;
        draw_diamond(&root, stage_index(col), mean_at)?;
        draw_mean_row(&root, col, mean_y)?;
        root.present().context("Failed to render share card")?;
    }
    Ok((CARD_W, height, rgb_to_rgba(&rgb)))
}

/// A named part of the box plot, in card pixels: its height and its right end.
struct Part {
    name: &'static str,
    value: f64,
    y: i32,
    right: i32,
}

/// Heights of the text rows: the five parts' (at `part_ys`, top to bottom) and the
/// average's (at `mean_y`), which goes between 最大 and 最小 in score order.
fn row_ys(col: &ColumnStats, part_ys: &[i32; 5], mean_y: i32, plot_top: i32) -> ([i32; 5], i32) {
    let above = [col.quartile_3, col.median, col.quartile_1].iter().filter(|v| **v > col.mean).count();
    let at = 1 + above;
    let mut ys: Vec<f32> = part_ys.iter().map(|y| *y as f32).collect();
    ys.insert(at, mean_y as f32);
    let gaps: Vec<f32> =
        (1..ys.len()).map(|i| if i == at || i == at + 1 { MEAN_ROW_GAP } else { ROW_GAP }).collect();
    let bottom = (plot_top + PLOT_H - 1) as f32;
    let mut rows = spread_labels(&ys, &gaps, plot_top as f32, bottom);
    let mean_row = rows.remove(at).round() as i32;
    (std::array::from_fn(|i| rows[i].round() as i32), mean_row)
}

/// The scores the plot's bottom and top stand for.
fn score_range(col: &ColumnStats) -> (f64, f64) {
    let (min, max) = (col.min as f64, col.max as f64);
    // All runs equal: they sit in the middle rather than on an empty axis.
    let pad = if max > min { 0.0 } else { 0.5 };
    (min - pad, max + pad)
}

/// Draws how many runs scored how much, as bars growing to the right on the same
/// vertical scale as the box. The middle half of the runs, the box's, is darker.
fn draw_histogram(
    root: &DrawingArea<BitMapBackend, Shift>,
    col: &ColumnStats,
    scores: &[u32],
    top: i32,
) -> Result<()> {
    let (low, high) = score_range(col);
    let bars = match col.max > col.min {
        true => ((scores.len() as f64).sqrt().round() as usize).clamp(5, MAX_BARS),
        false => 5, // odd, so the one filled bar is level with the flat box
    };
    let counts = bin_counts(scores, low, high, bars);
    let longest = counts.iter().copied().max().unwrap_or(0).max(1);
    let color = STAGE_COLORS[stage_index(col)];
    let edge = |i: usize| top + PLOT_H - (i as f64 * PLOT_H as f64 / bars as f64).round() as i32;
    for (i, count) in counts.into_iter().enumerate().filter(|(_, count)| *count > 0) {
        let length = (BARS_W as f64 * count as f64 / longest as f64).round().max(2.0) as i32;
        let middle = low + (i as f64 + 0.5) * (high - low) / bars as f64;
        let in_box = (col.quartile_1..=col.quartile_3).contains(&middle);
        root.draw(&Rectangle::new(
            [(BARS_X, edge(i + 1) + 1), (BARS_X + length, edge(i) - 1)],
            // See-through, so a leader is one unbroken line: behind solid bars it
            // would show only where it falls in the gap between two.
            color.mix(if in_box { 0.5 } else { 0.25 }).filled(),
        ))?;
    }
    Ok(())
}

/// How many of `scores` fall in each of `bins` equal parts of `low..=high`.
fn bin_counts(scores: &[u32], low: f64, high: f64, bins: usize) -> Vec<usize> {
    let mut counts = vec![0; bins];
    for score in scores {
        let at = (*score as f64 - low) / (high - low) * bins as f64;
        counts[(at.max(0.0) as usize).min(bins - 1)] += 1;
    }
    counts
}

fn blend_on_white(color: RGBColor, opacity: f64) -> RGBColor {
    let mix = |c: u8| (255.0 - (255.0 - c as f64) * opacity).round() as u8;
    RGBColor(mix(color.0), mix(color.1), mix(color.2))
}

/// 0-based stage, for the stage colours.
fn stage_index(col: &ColumnStats) -> usize {
    col.stage.saturating_sub(1).min(2)
}

/// Draws the box plot with its top at `top`; returns its parts from top to bottom,
/// and where the average is on it.
fn draw_column_box(
    root: &DrawingArea<BitMapBackend, Shift>,
    col: &ColumnStats,
    top: i32,
) -> Result<([Part; 5], (i32, i32))> {
    let (low, high) = score_range(col);
    let area_x = MARGIN - (BOX_AREA_W - BOX_W) / 2;
    let area = root.clone().shrink((area_x, top), (BOX_AREA_W, PLOT_H));
    let mut chart = ChartBuilder::on(&area)
        .build_cartesian_2d(0.0f64..1.0f64, low..high)
        .context("Failed to build card box plot")?;
    let strokes = BoxStrokes { outline: 4, median: 5, whisker: 3 };
    draw_box(&mut chart, 0.5, stage_index(col), col, &strokes)?;

    let part = |name, value, half_width| {
        let (right, y) = chart.backend_coord(&(0.5 + half_width, value));
        Part { name, value, y, right }
    };
    // A whisker's cap is narrower than the box; where it lies on the box's edge,
    // its leader starts beside the box instead of crossing it.
    let cap = |name, value, box_edge| {
        let on_box = part(name, value, BOX_HALF_WIDTH);
        match (on_box.y - part(name, box_edge, 0.0).y).abs() < 8 {
            true => on_box,
            false => part(name, value, CAP_HALF_WIDTH),
        }
    };
    let parts = [
        cap("最大", col.max as f64, col.quartile_3),
        part("Q3", col.quartile_3, BOX_HALF_WIDTH),
        part("中央", col.median, BOX_HALF_WIDTH),
        part("Q1", col.quartile_1, BOX_HALF_WIDTH),
        cap("最小", col.min as f64, col.quartile_1),
    ];
    Ok((parts, chart.backend_coord(&(0.5, col.mean))))
}

/// Portrait, stage, run count and support bonus, vertically centred on `y`. A card
/// without a portrait has no start page either, and so no bonus.
fn draw_header(
    root: &DrawingArea<BitMapBackend, Shift>,
    col: &ColumnStats,
    icon: Option<&ColumnIcon>,
    bonus: Option<&SessionBonus>,
    y: i32,
) -> Result<()> {
    let mut x = MARGIN;
    if let Some((w, h, rgb)) = icon {
        if let Some(el) =
            BitMapElement::with_owned_buffer((x, y - *h as i32 / 2), (*w, *h), rgb.clone())
        {
            root.draw(&el)?;
        }
        x += *w as i32 + 20;
    }
    let mut row = y;
    if let Some(bonus) = bonus.filter(|_| icon.is_some()) {
        row -= HEADER_ROW_DY;
        draw_bonus(root, bonus, x, y + HEADER_ROW_DY)?;
    }
    let stage = format!("ステージ{}", col.stage);
    let bold = FontStyle::Bold;
    draw_text(root, &stage, (fonts::TEXT, STAGE_PX, bold), HPos::Left, (x, row))?;

    let count = format!("n={}", format_thousands(col.count as f64));
    let count_style = (fonts::NUMBER, COUNT_PX, FontStyle::Normal);
    draw_text(root, &count, count_style, HPos::Right, (CARD_W as i32 - MARGIN, row))
}

/// The support bonus from `x` to the right margin, vertically centred on `y`: its
/// name and value, or what the game showed when that could not be read.
fn draw_bonus(root: &DrawingArea<BitMapBackend, Shift>, bonus: &SessionBonus, x: i32, y: i32) -> Result<()> {
    let value = match bonus {
        SessionBonus::Values { first, latest, between: true } => format!("{first}→…→{latest}%"),
        SessionBonus::Values { first, latest, .. } if first == latest => format!("{first}%"),
        SessionBonus::Values { first, latest, .. } => format!("{first}→{latest}%"),
        SessionBonus::Picture(picture) => {
            if picture.width() == 0 || picture.height() == 0 {
                return Ok(());
            }
            let w = (picture.width() * BONUS_PICTURE_H / picture.height()).max(1);
            let filter = image::imageops::FilterType::Lanczos3;
            let sized = image::imageops::resize(picture, w, BONUS_PICTURE_H, filter);
            let rgb = sized.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
            let at = (x, y - BONUS_PICTURE_H as i32 / 2);
            if let Some(el) = BitMapElement::with_owned_buffer(at, (w, BONUS_PICTURE_H), rgb) {
                root.draw(&el)?;
            }
            return Ok(());
        }
    };
    let regular = FontStyle::Normal;
    draw_text(root, "サポートボーナス", (fonts::TEXT, BONUS_NAME_PX, regular), HPos::Left, (x, y))?;
    let right = CARD_W as i32 - MARGIN;
    draw_text(root, &value, (fonts::NUMBER, BONUS_PX, regular), HPos::Right, (right, y))
}

/// One `name … value` row, vertically centred on `y`.
fn draw_row(
    root: &DrawingArea<BitMapBackend, Shift>,
    name: &str,
    value: f64,
    y: i32,
) -> Result<()> {
    draw_text(root, name, (fonts::TEXT, NAME_PX, FontStyle::Normal), HPos::Left, (NAME_X, y))?;
    let right = CARD_W as i32 - MARGIN;
    let style = (fonts::NUMBER, VALUE_PX, FontStyle::Bold);
    draw_text(root, &format_thousands(value), style, HPos::Right, (right, y))
}

/// The average's row: the diamond that marks it in the box plot, its name and its
/// value, in a box of the stage's colour centred on `y`.
fn draw_mean_row(root: &DrawingArea<BitMapBackend, Shift>, col: &ColumnStats, y: i32) -> Result<()> {
    let stage = stage_index(col);
    let (left, right) = MEAN_BOX_X;
    let centre = ((left + right) / 2, y);
    let half = ((right - left) as f32 / 2.0, MEAN_BOX_H as f32 / 2.0);
    let radius = 12.0;
    let rounded = |dx: f32, dy: f32| {
        let (x, y) = (dx.abs() - half.0 + radius, dy.abs() - half.1 + radius);
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
    };
    let fill = blend_on_white(STAGE_COLORS[stage], MEAN_BOX_OPACITY);
    draw_shape(root, centre, half, (fill, STAGE_COLORS[stage], 3.0), rounded)?;
    draw_diamond(root, stage, (MEAN_KEY_X, y))?;
    let name_font = (fonts::TEXT, NAME_PX, FontStyle::Bold);
    draw_text(root, "平均", name_font, HPos::Left, (MEAN_NAME_X, y))?;
    let value = format_thousands(col.mean);
    let value_font = (fonts::NUMBER, mean_value_px(&value)?, FontStyle::Bold);
    draw_text(root, &value, value_font, HPos::Right, (CARD_W as i32 - MARGIN, y))
}

/// Font size at which the average's `value` fits beside its name.
fn mean_value_px(value: &str) -> Result<u32> {
    let font = (fonts::NUMBER, MEAN_VALUE_PX, FontStyle::Bold).into_font();
    let (w, _) = font.box_size(value).context("Failed to measure the average")?;
    Ok(match w as i32 > MEAN_VALUE_W {
        true => (MEAN_VALUE_PX as i32 * MEAN_VALUE_W / w as i32) as u32,
        false => MEAN_VALUE_PX,
    })
}

/// The mark of the average: a white diamond outlined in a dark shade of the stage's
/// colour, so it stands out from the box, the bars and the red median line.
fn draw_diamond(
    root: &DrawingArea<BitMapBackend, Shift>,
    stage: usize,
    centre: (i32, i32),
) -> Result<()> {
    let shape = |dx: f32, dy: f32| (dx.abs() + dy.abs() - DIAMOND_R) / std::f32::consts::SQRT_2;
    let colors = (WHITE, darker(STAGE_COLORS[stage]), DIAMOND_OUTLINE);
    draw_shape(root, centre, (DIAMOND_R, DIAMOND_R), colors, shape)
}

fn darker(color: RGBColor) -> RGBColor {
    let shade = |c: u8| (c as f32 * 0.62).round() as u8;
    RGBColor(shade(color.0), shade(color.1), shade(color.2))
}

/// Draws a shape with smooth edges, which plotters' own polygons lack. `distance`
/// gives how far a point, relative to `centre`, is outside the shape's edge
/// (negative inside); `half` is half the shape's width and height, and `colors` its
/// fill, its outline and the outline's width.
fn draw_shape(
    root: &DrawingArea<BitMapBackend, Shift>,
    centre: (i32, i32),
    half: (f32, f32),
    colors: (RGBColor, RGBColor, f32),
    distance: impl Fn(f32, f32) -> f32,
) -> Result<()> {
    let (fill, outline, width) = colors;
    let (w, h) = (half.0.ceil() as i32 + 1, half.1.ceil() as i32 + 1);
    for dy in -h..=h {
        for dx in -w..=w {
            let d = distance(dx as f32, dy as f32);
            for (color, edge) in [(outline, 0.0), (fill, -width)] {
                let covered = (edge - d + 0.5).clamp(0.0, 1.0);
                if covered > 0.0 {
                    root.draw_pixel((centre.0 + dx, centre.1 + dy), &color.mix(covered as f64))?;
                }
            }
        }
    }
    Ok(())
}

/// Draws `text` with its capitals and digits vertically centred on `at.1`.
fn draw_text(
    root: &DrawingArea<BitMapBackend, Shift>,
    text: &str,
    font: (&str, u32, FontStyle),
    anchor: HPos,
    at: (i32, i32),
) -> Result<()> {
    let style = font.into_font().color(&INK).pos(Pos::new(anchor, VPos::Center));
    root.draw_text(text, &style, (at.0, at.1 + fonts::drop_px(font.0, font.1)))?;
    Ok(())
}

/// Moves text rows apart so row `i + 1` is at least `gaps[i]` from row `i`, within
/// `[top, bottom]`, keeping their order (`ys` ascends). Rows that are already
/// far enough apart stay where they are; a crowded group spreads evenly around
/// its own middle.
fn spread_labels(ys: &[f32], gaps: &[f32], top: f32, bottom: f32) -> Vec<f32> {
    // How far below the first row each row is when all are as close as allowed.
    let mut offsets = vec![0.0f32];
    for gap in gaps {
        offsets.push(offsets[offsets.len() - 1] + gap);
    }
    // With its offset taken off each row, "at least the gap apart" becomes
    // "ascending", and the nearest ascending sequence averages each run that descends.
    let mut groups: Vec<(f32, usize)> = Vec::new(); // (mean, rows)
    for (y, offset) in ys.iter().zip(&offsets) {
        let mut group = (y - offset, 1);
        while let Some(prev) = groups.last().copied().filter(|prev| prev.0 > group.0) {
            groups.pop();
            let rows = prev.1 + group.1;
            let sum = prev.0 * prev.1 as f32 + group.0 * group.1 as f32;
            group = (sum / rows as f32, rows);
        }
        groups.push(group);
    }
    let last = bottom - offsets[offsets.len() - 1];
    groups
        .into_iter()
        .flat_map(|(mean, rows)| std::iter::repeat(mean).take(rows))
        .zip(&offsets)
        .map(|(y, offset)| y.min(last).max(top) + offset)
        .collect()
}

/// `1199234.4` → `1,199,234`.
fn format_thousands(v: f64) -> String {
    let digits = (v.round() as u64).to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::charts::{ColumnIcons, LIVE_ICON_HEIGHT, MEDIAN_COLOR, WHISKER_COLOR};
    use super::super::statistics::DataSetStats;
    use super::*;
    use crate::ocr::support_bonus::Bonus;

    fn column(scores: &[u32]) -> ColumnStats {
        let rows: Vec<[[u32; 3]; 3]> = scores.iter().map(|s| [[*s; 3]; 3]).collect();
        DataSetStats::from_score_rows(&rows).columns[5].clone()
    }

    fn portrait() -> ColumnIcon {
        (72, LIVE_ICON_HEIGHT, [10, 90, 200].repeat((72 * LIVE_ICON_HEIGHT) as usize))
    }

    #[test]
    fn spread_labels_leaves_separated_rows_alone() {
        let ys = [10.0, 60.0, 110.0, 200.0];
        for (got, want) in spread_labels(&ys, &[50.0; 3], 0.0, 300.0).iter().zip(ys) {
            assert!((got - want).abs() < 0.001, "{got} moved from {want}");
        }
    }

    #[test]
    fn spread_labels_spreads_a_crowd_around_its_middle_and_moves_nothing_else() {
        let got = spread_labels(&[0.0, 148.0, 150.0, 152.0, 300.0], &[40.0; 4], 0.0, 300.0);
        for (got, want) in got.iter().zip([0.0, 110.0, 150.0, 190.0, 300.0]) {
            assert!((got - want).abs() < 0.001, "{got}, want {want}");
        }
    }

    #[test]
    fn spread_labels_stays_in_bounds_and_in_order() {
        for ys in [[0.0f32; 5], [300.0; 5], [0.0, 1.0, 2.0, 299.0, 300.0], [290.0, 291.0, 292.0, 299.0, 300.0]] {
            let got = spread_labels(&ys, &[46.0; 4], 0.0, 300.0);
            assert_eq!(got.len(), 5);
            assert!(got[0] >= -0.001 && got[4] <= 300.001, "{ys:?} → {got:?}");
            assert!(got.windows(2).all(|w| w[1] - w[0] >= 45.999), "{ys:?} → {got:?}");
        }
        assert!(spread_labels(&[], &[], 0.0, 300.0).is_empty());
    }

    #[test]
    fn spread_labels_keeps_each_rows_own_gap() {
        let got = spread_labels(&[150.0; 3], &[40.0, 70.0], 0.0, 300.0);
        for (got, want) in got.iter().zip([100.0, 140.0, 210.0]) {
            assert!((got - want).abs() < 0.001, "{got}, want {want}");
        }
    }

    #[test]
    fn the_average_stands_in_score_order_between_max_and_min() {
        // Skewed up (mean above Q3), skewed down (below Q1), and all equal.
        let up = [vec![100_000; 90], vec![2_000_000; 10]].concat();
        let down = [vec![100_000; 10], vec![2_000_000; 90]].concat();
        for (scores, above) in [(up, 1), (down, 4), (vec![500_000; 3], 1)] {
            let col = column(&scores);
            let (parts, mean) = row_ys(&col, &[100, 101, 102, 103, 104], 102, 100);
            assert_eq!(parts.iter().filter(|y| **y < mean).count(), above, "{parts:?}, {mean}");
            for y in parts {
                assert!((y - mean).abs() >= MEAN_ROW_GAP as i32 - 1, "{parts:?}, {mean}");
            }
        }
    }

    #[test]
    fn the_card_with_a_portrait_is_square() {
        let scores = [400_000, 500_000, 700_000];
        let (w, h, _) = render_column_card_rgba(&column(&scores), &scores, Some(&portrait()), None).unwrap();
        assert_eq!(w, h);
    }

    #[test]
    fn the_same_diamond_marks_the_average_in_the_plot_and_beside_its_name() {
        // Mean far from the median, so nothing else is behind the diamond's middle.
        let scores = [vec![100_000; 60], vec![900_000; 40]].concat();
        let col = column(&scores);
        let (w, _, rgba) = render_column_card_rgba(&col, &scores, None, None).unwrap();
        let px = |x: i32, y: i32| {
            let i = ((y * w as i32 + x) * 4) as usize;
            RGBColor(rgba[i], rgba[i + 1], rgba[i + 2])
        };
        let top = MARGIN + TEXT_HEADER_H + HEADER_GAP;
        let y_of = |v: f64| top + ((900_000.0 - v) / 800_000.0 * (PLOT_H - 1) as f64).round() as i32;
        let part_ys = [col.max as f64, col.quartile_3, col.median, col.quartile_1, col.min as f64].map(y_of);
        let in_plot = y_of(col.mean);
        let (_, in_row) = row_ys(&col, &part_ys, in_plot, top);
        let edge = darker(STAGE_COLORS[1]);
        for (x, y) in [(MARGIN + BOX_W / 2, in_plot), (MEAN_KEY_X, in_row)] {
            assert_eq!(px(x, y), WHITE, "middle at {x}, {y}");
            for side in [-1, 1] {
                let at = x + side * (DIAMOND_R as i32 - 2);
                assert!((-1..=1).any(|d| px(at, y + d) == edge), "corner at {at}, {y}");
            }
        }
    }

    #[test]
    fn thousands_are_separated() {
        for (v, want) in [(0.0, "0"), (999.0, "999"), (1000.0, "1,000"), (1_199_233.5, "1,199,234")] {
            assert_eq!(format_thousands(v), want);
        }
    }

    /// Ink of `text` drawn alone, as offsets from its own top-left corner.
    fn shape_alone(text: &str, font: (&str, u32, FontStyle)) -> Vec<(i32, i32)> {
        shape_alone_on(&WHITE, text, font)
    }

    fn shape_alone_on(back: &RGBColor, text: &str, font: (&str, u32, FontStyle)) -> Vec<(i32, i32)> {
        let mut rgb = vec![0u8; 400 * 100 * 3];
        {
            let root = BitMapBackend::with_buffer(&mut rgb, (400, 100)).into_drawing_area();
            root.fill(back).unwrap();
            draw_text(&root, text, font, HPos::Left, (20, 50)).unwrap();
        }
        ink(&rgb, 400, (0, 400), (0, 100))
    }

    /// Dark pixels of an RGB buffer inside `xs` × `ys`, as offsets from their
    /// top-left corner.
    fn ink(rgb: &[u8], w: i32, xs: (i32, i32), ys: (i32, i32)) -> Vec<(i32, i32)> {
        let hit: Vec<(i32, i32)> = (ys.0..ys.1)
            .flat_map(|y| (xs.0..xs.1).map(move |x| (x, y)))
            .filter(|(x, y)| rgb[((y * w + x) * 3) as usize..][..3].iter().all(|v| *v < 110))
            .collect();
        let left = hit.iter().map(|p| p.0).min().unwrap_or(0);
        let top = hit.iter().map(|p| p.1).min().unwrap_or(0);
        hit.into_iter().map(|(x, y)| (x - left, y - top)).collect()
    }

    #[test]
    fn every_name_and_value_is_whole_and_beside_its_part() {
        // Spread out, crowded (Q1 = min, Q3 = median), all equal, one run, and the
        // widest number a mistyped correction can give.
        let spread: Vec<u32> = (0..101).map(|i| 400_000 + i * 8_000).collect();
        let crowded = [vec![1_199_234; 60], vec![1_199_300; 41], vec![2_999_999]].concat();
        let equal = vec![528_416; 3];
        let mistyped = vec![528_416, u32::MAX];
        for scores in [spread, crowded, equal, vec![1], mistyped] {
            let col = column(&scores);
            for icon in [None, Some(portrait())] {
                let (w, h, rgba) = render_column_card_rgba(&col, &scores, icon.as_ref(), None).unwrap();
                assert_eq!(rgba.len(), (w * h * 4) as usize);
                let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                let w = w as i32;
                let top = MARGIN + icon.as_ref().map_or(TEXT_HEADER_H, |i| i.1 as i32) + HEADER_GAP;
                let values = [
                    ("最大", col.max as f64),
                    ("Q3", col.quartile_3),
                    ("中央", col.median),
                    ("Q1", col.quartile_1),
                    ("最小", col.min as f64),
                ];
                let range = (col.max - col.min).max(1) as f64;
                let y_of = |v: f64| match col.max == col.min {
                    true => top + PLOT_H / 2,
                    false => top + ((col.max as f64 - v) / range * (PLOT_H - 1) as f64).round() as i32,
                };
                let (ys, mean_y) = row_ys(&col, &values.map(|(_, v)| y_of(v)), y_of(col.mean), top);
                let half = ROW_GAP as i32 / 2;
                for ((name, value), y) in values.into_iter().zip(ys) {
                    let ys = (y - half, y + half);
                    let name_font = (fonts::TEXT, NAME_PX, FontStyle::Normal);
                    let name_ink = ink(&rgb, w, (NAME_X - 5, NAME_X + 80), ys);
                    assert!(name_ink == shape_alone(name, name_font), "name {name} at {y}");
                    let value_font = (fonts::NUMBER, VALUE_PX, FontStyle::Bold);
                    let value_ink = ink(&rgb, w, (NAME_X + 80, w), ys);
                    let want = shape_alone(&format_thousands(value), value_font);
                    assert!(value_ink == want, "{name}: value {value} at {y}");
                }
                let back = blend_on_white(STAGE_COLORS[1], MEAN_BOX_OPACITY);
                let mean = format_thousands(col.mean);
                let split = CARD_W as i32 - MARGIN - MEAN_VALUE_W - 3;
                let ys = (mean_y - half, mean_y + half);
                let name_font = (fonts::TEXT, NAME_PX, FontStyle::Bold);
                let name_ink = ink(&rgb, w, (MEAN_NAME_X - 3, split), ys);
                assert!(name_ink == shape_alone_on(&back, "平均", name_font), "average's name");
                let value_font = (fonts::NUMBER, mean_value_px(&mean).unwrap(), FontStyle::Bold);
                let value_ink = ink(&rgb, w, (split, w), ys);
                assert!(value_ink == shape_alone_on(&back, &mean, value_font), "average {mean}");
            }
        }
    }

    #[test]
    fn leaders_join_each_part_of_the_box_to_its_row() {
        // Uneven on purpose, so no part can pass for another.
        let steps = (0..81).map(|i| 300_000 + i * 5_000).collect();
        let scores = [[100_000].repeat(20), steps, vec![900_000]].concat();
        let col = column(&scores);
        let (w, _, rgba) = render_column_card_rgba(&col, &scores, None, None).unwrap();
        let px = |x: i32, y: i32| {
            let i = ((y * w as i32 + x) * 4) as usize;
            RGBColor(rgba[i], rgba[i + 1], rgba[i + 2])
        };
        let top = MARGIN + TEXT_HEADER_H + HEADER_GAP;
        let y_of = |v: f64| {
            let down = (col.max as f64 - v) / (col.max - col.min) as f64;
            top + (down * (PLOT_H - 1) as f64).round() as i32
        };
        let near = |x: i32, y: i32, want: RGBColor| (-2..=2).any(|d| px(x, y + d) == want);
        for v in [col.max as f64, col.quartile_3, col.median, col.quartile_1, col.min as f64] {
            // Between the box and the histogram, and right of its longest bar.
            for x in [MARGIN + BOX_W + 14, BARS_X + BARS_W + 4] {
                assert!(near(x, y_of(v), LEADER_COLOR), "no leader at {v}, x {x}");
            }
        }
        let off_centre = MARGIN + BOX_W / 2 + 20;
        assert!(near(off_centre, y_of(col.median), MEDIAN_COLOR), "median line");
        let green = STAGE_COLORS[1];
        for v in [col.quartile_3, col.quartile_1] {
            assert!(near(off_centre, y_of(v), green), "box edge at {v}");
        }
        assert!(near(MARGIN + BOX_W / 2 + 12, y_of(col.max as f64), WHISKER_COLOR), "cap");
    }

    /// The colour of a bar of stage 2 at `opacity` over `back`.
    fn over(back: RGBColor, opacity: f64) -> RGBColor {
        let bar = STAGE_COLORS[1];
        let mix = |b: u8, c: u8| (b as f64 * (1.0 - opacity) + c as f64 * opacity).round() as u8;
        RGBColor(mix(back.0, bar.0), mix(back.1, bar.1), mix(back.2, bar.2))
    }

    /// Equal but for the one level by which plotters' blending may round differently.
    fn alike(px: &[u8], want: RGBColor) -> bool {
        px.iter().zip([want.0, want.1, want.2]).all(|(a, b)| a.abs_diff(b) <= 1)
    }

    #[test]
    fn leaders_are_unbroken_and_behind_the_histogram() {
        // The heights of Q3, the median and Q1 differ from set to set, so some fall
        // on a bar and some in the gap between two.
        let shades = [LEADER_COLOR, over(LEADER_COLOR, 0.25), over(LEADER_COLOR, 0.5)];
        for shift in 0..40u32 {
            let middle = (0..300).map(|i| 300_000 + shift * 3_000 + (i * 7_919) % 250_007);
            let scores: Vec<u32> = [100_000, 900_000].into_iter().chain(middle).collect();
            let col = column(&scores);
            let (w, _, rgba) = render_column_card_rgba(&col, &scores, None, None).unwrap();
            let top = MARGIN + TEXT_HEADER_H + HEADER_GAP;
            for v in [col.quartile_3, col.median, col.quartile_1] {
                let down = (col.max as f64 - v) / (col.max - col.min) as f64;
                let y = top + (down * (PLOT_H - 1) as f64).round() as i32;
                for x in MARGIN + BOX_W + 14..NAME_X - 50 {
                    let seen = (-2..=2).any(|d| {
                        let at = (((y + d) * w as i32 + x) * 4) as usize;
                        shades.iter().any(|s| alike(&rgba[at..at + 3], *s))
                    });
                    assert!(seen, "shift {shift}: the leader at {v} is broken at x {x}");
                }
            }
            // Inside a bar no pixel has the leaders' own colour: the bar is over them.
            let bars = (scores.len() as f64).sqrt().round() as usize;
            let counts = bin_counts(&scores, col.min as f64, col.max as f64, bars);
            let longest = *counts.iter().max().unwrap() as i32;
            let edge = |i: usize| top + PLOT_H - (i as f64 * PLOT_H as f64 / bars as f64).round() as i32;
            for (i, count) in counts.into_iter().enumerate() {
                for y in edge(i + 1) + 1..edge(i) - 1 {
                    for x in BARS_X..BARS_X + BARS_W * count as i32 / longest {
                        let at = ((y * w as i32 + x) * 4) as usize;
                        let bare = alike(&rgba[at..at + 3], LEADER_COLOR);
                        assert!(!bare, "shift {shift}: a leader is in front of bar {i} at {x}, {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn scores_are_counted_into_equal_bins() {
        // Both ends count, the upper one into the last bin.
        assert_eq!(bin_counts(&[0, 9, 10, 25, 39, 40], 0.0, 40.0, 4), [2, 1, 1, 2]);
        assert_eq!(bin_counts(&[7; 3], 6.5, 7.5, 5), [0, 0, 3, 0, 0]);
        assert_eq!(bin_counts(&[], 0.0, 1.0, 2), [0, 0]);
    }

    #[test]
    fn histogram_bars_are_as_long_as_their_counts_and_dark_beside_the_box() {
        // 25 runs, so five bars: 2, 4, 10, 8 and 1 runs, lowest scores first.
        let groups = [(0, 2), (250_000, 4), (500_000, 10), (700_000, 8), (1_000_000, 1)];
        let scores: Vec<u32> = groups.iter().flat_map(|(s, n)| vec![*s; *n]).collect();
        let col = column(&scores);
        assert_eq!((col.quartile_1, col.quartile_3), (500_000.0, 700_000.0));
        let (w, _, rgba) = render_column_card_rgba(&col, &scores, None, None).unwrap();
        let top = MARGIN + TEXT_HEADER_H + HEADER_GAP;
        for (i, (_, count)) in groups.into_iter().enumerate() {
            let y = top + PLOT_H - (PLOT_H * (2 * i as i32 + 1)) / 10 + 20;
            let dark = i == 2 || i == 3;
            let want = over(WHITE, if dark { 0.5 } else { 0.25 });
            let length = (BARS_X..NAME_X)
                .take_while(|x| {
                    let at = ((y * w as i32 + x) * 4) as usize;
                    alike(&rgba[at..at + 3], want)
                })
                .count() as i32;
            assert!((length - BARS_W * count as i32 / 10).abs() <= 1, "bar {i}: {length} px");
        }
    }

    #[test]
    fn header_holds_portrait_stage_and_run_count() {
        let scores = [500_000; 1234];
        let col = column(&scores);
        let icon = portrait();
        let (w, _, rgba) = render_column_card_rgba(&col, &scores, Some(&icon), None).unwrap();
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let px = |x: i32, y: i32| rgb[((y * w as i32 + x) * 3) as usize..][..3].to_vec();
        let (right, bottom) = (MARGIN + icon.0 as i32 - 1, MARGIN + icon.1 as i32 - 1);
        assert_eq!((px(MARGIN, MARGIN), px(right, bottom)), (vec![10, 90, 200], vec![10, 90, 200]));
        assert_eq!((px(MARGIN - 1, MARGIN), px(right + 1, bottom)), (vec![255; 3], vec![255; 3]));

        let ys = (MARGIN, bottom);
        let split = 420; // between the two texts
        let stage = ink(&rgb, w as i32, (right + 2, split), ys);
        let font = (fonts::TEXT, STAGE_PX, FontStyle::Bold);
        assert!(stage == shape_alone("ステージ2", font), "stage");
        let count = ink(&rgb, w as i32, (split, w as i32), ys);
        let font = (fonts::NUMBER, COUNT_PX, FontStyle::Normal);
        assert!(count == shape_alone("n=1,234", font), "count");
    }

    #[test]
    fn the_support_bonus_is_whole_under_the_stage_and_the_count() {
        let scores = [500_000; 12];
        let (col, icon) = (column(&scores), portrait());
        let left = MARGIN + icon.0 as i32 + 2;
        let split = 380; // between the names and the numbers
        let middle = MARGIN + icon.1 as i32 / 2;
        let draw = |bonus: &SessionBonus| {
            let (w, h, rgba) = render_column_card_rgba(&col, &scores, Some(&icon), Some(bonus)).unwrap();
            assert_eq!((w, h), (CARD_W, CARD_W), "still square");
            rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<u8>>()
        };
        let (w, rows) = (CARD_W as i32, (middle, MARGIN + icon.1 as i32 + HEADER_GAP / 2));
        for (latest, between, text) in [
            (1882, false, "18.82%"),
            (1896, false, "18.82→18.96%"),
            (1896, true, "18.82→…→18.96%"),
        ] {
            let rgb = draw(&SessionBonus::Values { first: Bonus(1882), latest: Bonus(latest), between });
            let name = ink(&rgb, w, (left, split), rows);
            let font = (fonts::TEXT, BONUS_NAME_PX, FontStyle::Normal);
            assert!(name == shape_alone("サポートボーナス", font), "name");
            let value = ink(&rgb, w, (split, w), rows);
            let font = (fonts::NUMBER, BONUS_PX, FontStyle::Normal);
            assert!(value == shape_alone(text, font), "{text}");
            let stage = ink(&rgb, w, (left, split), (MARGIN - 8, middle));
            let font = (fonts::TEXT, STAGE_PX, FontStyle::Bold);
            assert!(stage == shape_alone("ステージ2", font), "stage");
        }

        let picture = image::RgbaImage::from_pixel(190, 80, image::Rgba([10, 60, 200, 255]));
        let rgb = draw(&SessionBonus::Picture(picture));
        let at = |x: i32, y: i32| rgb[((y * w + x) * 3) as usize..][..3].to_vec();
        assert_eq!(at(left + 40, middle + HEADER_ROW_DY), vec![10, 60, 200]);
    }

    #[test]
    fn no_runs_does_not_panic() {
        let stats = DataSetStats::from_score_rows(&[]);
        for col in &stats.columns {
            render_column_card_rgba(col, &[], None, None).unwrap();
        }
    }

    // Eyeball preview: `<temp dir>/card_*.png`, with real portraits when
    // temp/sample_start_page.png exists. Run with:
    // GAKUMAS_NO_MANIFEST=1 cargo test card_preview -- --ignored
    #[test]
    #[ignore]
    fn card_preview() {
        let icons: Option<ColumnIcons> = image::open("temp/sample_start_page.png").ok().map(|page| {
            let regions = crate::automation::config::AutomationConfig::default().icon_regions;
            let page = page.to_rgba8();
            crate::automation::lineup::column_icons_from_page(&page, &regions, LIVE_ICON_HEIGHT)
        });
        // A sum of three even spreads: most runs in the middle, few at the ends.
        let wide: Vec<u32> = (0..522u32)
            .map(|i| 214_000 + (i * 7_919) % 300_007 + (i * 5_417) % 290_011 + (i * 3_571) % 310_019)
            .collect();
        let tight = [vec![1_199_234; 60], vec![1_199_300; 41], vec![2_999_999]].concat();
        let dir = std::env::temp_dir();
        let values = |first, latest, between| SessionBonus::Values {
            first: Bonus(first),
            latest: Bonus(latest),
            between,
        };
        let area = image::open("tests/fixtures/support_bonus/13.18_541.png").unwrap().to_rgba8();
        for (name, scores, icon, bonus) in [
            ("wide", wide.clone(), icons.as_ref().map(|i| i.0[5].clone()), values(1896, 1896, false)),
            ("tight", tight, icons.as_ref().map(|i| i.0[5].clone()), values(1882, 1896, true)),
            ("unread", wide.clone(), icons.as_ref().map(|i| i.0[5].clone()), SessionBonus::Picture(area)),
            ("plain", wide, None, values(808, 808, false)),
        ] {
            let (w, h, rgba) = render_column_card_rgba(&column(&scores), &scores, icon.as_ref(), Some(&bonus)).unwrap();
            let file = dir.join(format!("card_{name}.png"));
            image::RgbaImage::from_raw(w, h, rgba).unwrap().save(&file).unwrap();
            println!("wrote {}", file.display());
        }
    }
}
