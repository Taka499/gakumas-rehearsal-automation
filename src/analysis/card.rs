//! The share card: one idol column as an image that explains itself to someone
//! who has never seen the app (docs/EXECPLAN_SHARE_COLUMN_CARD.md).
//!
//! The portrait stands right above the column's box plot, between the stage (`S2`)
//! and the run count. Beside the plot are the name and full value of each part, and the average
//! under a rule.

use super::charts::{draw_box, rgb_to_rgba, BoxStrokes, ColumnIcon, BOX_HALF_WIDTH, CAP_HALF_WIDTH};
use super::fonts;
use super::statistics::ColumnStats;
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
const HEADER_GAP: i32 = 20;
const PLOT_H: i32 = 320;
/// From the bottom of the box plot to the centre of the average's row; the rule
/// is halfway.
const MEAN_GAP: i32 = 72;
/// From the average's centre to the bottom edge.
const FOOTER_H: i32 = 48;

/// Width of the area the box plot is drawn in; the box takes 70 % of it.
const PLOT_W: i32 = 230;
/// Centre of the box plot and of the portrait above it.
const PLOT_CENTER_X: i32 = MARGIN + PLOT_W / 2;
/// Left edge of the names; the values end at the right margin.
const NAME_X: i32 = 330;

const LABEL_PX: u32 = 48;
const STAGE_PX: u32 = 34;
const COUNT_PX: u32 = 34;
const NAME_PX: u32 = 30;
const VALUE_PX: u32 = 36;
/// Smallest distance between the centres of two rows of text.
const ROW_GAP: f32 = 46.0;

const INK: RGBColor = RGBColor(30, 30, 30);
const LEADER_COLOR: RGBColor = RGBColor(170, 170, 170);
const RULE_COLOR: RGBColor = RGBColor(220, 220, 220);

/// Renders the share card of one column: `(width, height, rgba_bytes)`.
pub fn render_column_card_rgba(
    col: &ColumnStats,
    icon: Option<&ColumnIcon>,
) -> Result<(u32, u32, Vec<u8>)> {
    fonts::register()?;
    let icon = icon.filter(|(w, h, _)| *w > 0 && *h > 0);
    let header_h = icon.map_or(TEXT_HEADER_H, |(_, h, _)| *h as i32);
    let plot_top = MARGIN + header_h + HEADER_GAP;
    let plot_bottom = plot_top + PLOT_H;
    let mean_y = plot_bottom + MEAN_GAP;
    let height = (mean_y + FOOTER_H) as u32;

    let mut rgb = vec![0u8; (CARD_W * height * 3) as usize];
    {
        let root = BitMapBackend::with_buffer(&mut rgb, (CARD_W, height)).into_drawing_area();
        root.fill(&WHITE).context("Failed to fill card background")?;
        draw_header(&root, col, icon, MARGIN + header_h / 2)?;

        let parts = draw_column_box(&root, col, plot_top)?;
        let true_ys: Vec<f32> = parts.iter().map(|p| p.y as f32).collect();
        let text_ys = spread_labels(&true_ys, ROW_GAP, plot_top as f32, (plot_bottom - 1) as f32);
        for (part, text_y) in parts.iter().zip(text_ys) {
            let text_y = text_y.round() as i32;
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

        let rule_y = plot_bottom + MEAN_GAP / 2;
        root.draw(&PathElement::new(
            vec![(NAME_X, rule_y), (CARD_W as i32 - MARGIN, rule_y)],
            RULE_COLOR.stroke_width(2),
        ))?;
        draw_row(&root, "平均", col.mean, mean_y)?;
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

/// Draws the box plot with its top at `top`; returns its parts from top to bottom.
fn draw_column_box(
    root: &DrawingArea<BitMapBackend, Shift>,
    col: &ColumnStats,
    top: i32,
) -> Result<[Part; 5]> {
    let (min, max) = (col.min as f64, col.max as f64);
    // All runs equal: a flat box in the middle rather than an empty axis.
    let pad = if max > min { 0.0 } else { 0.5 };
    let area = root.clone().shrink((MARGIN, top), (PLOT_W, PLOT_H));
    let mut chart = ChartBuilder::on(&area)
        .build_cartesian_2d(0.0f64..1.0f64, (min - pad)..(max + pad))
        .context("Failed to build card box plot")?;
    let strokes = BoxStrokes { outline: 4, median: 5, whisker: 3 };
    draw_box(&mut chart, 0.5, col.stage.saturating_sub(1).min(2), col, &strokes)?;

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
    Ok([
        cap("最大", max, col.quartile_3),
        part("Q3", col.quartile_3, BOX_HALF_WIDTH),
        part("中央", col.median, BOX_HALF_WIDTH),
        part("Q1", col.quartile_1, BOX_HALF_WIDTH),
        cap("最小", min, col.quartile_1),
    ])
}

/// Stage at the left, portrait above the box plot and run count at the right,
/// vertically centred on `y`. A card without a portrait has the whole label
/// (`S2C3`) in its place: nothing else would say whose scores these are.
fn draw_header(
    root: &DrawingArea<BitMapBackend, Shift>,
    col: &ColumnStats,
    icon: Option<&ColumnIcon>,
    y: i32,
) -> Result<()> {
    if let Some((w, h, rgb)) = icon {
        let corner = (PLOT_CENTER_X - *w as i32 / 2, y - *h as i32 / 2);
        if let Some(el) = BitMapElement::with_owned_buffer(corner, (*w, *h), rgb.clone()) {
            root.draw(&el)?;
        }
        let font = (fonts::TEXT, STAGE_PX, FontStyle::Bold);
        draw_text(root, &format!("S{}", col.stage), font, HPos::Left, (MARGIN, y))?;
    } else {
        let label = format!("S{}C{}", col.stage, col.criterion);
        let font = (fonts::TEXT, LABEL_PX, FontStyle::Bold);
        draw_text(root, &label, font, HPos::Center, (PLOT_CENTER_X, y))?;
    }

    let count = format!("n={}", format_thousands(col.count as f64));
    let count_style = (fonts::NUMBER, COUNT_PX, FontStyle::Normal);
    draw_text(root, &count, count_style, HPos::Right, (CARD_W as i32 - MARGIN, y))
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

/// Moves text rows apart so each is at least `min_gap` from the next, within
/// `[top, bottom]`, keeping their order (`ys` ascends). Rows that are already
/// far enough apart stay where they are; a crowded group spreads evenly around
/// its own middle.
fn spread_labels(ys: &[f32], min_gap: f32, top: f32, bottom: f32) -> Vec<f32> {
    // With i·gap taken off row i, "at least min_gap apart" becomes "ascending",
    // and the nearest ascending sequence averages each run that descends.
    let mut groups: Vec<(f32, usize)> = Vec::new(); // (mean, rows)
    for (i, y) in ys.iter().enumerate() {
        let mut group = (y - i as f32 * min_gap, 1);
        while let Some(prev) = groups.last().copied().filter(|prev| prev.0 > group.0) {
            groups.pop();
            let rows = prev.1 + group.1;
            let sum = prev.0 * prev.1 as f32 + group.0 * group.1 as f32;
            group = (sum / rows as f32, rows);
        }
        groups.push(group);
    }
    let last = bottom - ys.len().saturating_sub(1) as f32 * min_gap;
    groups
        .into_iter()
        .flat_map(|(mean, rows)| std::iter::repeat(mean).take(rows))
        .enumerate()
        .map(|(i, y)| y.min(last).max(top) + i as f32 * min_gap)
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
    use super::super::charts::{
        ColumnIcons, LIVE_ICON_HEIGHT, MEDIAN_COLOR, STAGE_COLORS, WHISKER_COLOR,
    };
    use super::super::statistics::DataSetStats;
    use super::*;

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
        for (got, want) in spread_labels(&ys, 50.0, 0.0, 300.0).iter().zip(ys) {
            assert!((got - want).abs() < 0.001, "{got} moved from {want}");
        }
    }

    #[test]
    fn spread_labels_spreads_a_crowd_around_its_middle_and_moves_nothing_else() {
        let got = spread_labels(&[0.0, 148.0, 150.0, 152.0, 300.0], 40.0, 0.0, 300.0);
        for (got, want) in got.iter().zip([0.0, 110.0, 150.0, 190.0, 300.0]) {
            assert!((got - want).abs() < 0.001, "{got}, want {want}");
        }
    }

    #[test]
    fn spread_labels_stays_in_bounds_and_in_order() {
        for ys in [[0.0f32; 5], [300.0; 5], [0.0, 1.0, 2.0, 299.0, 300.0], [290.0, 291.0, 292.0, 299.0, 300.0]] {
            let got = spread_labels(&ys, 46.0, 0.0, 300.0);
            assert_eq!(got.len(), 5);
            assert!(got[0] >= -0.001 && got[4] <= 300.001, "{ys:?} → {got:?}");
            assert!(got.windows(2).all(|w| w[1] - w[0] >= 45.999), "{ys:?} → {got:?}");
        }
        assert!(spread_labels(&[], 46.0, 0.0, 300.0).is_empty());
    }

    #[test]
    fn thousands_are_separated() {
        for (v, want) in [(0.0, "0"), (999.0, "999"), (1000.0, "1,000"), (1_199_233.5, "1,199,234")] {
            assert_eq!(format_thousands(v), want);
        }
    }

    /// Ink of `text` drawn alone, as offsets from its own top-left corner.
    fn shape_alone(text: &str, font: (&str, u32, FontStyle)) -> Vec<(i32, i32)> {
        let mut rgb = vec![0u8; 400 * 100 * 3];
        {
            let root = BitMapBackend::with_buffer(&mut rgb, (400, 100)).into_drawing_area();
            root.fill(&WHITE).unwrap();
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
        // Spread out, crowded (Q1 = min, Q3 = median), and all equal.
        let spread: Vec<u32> = (0..101).map(|i| 400_000 + i * 8_000).collect();
        let crowded = [vec![1_199_234; 60], vec![1_199_300; 41], vec![2_999_999]].concat();
        let equal = vec![528_416; 3];
        for scores in [spread, crowded, equal] {
            let col = column(&scores);
            for icon in [None, Some(portrait())] {
                let (w, h, rgba) = render_column_card_rgba(&col, icon.as_ref()).unwrap();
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
                let true_ys: Vec<f32> = values
                    .iter()
                    .map(|(_, v)| match col.max == col.min {
                        true => top as f32 + PLOT_H as f32 / 2.0,
                        false => top as f32 + ((col.max as f64 - v) / range) as f32 * PLOT_H as f32,
                    })
                    .collect();
                let bottom = (top + PLOT_H) as f32;
                let mut rows: Vec<(&str, f64, i32)> = values
                    .iter()
                    .zip(spread_labels(&true_ys, ROW_GAP, top as f32, bottom))
                    .map(|((name, v), y)| (*name, *v, y.round() as i32))
                    .collect();
                rows.push(("平均", col.mean, top + PLOT_H + MEAN_GAP));
                let half = ROW_GAP as i32 / 2;
                for (name, value, y) in rows {
                    let ys = (y - half, y + half);
                    let name_font = (fonts::TEXT, NAME_PX, FontStyle::Normal);
                    let name_ink = ink(&rgb, w, (NAME_X - 5, NAME_X + 80), ys);
                    assert!(name_ink == shape_alone(name, name_font), "name {name} at {y}");
                    let value_font = (fonts::NUMBER, VALUE_PX, FontStyle::Bold);
                    let value_ink = ink(&rgb, w, (NAME_X + 80, w), ys);
                    let want = shape_alone(&format_thousands(value), value_font);
                    assert!(value_ink == want, "{name}: value {value} at {y}");
                }
            }
        }
    }

    #[test]
    fn leaders_join_each_part_of_the_box_to_its_row() {
        // Uneven on purpose, so no part can pass for another.
        let col = column(&[[100_000].repeat(20), (0..81).map(|i| 300_000 + i * 5_000).collect(), vec![900_000]].concat());
        let (w, _, rgba) = render_column_card_rgba(&col, None).unwrap();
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
        let box_right = MARGIN + (PLOT_W as f64 * (0.5 + BOX_HALF_WIDTH)) as i32;
        for v in [col.max as f64, col.quartile_3, col.median, col.quartile_1, col.min as f64] {
            assert!(near(box_right + 20, y_of(v), LEADER_COLOR), "no leader at {v}");
        }
        let off_centre = PLOT_CENTER_X + 40;
        assert!(near(off_centre, y_of(col.median), MEDIAN_COLOR), "median line");
        let green = STAGE_COLORS[1];
        for v in [col.quartile_3, col.quartile_1] {
            assert!(near(off_centre, y_of(v), green), "box edge at {v}");
        }
        assert!(near(PLOT_CENTER_X + 30, y_of(col.max as f64), WHISKER_COLOR), "cap");
    }

    #[test]
    fn header_has_the_portrait_or_else_the_label_above_the_box_and_the_run_count() {
        let col = column(&[500_000; 1234]);
        let w = CARD_W as i32;
        let rgb = |icon: Option<&ColumnIcon>| -> Vec<u8> {
            let (_, _, rgba) = render_column_card_rgba(&col, icon).unwrap();
            rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
        };
        let count_font = (fonts::NUMBER, COUNT_PX, FontStyle::Normal);
        let label_font = (fonts::TEXT, LABEL_PX, FontStyle::Bold);

        let icon = portrait();
        let card = rgb(Some(&icon));
        let px = |x: i32, y: i32| card[((y * w + x) * 3) as usize..][..3].to_vec();
        // Centred on the box and whole, with the stage alone to its left.
        let left = PLOT_CENTER_X - icon.0 as i32 / 2;
        let (right, bottom) = (left + icon.0 as i32, MARGIN + icon.1 as i32);
        for (x, y) in [(left, MARGIN), (right - 1, bottom - 1)] {
            assert_eq!(px(x, y), [10, 90, 200], "portrait at {x},{y}");
        }
        let stage_font = (fonts::TEXT, STAGE_PX, FontStyle::Bold);
        let stage = ink(&card, w, (0, left - 8), (MARGIN, bottom));
        assert!(stage == shape_alone("S2", stage_font), "stage");
        for y in MARGIN..bottom {
            for x in (0..MARGIN - 2).chain(left - 8..left).chain(right..NAME_X) {
                assert_eq!(px(x, y), [255; 3], "beside the portrait at {x},{y}");
            }
        }
        let count = ink(&card, w, (NAME_X, w), (MARGIN, bottom));
        assert!(count == shape_alone("n=1,234", count_font), "count");

        let card = rgb(None);
        let ys = (MARGIN, MARGIN + TEXT_HEADER_H);
        let count = ink(&card, w, (NAME_X, w), ys);
        assert!(count == shape_alone("n=1,234", count_font), "count without portrait");
        assert!(ink(&card, w, (0, NAME_X), ys) == shape_alone("S2C3", label_font), "label");
        let inked = |x: &i32| (ys.0..ys.1).any(|y| card[((y * w + x) * 3) as usize] < 110);
        let (l, r) = ((0..NAME_X).find(inked).unwrap(), (0..NAME_X).rev().find(inked).unwrap());
        assert!(((l + r) / 2 - PLOT_CENTER_X).abs() <= 3, "label spans {l}..{r}");
    }

    #[test]
    fn no_runs_does_not_panic() {
        let stats = DataSetStats::from_score_rows(&[]);
        for col in &stats.columns {
            render_column_card_rgba(col, None).unwrap();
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
        let wide: Vec<u32> = (0..522u32).map(|i| 414_000 + (i * 7_919) % 785_234).collect();
        let tight = [vec![1_199_234; 60], vec![1_199_300; 41], vec![2_999_999]].concat();
        let dir = std::env::temp_dir();
        for (name, scores, icon) in [
            ("wide", wide.clone(), icons.as_ref().map(|i| i.0[5].clone())),
            ("tight", tight, icons.as_ref().map(|i| i.0[5].clone())),
            ("plain", wide, None),
        ] {
            let (w, h, rgba) = render_column_card_rgba(&column(&scores), icon.as_ref()).unwrap();
            let file = dir.join(format!("card_{name}.png"));
            image::RgbaImage::from_raw(w, h, rgba).unwrap().save(&file).unwrap();
            println!("wrote {}", file.display());
        }
    }
}
