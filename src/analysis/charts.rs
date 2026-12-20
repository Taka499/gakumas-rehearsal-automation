//! Chart generation using plotters.
//!
//! Generates per-character charts with box plot, distribution histogram, and statistics table.
//! Styling is configurable via chart_config.json.

use super::config::ChartConfig;
use super::csv_reader::DataSet;
use super::fonts;
use super::statistics::ColumnStats;
use anyhow::{Context, Result};
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};
use std::path::Path;

/// Minimum bucket size for histogram distribution.
const MIN_BUCKET_SIZE: u32 = 1000;

/// Calculate bucket size based on data range.
/// Formula: MIN_BUCKET_SIZE * max(floor((max - min) / MIN_BUCKET_SIZE / 100), 1)
fn calculate_bucket_size(min_score: u32, max_score: u32) -> u32 {
    let range = max_score.saturating_sub(min_score);
    let factor = (range / MIN_BUCKET_SIZE / 100).max(1);
    MIN_BUCKET_SIZE * factor
}

/// Build histogram buckets from raw values.
/// Returns (bucket_starts, counts) where bucket_starts[i] is the start of bucket i.
fn build_histogram(values: &[u32], bucket_size: u32) -> (Vec<u32>, Vec<u32>) {
    if values.is_empty() || bucket_size == 0 {
        return (vec![], vec![]);
    }

    let min_val = *values.iter().min().unwrap();
    let max_val = *values.iter().max().unwrap();

    // Align bucket start to bucket_size boundary
    let bucket_start = (min_val / bucket_size) * bucket_size;
    let bucket_end = ((max_val / bucket_size) + 1) * bucket_size;
    let num_buckets = ((bucket_end - bucket_start) / bucket_size) as usize;

    let mut counts = vec![0u32; num_buckets];

    for &val in values {
        let bucket_idx = ((val - bucket_start) / bucket_size) as usize;
        if bucket_idx < counts.len() {
            counts[bucket_idx] += 1;
        }
    }

    let bucket_starts: Vec<u32> = (0..num_buckets)
        .map(|i| bucket_start + (i as u32) * bucket_size)
        .collect();

    (bucket_starts, counts)
}

/// Generate a combined chart for a single column (stage/criterion).
/// Contains: statistics table (top), box plot (left), histogram (right).
pub fn generate_column_chart(
    column_name: &str,
    values: &[u32],
    stats: &ColumnStats,
    total_runs: usize,
    output_path: &Path,
    config: &ChartConfig,
) -> Result<()> {
    fonts::register()?;
    let root = BitMapBackend::new(
        output_path,
        (config.layout.chart_width, config.layout.chart_height),
    )
    .into_drawing_area();
    root.fill(&WHITE)
        .context("Failed to fill chart background")?;

    // Split into: title area, table area, chart area
    let (title_area, rest) = root.split_vertically(config.layout.title_height);
    let (table_area, chart_area) = rest.split_vertically(config.layout.table_height);

    // Draw title with sample count
    let title = format!("{} Distribution", column_name);
    let sample_count = format!("(n = {})", total_runs);
    let title_font = (fonts::TEXT, config.font.title_size)
        .into_font()
        .style(FontStyle::Bold);
    let title_y = 10 + fonts::drop_px(fonts::TEXT, config.font.title_size);
    title_area.draw_text(&title, &title_font.color(&BLACK), (20, title_y))?;
    // Draw sample count on the right side (same style and margin as title)
    let sample_style = title_font.color(&BLACK).pos(Pos::new(HPos::Right, VPos::Top));
    let sample_x = config.layout.chart_width as i32 - 20;
    title_area.draw_text(&sample_count, &sample_style, (sample_x, title_y))?;

    // Draw statistics table at top
    draw_stats_table_top(&table_area, stats, config)?;

    // Split chart area into box plot (left) and histogram (right)
    let (box_area, hist_area) = chart_area.split_horizontally(config.layout.box_plot_width);

    // Draw box plot
    draw_box_plot(&box_area, values, stats, config)?;

    // Draw histogram with legend
    draw_histogram(&hist_area, values, stats, total_runs, config)?;

    root.present().context("Failed to save chart")?;
    Ok(())
}

/// Draw box plot in the given area with configurable colors.
fn draw_box_plot(
    area: &DrawingArea<BitMapBackend, plotters::coord::Shift>,
    values: &[u32],
    stats: &ColumnStats,
    config: &ChartConfig,
) -> Result<()> {
    if values.is_empty() {
        return Ok(());
    }

    // Get colors from config
    let light_gray_bg = RGBColor(
        config.colors.light_gray_bg[0],
        config.colors.light_gray_bg[1],
        config.colors.light_gray_bg[2],
    );
    let grid_color = RGBColor(
        config.colors.grid_color[0],
        config.colors.grid_color[1],
        config.colors.grid_color[2],
    );
    let orange_primary = RGBColor(
        config.colors.orange_primary[0],
        config.colors.orange_primary[1],
        config.colors.orange_primary[2],
    );
    let orange_header = RGBColor(
        config.colors.orange_header[0],
        config.colors.orange_header[1],
        config.colors.orange_header[2],
    );

    // Fill background with light gray
    area.fill(&light_gray_bg)?;

    let min_val = stats.min as f64;
    let max_val = stats.max as f64;
    let range = max_val - min_val;
    let y_min = (min_val - range * 0.1).max(0.0);
    let y_max = max_val + range * 0.1;

    let mut chart = ChartBuilder::on(area)
        .caption(
            "Box Plot",
            (fonts::TEXT, config.font.box_plot_caption_size),
        )
        .margin(15)
        .x_label_area_size(30)
        .y_label_area_size(70)
        .build_cartesian_2d(0.0f64..2.0f64, y_min..y_max)
        .context("Failed to build box plot")?;

    chart
        .configure_mesh()
        .disable_x_mesh()
        .disable_x_axis()
        .y_desc("Score")
        .label_style((fonts::NUMBER, 12))
        .y_label_offset(fonts::drop_px(fonts::NUMBER, 12))
        .axis_desc_style((fonts::TEXT, 12))
        .y_label_formatter(&|y| format!("{:.0}", y))
        .light_line_style(grid_color)
        .bold_line_style(grid_color.mix(0.8))
        .draw()
        .context("Failed to draw mesh")?;

    let x_center = 1.0;
    let box_width = 0.4;

    // Gray for whiskers
    let whisker_color = RGBColor(100, 100, 100);

    // Box fill (Q1 to Q3)
    chart.draw_series(std::iter::once(Rectangle::new(
        [
            (x_center - box_width, stats.quartile_1),
            (x_center + box_width, stats.quartile_3),
        ],
        orange_primary.mix(0.5).filled(),
    )))?;

    // Box outline
    chart.draw_series(std::iter::once(Rectangle::new(
        [
            (x_center - box_width, stats.quartile_1),
            (x_center + box_width, stats.quartile_3),
        ],
        orange_header.stroke_width(2),
    )))?;

    // Median line (darker orange)
    chart.draw_series(std::iter::once(PathElement::new(
        vec![
            (x_center - box_width, stats.median),
            (x_center + box_width, stats.median),
        ],
        orange_header.stroke_width(3),
    )))?;

    // Lower whisker
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center, min_val), (x_center, stats.quartile_1)],
        whisker_color.stroke_width(2),
    )))?;

    // Upper whisker
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center, stats.quartile_3), (x_center, max_val)],
        whisker_color.stroke_width(2),
    )))?;

    // Min cap
    let cap_width = 0.25;
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center - cap_width, min_val), (x_center + cap_width, min_val)],
        whisker_color.stroke_width(2),
    )))?;

    // Max cap
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center - cap_width, max_val), (x_center + cap_width, max_val)],
        whisker_color.stroke_width(2),
    )))?;

    Ok(())
}

/// Draw histogram in the given area with configurable colors and legend.
fn draw_histogram(
    area: &DrawingArea<BitMapBackend, plotters::coord::Shift>,
    values: &[u32],
    stats: &ColumnStats,
    total_runs: usize,
    config: &ChartConfig,
) -> Result<()> {
    if values.is_empty() {
        return Ok(());
    }

    // Get colors from config
    let light_gray_bg = RGBColor(
        config.colors.light_gray_bg[0],
        config.colors.light_gray_bg[1],
        config.colors.light_gray_bg[2],
    );
    let grid_color = RGBColor(
        config.colors.grid_color[0],
        config.colors.grid_color[1],
        config.colors.grid_color[2],
    );
    let orange_primary = RGBColor(
        config.colors.orange_primary[0],
        config.colors.orange_primary[1],
        config.colors.orange_primary[2],
    );
    let orange_header = RGBColor(
        config.colors.orange_header[0],
        config.colors.orange_header[1],
        config.colors.orange_header[2],
    );

    // Fill background with light gray
    area.fill(&light_gray_bg)?;

    let bucket_size = calculate_bucket_size(stats.min, stats.max);
    let (bucket_starts, counts) = build_histogram(values, bucket_size);

    if bucket_starts.is_empty() {
        return Ok(());
    }

    let max_count = *counts.iter().max().unwrap_or(&1);
    let x_min = bucket_starts[0] as f64;
    let x_max = (bucket_starts.last().unwrap() + bucket_size) as f64;

    let mut chart = ChartBuilder::on(area)
        .margin(15)
        .margin_top(40) // Extra space for legend
        .x_label_area_size(40)
        .y_label_area_size(50)
        .build_cartesian_2d(x_min..x_max, 0u32..(max_count + 1))
        .context("Failed to build histogram")?;

    chart
        .configure_mesh()
        .x_desc("Score")
        .y_desc("Count")
        .label_style((fonts::NUMBER, 12))
        .y_label_offset(fonts::drop_px(fonts::NUMBER, 12))
        .axis_desc_style((fonts::TEXT, 12))
        .x_label_formatter(&|x| format!("{:.0}", x))
        .light_line_style(grid_color)
        .bold_line_style(grid_color.mix(0.8))
        .draw()
        .context("Failed to draw mesh")?;

    // Draw bars with orange color
    for (i, &start) in bucket_starts.iter().enumerate() {
        let count = counts[i];
        if count > 0 {
            chart.draw_series(std::iter::once(Rectangle::new(
                [
                    (start as f64, 0u32),
                    ((start + bucket_size) as f64, count),
                ],
                orange_primary.filled(),
            )))?;
            // Bar outline (slightly darker)
            chart.draw_series(std::iter::once(Rectangle::new(
                [
                    (start as f64, 0u32),
                    ((start + bucket_size) as f64, count),
                ],
                orange_header.stroke_width(1),
            )))?;
        }
    }

    // Draw legend at top
    let legend_text = format!("Score (n={})", total_runs);
    let legend_x = 200;
    let legend_y = 5;

    // Legend color box
    area.draw(&Rectangle::new(
        [(legend_x, legend_y), (legend_x + 20, legend_y + 14)],
        orange_primary.filled(),
    ))?;
    area.draw(&Rectangle::new(
        [(legend_x, legend_y), (legend_x + 20, legend_y + 14)],
        orange_header.stroke_width(1),
    ))?;

    // Legend text
    area.draw_text(
        &legend_text,
        &(fonts::TEXT, config.font.legend_size).into_font().color(&BLACK),
        (legend_x + 25, legend_y + fonts::drop_px(fonts::TEXT, config.font.legend_size)),
    )?;

    Ok(())
}

/// Draw statistics table at top with configurable orange header style.
/// Shows: Min, Average, Median, Max
fn draw_stats_table_top(
    area: &DrawingArea<BitMapBackend, plotters::coord::Shift>,
    stats: &ColumnStats,
    config: &ChartConfig,
) -> Result<()> {
    // Get colors from config
    let orange_header = RGBColor(
        config.colors.orange_header[0],
        config.colors.orange_header[1],
        config.colors.orange_header[2],
    );
    let grid_color = RGBColor(
        config.colors.grid_color[0],
        config.colors.grid_color[1],
        config.colors.grid_color[2],
    );

    let (width, height) = area.dim_in_pixel();
    let col_width = width as i32 / 4;
    let header_height = config.layout.table_header_height;
    let value_height = height as i32 - header_height;

    let headers = ["Min", "Average", "Median", "Max"];
    let values = [
        format!("{}", stats.min),
        format!("{:.0}", stats.mean),
        format!("{:.0}", stats.median),
        format!("{}", stats.max),
    ];

    let header_font = (fonts::TEXT, config.font.table_header_size)
        .into_font()
        .style(FontStyle::Bold);
    let value_font = (fonts::NUMBER, config.font.table_value_size)
        .into_font()
        .style(FontStyle::Bold);

    let centered = Pos::new(HPos::Center, VPos::Top);

    for (i, (header, value)) in headers.iter().zip(values.iter()).enumerate() {
        let x_start = i as i32 * col_width;

        // Draw orange header background
        area.draw(&Rectangle::new(
            [(x_start, 0), (x_start + col_width, header_height)],
            orange_header.filled(),
        ))?;

        // Draw header border (right side)
        if i < 3 {
            area.draw(&PathElement::new(
                vec![
                    (x_start + col_width, 0),
                    (x_start + col_width, header_height),
                ],
                RGBColor(200, 100, 20).stroke_width(1),
            ))?;
        }

        // Draw header text (white, centered)
        // Moved up where a large font would push a "g" past the row.
        let header_text_y = (5 + fonts::drop_px(fonts::TEXT, config.font.table_header_size))
            .min(header_height - fonts::text_reach_px(config.font.table_header_size));
        area.draw_text(
            header,
            &header_font.color(&WHITE).pos(centered),
            (x_start + col_width / 2, header_text_y),
        )?;

        // Draw value background (white with border)
        area.draw(&Rectangle::new(
            [(x_start, header_height), (x_start + col_width, header_height + value_height)],
            WHITE.filled(),
        ))?;

        // Draw value cell border
        area.draw(&Rectangle::new(
            [(x_start, header_height), (x_start + col_width, header_height + value_height)],
            grid_color.stroke_width(1),
        ))?;

        // Draw value text (centered)
        let value_text_y = header_height + (value_height - config.font.table_value_size as i32) / 2
            + fonts::drop_px(fonts::NUMBER, config.font.table_value_size);
        area.draw_text(
            value,
            &value_font.color(&BLACK).pos(centered),
            (x_start + col_width / 2, value_text_y),
        )?;
    }

    Ok(())
}

/// Generate all column charts (9 charts total).
pub fn generate_all_charts(
    data: &DataSet,
    stats: &super::statistics::DataSetStats,
    output_dir: &Path,
    config: &ChartConfig,
) -> Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();

    for stage in 0..3 {
        for criterion in 0..3 {
            let idx = stage * 3 + criterion;
            let col_stats = &stats.columns[idx];
            let values = data.column_values(stage, criterion);
            let column_name = format!("S{}C{}", stage + 1, criterion + 1);
            let filename = format!("chart_{}.png", column_name.to_lowercase());
            let output_path = output_dir.join(&filename);

            generate_column_chart(
                &column_name,
                &values,
                col_stats,
                stats.total_runs,
                &output_path,
                config,
            )?;

            paths.push(output_path);
        }
    }

    Ok(paths)
}

/// Per-stage box colours shared by the on-disk combined plot and the live
/// in-memory plot (Stage 1 red, Stage 2 green, Stage 3 blue).
pub(crate) const STAGE_COLORS: [RGBColor; 3] = [
    RGBColor(220, 80, 80),
    RGBColor(80, 180, 80),
    RGBColor(80, 120, 200),
];
/// Whisker/cap line colour.
pub(super) const WHISKER_COLOR: RGBColor = RGBColor(80, 80, 80);
/// Median line colour.
pub(super) const MEDIAN_COLOR: RGBColor = RGBColor(200, 50, 50);
/// Box half-width and whisker-cap half-width, in x-axis units (one column = 1.0).
pub(super) const BOX_HALF_WIDTH: f64 = 0.35;
pub(super) const CAP_HALF_WIDTH: f64 = 0.2;

/// Stroke widths for one nine-box rendering. The live plot uses thicker
/// strokes than the on-disk plot because its 1200px image is downscaled to
/// the GUI panel width.
pub(super) struct BoxStrokes {
    pub(super) outline: u32,
    pub(super) median: u32,
    pub(super) whisker: u32,
}

/// A chart with plain numeric axes, as the box plots use.
pub(super) type BoxChart<'a, DB> = ChartContext<
    'a,
    DB,
    Cartesian2d<plotters::coord::types::RangedCoordf64, plotters::coord::types::RangedCoordf64>,
>;

/// Draws the nine box plots onto a prepared chart whose x-range is 0.0..9.0 and
/// whose y-range already spans the data. Shared by `generate_combined_box_plot`
/// (file) and `render_live_box_plot_rgba` (in-memory RGBA); only stroke widths
/// differ.
fn draw_nine_boxes<DB>(
    chart: &mut BoxChart<'_, DB>,
    stats: &super::statistics::DataSetStats,
    strokes: BoxStrokes,
) -> Result<()>
where
    DB: DrawingBackend,
    DB::ErrorType: 'static,
{
    for (idx, col_stats) in stats.columns.iter().enumerate() {
        draw_box(chart, idx as f64 + 0.5, idx / 3, col_stats, &strokes)?;
    }
    Ok(())
}

/// Draws one box plot (box fill, outline, median, whiskers, caps) centred on
/// `x_center`, in the colour of `stage` (0-based). The share card draws its box
/// with this too, so it looks like the figure it was copied from.
pub(super) fn draw_box<DB>(
    chart: &mut BoxChart<'_, DB>,
    x_center: f64,
    stage: usize,
    col_stats: &ColumnStats,
    strokes: &BoxStrokes,
) -> Result<()>
where
    DB: DrawingBackend,
    DB::ErrorType: 'static,
{
    let box_color = STAGE_COLORS[stage];

    let min_val = col_stats.min as f64;
    let max_val = col_stats.max as f64;

    // Box fill (Q1 to Q3)
    chart.draw_series(std::iter::once(Rectangle::new(
        [
            (x_center - BOX_HALF_WIDTH, col_stats.quartile_1),
            (x_center + BOX_HALF_WIDTH, col_stats.quartile_3),
        ],
        box_color.mix(0.4).filled(),
    )))?;

    // Box outline
    chart.draw_series(std::iter::once(Rectangle::new(
        [
            (x_center - BOX_HALF_WIDTH, col_stats.quartile_1),
            (x_center + BOX_HALF_WIDTH, col_stats.quartile_3),
        ],
        box_color.stroke_width(strokes.outline),
    )))?;

    // Median line
    chart.draw_series(std::iter::once(PathElement::new(
        vec![
            (x_center - BOX_HALF_WIDTH, col_stats.median),
            (x_center + BOX_HALF_WIDTH, col_stats.median),
        ],
        MEDIAN_COLOR.stroke_width(strokes.median),
    )))?;

    // Lower whisker
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center, min_val), (x_center, col_stats.quartile_1)],
        WHISKER_COLOR.stroke_width(strokes.whisker),
    )))?;

    // Upper whisker
    chart.draw_series(std::iter::once(PathElement::new(
        vec![(x_center, col_stats.quartile_3), (x_center, max_val)],
        WHISKER_COLOR.stroke_width(strokes.whisker),
    )))?;

    // Min cap
    chart.draw_series(std::iter::once(PathElement::new(
        vec![
            (x_center - CAP_HALF_WIDTH, min_val),
            (x_center + CAP_HALF_WIDTH, min_val),
        ],
        WHISKER_COLOR.stroke_width(strokes.whisker),
    )))?;

    // Max cap
    chart.draw_series(std::iter::once(PathElement::new(
        vec![
            (x_center - CAP_HALF_WIDTH, max_val),
            (x_center + CAP_HALF_WIDTH, max_val),
        ],
        WHISKER_COLOR.stroke_width(strokes.whisker),
    )))?;

    Ok(())
}

/// Generate a combined box plot showing all 9 columns side by side.
/// One idol portrait ready for plotters: `(width, height, rgb_bytes)` with
/// `rgb_bytes.len() == width * height * 3`. Raw RGB (not `DynamicImage`)
/// because plotters 0.3.7 links `image` 0.24 while the app uses 0.25.
pub type ColumnIcon = (u32, u32, Vec<u8>);

/// The nine column portraits, row-major (S1C1 … S3C3), cropped from a
/// session's `start_page.png` by `automation::lineup::column_icons_from_page`.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnIcons(pub [ColumnIcon; 9]);

impl ColumnIcons {
    /// Tallest icon; the label strip is sized from it.
    pub fn max_height(&self) -> u32 {
        self.0.iter().map(|(_, h, _)| *h).max().unwrap_or(0)
    }
}

/// Vertical padding around the icon and between icon and text in a label strip.
const ICON_STRIP_PAD: i32 = 6;

/// Height of the column-label strip under a nine-box chart: text only, or
/// icon + text when portraits are available.
fn label_strip_height(icons: Option<&ColumnIcons>, text_only: u32, text_px: u32) -> u32 {
    match icons {
        None => text_only,
        Some(ic) => (ICON_STRIP_PAD as u32) * 3 + ic.max_height() + text_px,
    }
}

/// Width of both nine-box canvases, and the plotters margins around their
/// plotting area (the rectangle data coordinates map onto).
const NINE_BOX_W: u32 = 1200;
const NINE_BOX_MARGIN: u32 = 20;
const NINE_BOX_Y_LABELS: u32 = 80;

/// Horizontal extent `(left, right)` of column `k` (0 = S1C1 … 8 = S3C3) on a
/// nine-box canvas, in canvas pixels. The one source for where a column is:
/// boxes, portraits, labels and the GUI's hit-testing all follow it.
pub fn column_x_range(k: usize) -> (f32, f32) {
    let left = (NINE_BOX_MARGIN + NINE_BOX_Y_LABELS) as f32;
    let col_w = ((NINE_BOX_W - NINE_BOX_MARGIN) as f32 - left) / 9.0;
    (left + k as f32 * col_w, left + (k + 1) as f32 * col_w)
}

/// Centre of column `k`, where its box is drawn.
fn column_center_x(k: usize) -> i32 {
    let (left, right) = column_x_range(k);
    ((left + right) / 2.0).round() as i32
}

/// Where the live figure's parts sit, in canvas pixels, so the GUI can place
/// overlays on them. Built from the same values the renderer draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveFigureGeometry {
    pub width: u32,
    pub height: u32,
    /// `(x, y, w, h)` of each portrait; `None` when the figure has text labels only.
    pub portraits: Option<[(i32, i32, u32, u32); 9]>,
}

pub fn live_figure_geometry(icons: Option<&ColumnIcons>) -> LiveFigureGeometry {
    let strip_h = label_strip_height(icons, LIVE_PLOT_H - LIVE_PLOT_SPLIT_Y, LIVE_ICON_TEXT_PX);
    LiveFigureGeometry {
        width: NINE_BOX_W,
        height: LIVE_PLOT_SPLIT_Y + strip_h,
        portraits: icons.map(|ic| {
            std::array::from_fn(|k| {
                let (w, h, _) = &ic.0[k];
                (portrait_x(k, *w), LIVE_PLOT_SPLIT_Y as i32 + ICON_STRIP_PAD, *w, *h)
            })
        }),
    }
}

impl LiveFigureGeometry {
    /// Where a copy mark goes on column `k`'s label, as `(centre x, centre y,
    /// side)`: the portrait's top-right corner, or beside the text label.
    pub fn copy_mark(&self, k: usize) -> (f32, f32, f32) {
        match &self.portraits {
            Some(portraits) => {
                let (x, y, w, _) = portraits[k];
                ((x + w as i32 - 2) as f32, (y + 6) as f32, 30.0)
            }
            None => {
                let y = LIVE_PLOT_SPLIT_Y as i32 + LIVE_TEXT_LABEL_Y + LIVE_TEXT_LABEL_PX as i32 / 2;
                ((column_center_x(k) + 48) as f32, y as f32, 20.0)
            }
        }
    }
}

/// Left edge of a `w`-wide portrait centred under column `k`'s box.
fn portrait_x(k: usize, w: u32) -> i32 {
    column_center_x(k) - w as i32 / 2
}

/// Draws the nine column labels into `lower` (its local origin is its top-left),
/// centred under each box. With `icons`, each portrait is drawn first and the
/// `S1C1` text follows beneath in `text_px` size; without, only the text is drawn
/// in `text_only_px` at `text_only_y`.
fn draw_column_labels<DB: DrawingBackend>(
    lower: &DrawingArea<DB, plotters::coord::Shift>,
    icons: Option<&ColumnIcons>,
    text_only_px: u32,
    text_only_style: FontStyle,
    text_only_y: i32,
    text_px: u32,
) -> Result<()>
where
    DB::ErrorType: 'static,
{
    let labels = ["S1C1", "S1C2", "S1C3", "S2C1", "S2C2", "S2C3", "S3C1", "S3C2", "S3C3"];
    let centered = Pos::new(HPos::Center, VPos::Top);
    for (idx, label) in labels.iter().enumerate() {
        let center_x = column_center_x(idx);
        match icons {
            None => {
                let font = (fonts::TEXT, text_only_px, text_only_style).into_font();
                lower
                    .draw_text(
                        label,
                        &font.color(&BLACK).pos(centered),
                        (center_x, text_only_y + fonts::drop_px(fonts::TEXT, text_only_px)),
                    )
                    .map_err(|e| anyhow::anyhow!("label draw failed: {}", e))?;
            }
            Some(ic) => {
                let (w, h, rgb) = &ic.0[idx];
                if let Some(el) = BitMapElement::with_owned_buffer(
                    (portrait_x(idx, *w), ICON_STRIP_PAD),
                    (*w, *h),
                    rgb.clone(),
                ) {
                    lower
                        .draw(&el)
                        .map_err(|e| anyhow::anyhow!("icon draw failed: {}", e))?;
                }
                let text_y = ICON_STRIP_PAD * 2
                    + ic.max_height() as i32
                    + fonts::drop_px(fonts::TEXT, text_px);
                let font = (fonts::TEXT, text_px, FontStyle::Bold).into_font();
                lower
                    .draw_text(label, &font.color(&BLACK).pos(centered), (center_x, text_y))
                    .map_err(|e| anyhow::anyhow!("label draw failed: {}", e))?;
            }
        }
    }
    Ok(())
}

/// Text size of the `S1C1` labels drawn beneath portraits in the on-disk chart.
const COMBINED_ICON_TEXT_PX: u32 = 16;

pub fn generate_combined_box_plot(
    stats: &super::statistics::DataSetStats,
    output_path: &Path,
    _config: &ChartConfig, // Reserved for future use
    icons: Option<&ColumnIcons>,
) -> Result<()> {
    fonts::register()?;
    // 650 px of chart + a label strip (50 px text-only; taller with portraits).
    let strip_h = label_strip_height(icons, 50, COMBINED_ICON_TEXT_PX);
    let root = BitMapBackend::new(output_path, (NINE_BOX_W, 650 + strip_h)).into_drawing_area();
    root.fill(&WHITE)
        .context("Failed to fill chart background")?;

    // Find global min/max across all columns for Y-axis scaling
    let global_min = stats
        .columns
        .iter()
        .map(|c| c.min)
        .min()
        .unwrap_or(0) as f64;
    let global_max = stats
        .columns
        .iter()
        .map(|c| c.max)
        .max()
        .unwrap_or(100) as f64;

    let range = global_max - global_min;
    let y_min = (global_min - range * 0.05).max(0.0);
    let y_max = global_max + range * 0.05;

    let title = format!("Score Distribution ({} runs)", stats.total_runs);

    // Split into chart area and label area at bottom
    let (upper, lower) = root.split_vertically(650);

    let mut chart = ChartBuilder::on(&upper)
        .caption(&title, (fonts::TEXT, 24))
        .margin(NINE_BOX_MARGIN)
        .x_label_area_size(10)
        .y_label_area_size(NINE_BOX_Y_LABELS)
        .build_cartesian_2d(0.0f64..9.0f64, y_min..y_max)
        .context("Failed to build combined box plot")?;

    chart
        .configure_mesh()
        .disable_x_mesh()
        .disable_x_axis()
        .y_desc("Score")
        .label_style((fonts::NUMBER, 12))
        .y_label_offset(fonts::drop_px(fonts::NUMBER, 12))
        .axis_desc_style((fonts::TEXT, 12))
        .y_label_formatter(&|y| format!("{:.0}", y))
        .draw()
        .context("Failed to draw mesh")?;

    // Column labels (portrait + text when a start page exists, else text only).
    draw_column_labels(&lower, icons, 16, FontStyle::Normal, 5, COMBINED_ICON_TEXT_PX)?;

    draw_nine_boxes(
        &mut chart,
        stats,
        BoxStrokes {
            outline: 2,
            median: 2,
            whisker: 1,
        },
    )?;

    root.present().context("Failed to save combined box plot")?;
    Ok(())
}

/// Canvas dimensions for the live in-run distribution figure. The figure shows only
/// the nine box plots (no per-column statistics text — those are rendered as a live
/// table in the GUI instead), so it is shorter than the on-disk combined plot.
const LIVE_PLOT_H: u32 = 620;
/// Y of the split between the box-plot area and the column-label strip.
const LIVE_PLOT_SPLIT_Y: u32 = 550;
/// Text size and top (below the split) of the labels when there are no portraits.
const LIVE_TEXT_LABEL_PX: u32 = 28;
const LIVE_TEXT_LABEL_Y: i32 = 12;
/// Text size of the `S1C1` labels drawn beneath portraits in the live figure
/// (smaller than the 28 px text-only labels; the portrait carries the identity).
const LIVE_ICON_TEXT_PX: u32 = 22;
/// Portrait height requested for the live figure (the 1200 px canvas is
/// downscaled to the panel, so this lands at roughly 60 px on screen).
pub const LIVE_ICON_HEIGHT: u32 = 96;
/// Portrait height for the on-disk combined chart (shown at native size).
pub const COMBINED_ICON_HEIGHT: u32 = 80;

/// Render the combined nine-box distribution into an RGBA8 pixel buffer.
///
/// Returns `(width, height, rgba_bytes)` with `rgba_bytes.len() == width*height*4`,
/// ready for `egui::ColorImage::from_rgba_unmultiplied`. No file is written. This
/// mirrors `generate_combined_box_plot` (same colors and box geometry) but targets an
/// in-memory buffer for the live GUI view. Per-column statistics are NOT drawn here;
/// the GUI shows them as a separate live-updating table (see `render_live_figure`).
pub fn render_live_box_plot_rgba(
    stats: &super::statistics::DataSetStats,
    icons: Option<&ColumnIcons>,
) -> Result<(u32, u32, Vec<u8>)> {
    fonts::register()?;
    // Text-only keeps today's 620 px canvas; with portraits the label strip grows.
    let plot_h = live_figure_geometry(icons).height;
    // plotters BitMapBackend writes RGB (3 bytes/pixel) into this buffer.
    let mut rgb = vec![0u8; (NINE_BOX_W * plot_h * 3) as usize];

    {
        let root =
            BitMapBackend::with_buffer(&mut rgb, (NINE_BOX_W, plot_h)).into_drawing_area();
        root.fill(&WHITE)
            .context("Failed to fill live chart background")?;

        // Global Y range across all columns (same approach as the on-disk figure).
        let global_min = stats.columns.iter().map(|c| c.min).min().unwrap_or(0) as f64;
        let global_max = stats.columns.iter().map(|c| c.max).max().unwrap_or(100) as f64;
        let range = (global_max - global_min).max(1.0);
        let y_min = (global_min - range * 0.05).max(0.0);
        let y_max = global_max + range * 0.05;

        let (upper, lower) = root.split_vertically(LIVE_PLOT_SPLIT_Y);

        let mut chart = ChartBuilder::on(&upper)
            .margin(NINE_BOX_MARGIN)
            .x_label_area_size(10)
            .y_label_area_size(NINE_BOX_Y_LABELS)
            .build_cartesian_2d(0.0f64..9.0f64, y_min..y_max)
            .context("Failed to build live box plot")?;

        // Fonts are sized generously because the 1200px-wide image is scaled down to
        // the panel width on screen; larger fonts here stay legible after downscaling.
        // Y-axis ticks use the same "k" abbreviation as the table.
        chart
            .configure_mesh()
            .disable_x_mesh()
            .disable_x_axis()
            .y_desc("Score")
            .axis_desc_style((fonts::TEXT, 22))
            .label_style((fonts::NUMBER, 22))
            .y_label_offset(fonts::drop_px(fonts::NUMBER, 22))
            .y_label_formatter(&|y| {
                if *y >= 1000.0 {
                    format!("{}k", (y / 1000.0).round() as i64)
                } else {
                    format!("{}", y.round() as i64)
                }
            })
            .draw()
            .context("Failed to draw live mesh")?;

        draw_nine_boxes(
            &mut chart,
            stats,
            BoxStrokes {
                outline: 3,
                median: 3,
                whisker: 2,
            },
        )?;

        // Column labels in the lower strip, centered under each box: portrait +
        // small text when a start page exists, else the bold 28 px text alone.
        // The lower area's local origin (0,0) is its top-left; the box area sits
        // above it.
        draw_column_labels(
            &lower,
            icons,
            LIVE_TEXT_LABEL_PX,
            FontStyle::Bold,
            LIVE_TEXT_LABEL_Y,
            LIVE_ICON_TEXT_PX,
        )?;

        root.present().context("Failed to render live box plot")?;
    }

    Ok((NINE_BOX_W, plot_h, rgb_to_rgba(&rgb)))
}

/// plotters writes RGB; egui and the clipboard want RGBA. Adds opaque alpha.
pub(super) fn rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3).flat_map(|px| [px[0], px[1], px[2], 255]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::statistics::DataSetStats;

    fn sample_rows() -> Vec<[[u32; 3]; 3]> {
        // A handful of rows with distinct per-column values so quartiles are non-trivial.
        vec![
            [[100, 200, 300], [400, 500, 600], [700, 800, 900]],
            [[110, 210, 310], [410, 510, 610], [710, 810, 910]],
            [[120, 220, 320], [420, 520, 620], [720, 820, 920]],
            [[130, 230, 330], [430, 530, 630], [730, 830, 930]],
            [[140, 240, 340], [440, 540, 640], [740, 840, 940]],
        ]
    }

    #[test]
    fn render_live_box_plot_returns_rgba_buffer() {
        let stats = DataSetStats::from_score_rows(&sample_rows());
        let (w, h, rgba) = render_live_box_plot_rgba(&stats, None).unwrap();
        assert_eq!(w, NINE_BOX_W);
        assert_eq!(h, LIVE_PLOT_H);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // Every 4th byte is the opaque alpha we appended.
        assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
    }

    #[test]
    fn render_live_box_plot_handles_empty() {
        // Zero usable rows must not panic (early-run case).
        let stats = DataSetStats::from_score_rows(&[]);
        let (w, h, rgba) = render_live_box_plot_rgba(&stats, None).unwrap();
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }

    /// Nine solid-colour 60×80 "portraits" standing in for real crops.
    fn fake_icons() -> ColumnIcons {
        ColumnIcons(std::array::from_fn(|i| {
            let (w, h) = (60u32, 80u32);
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for _ in 0..(w * h) {
                rgb.extend_from_slice(&[(i * 25) as u8, 90, (200 - i * 20) as u8]);
            }
            (w, h, rgb)
        }))
    }

    #[test]
    fn render_live_box_plot_with_icons_grows_label_strip_and_paints_them() {
        let stats = DataSetStats::from_score_rows(&sample_rows());
        let icons = fake_icons();
        let (w, h, rgba) = render_live_box_plot_rgba(&stats, Some(&icons)).unwrap();
        assert_eq!(w, NINE_BOX_W);
        assert!(h > LIVE_PLOT_H, "strip must grow to fit {}px icons", icons.max_height());
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // Every portrait is painted exactly where the geometry says, edge to
        // edge, and the geometry centres it on its column.
        let px = |x: i32, y: i32| {
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let geometry = live_figure_geometry(Some(&icons));
        assert_eq!((geometry.width, geometry.height), (w, h));
        for (k, (x, y, pw, ph)) in geometry.portraits.unwrap().into_iter().enumerate() {
            let colour = [(k * 25) as u8, 90, (200 - k * 20) as u8];
            let (right, mid) = (x + pw as i32, y + ph as i32 / 2);
            assert_eq!(px(x, mid), colour, "portrait {k} left edge");
            assert_eq!(px(right - 1, mid), colour, "portrait {k} right edge");
            assert_eq!(px(x - 1, mid), [255; 3], "left of portrait {k}");
            assert_eq!(px(right, mid), [255; 3], "right of portrait {k}");
            let (l, r) = column_x_range(k);
            assert!(((x + right) as f32 - (l + r)).abs() <= 2.0, "portrait {k} off centre");
        }
    }

    #[test]
    fn copy_marks_stay_in_their_column_and_off_the_text_labels() {
        for icons in [None, Some(fake_icons())] {
            let stats = DataSetStats::from_score_rows(&sample_rows());
            let (w, _, rgba) = render_live_box_plot_rgba(&stats, icons.as_ref()).unwrap();
            let geometry = live_figure_geometry(icons.as_ref());
            for k in 0..9 {
                let (x, y, side) = geometry.copy_mark(k);
                let (left, right) = column_x_range(k);
                assert!(x - side / 2.0 >= left && x + side / 2.0 <= right, "mark {k}");
                if icons.is_none() {
                    // Nothing of the figure lies under it.
                    let span = |c: f32| (c - side / 2.0) as u32..(c + side / 2.0) as u32;
                    for (px, py) in span(y).flat_map(|py| span(x).map(move |px| (px, py))) {
                        assert_eq!(rgba[((py * w + px) * 4) as usize], 255, "mark {k} on text");
                    }
                }
            }
        }
    }

    /// Bounding box `(left, top, right, bottom)` of the ink inside a rectangle.
    fn ink_box(
        img: &image::RgbImage,
        xs: std::ops::Range<u32>,
        ys: std::ops::Range<u32>,
        is_ink: fn(&[u8; 3]) -> bool,
    ) -> [u32; 4] {
        let hit: Vec<(u32, u32)> = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|(x, y)| is_ink(&img.get_pixel(*x, *y).0))
            .collect();
        let (l, r) = (hit.iter().map(|p| p.0).min().unwrap(), hit.iter().map(|p| p.0).max().unwrap());
        [l, hit[0].1, r, hit[hit.len() - 1].1]
    }

    #[test]
    fn column_chart_text_is_whole_and_aligned_horizontally() {
        fn dark(p: &[u8; 3]) -> bool {
            p.iter().all(|c| *c < 100)
        }
        fn white(p: &[u8; 3]) -> bool {
            p.iter().all(|c| *c > 240)
        }
        // The ink inside `b`, pixel by pixel, one string a row.
        fn shape(img: &image::RgbImage, b: [u32; 4], is_ink: fn(&[u8; 3]) -> bool) -> Vec<String> {
            let row = |y| (b[0]..=b[2]).map(move |x| if is_ink(&img.get_pixel(x, y).0) { '#' } else { '.' });
            (b[1]..=b[3]).map(|y| row(y).collect()).collect()
        }
        let config = ChartConfig::default();
        let header_bg = RGBColor(
            config.colors.orange_header[0],
            config.colors.orange_header[1],
            config.colors.orange_header[2],
        );
        // Ink of `text` drawn alone with room on every side: what the chart must
        // show if nothing of it is cut off, missing or different.
        let alone = |family: &'static str, px: u32, text: &str, on_header: bool| {
            fonts::register().unwrap();
            let mut rgb = vec![0u8; 600 * 200 * 3];
            {
                let root = BitMapBackend::with_buffer(&mut rgb, (600, 200)).into_drawing_area();
                let (bg, fg) = if on_header { (header_bg, WHITE) } else { (WHITE, BLACK) };
                root.fill(&bg).unwrap();
                let font = (family, px).into_font().style(FontStyle::Bold);
                root.draw_text(text, &font.color(&fg), (100, 80)).unwrap();
            }
            let img = image::RgbImage::from_raw(600, 200, rgb).unwrap();
            let is_ink = if on_header { white } else { dark };
            shape(&img, ink_box(&img, 0..600, 0..200, is_ink), is_ink)
        };

        let values = [468_813u32, 627_284, 860_894];
        let rows: Vec<[[u32; 3]; 3]> = values.iter().map(|v| [[*v; 3]; 3]).collect();
        let stats = DataSetStats::from_score_rows(&rows);
        let dir = tempfile::tempdir().unwrap();
        for size in [20u32, 32, 40] {
            let mut config = ChartConfig::default();
            config.font.title_size = size;
            config.font.table_header_size = size;
            config.font.table_value_size = size;
            let path = dir.path().join(format!("{size}.png"));
            generate_column_chart("S2C3", &values, &stats.columns[0], 1000, &path, &config).unwrap();
            let img = image::open(&path).unwrap().to_rgb8();

            let (w, title_h) = (config.layout.chart_width, config.layout.title_height as u32);
            let count = ink_box(&img, w / 2..w, 0..title_h, dark);
            assert!(
                shape(&img, count, dark) == alone(fonts::TEXT, size, "(n = 1000)", false),
                "size {size}: run count is not whole"
            );
            assert!((w - 28..=w - 18).contains(&count[2]), "size {size}: run count ends at {}", count[2]);

            let header_h = config.layout.table_header_height as u32;
            let table_h = config.layout.table_height as u32;
            for (i, (name, value)) in
                [("Min", "468813"), ("Average", "652330"), ("Median", "627284"), ("Max", "860894")]
                    .into_iter()
                    .enumerate()
            {
                let i = i as u32;
                let cell = i * w / 4 + 3..(i + 1) * w / 4 - 3;
                let middle = (cell.start + cell.end) as f32 / 2.0;
                let name_box = ink_box(&img, cell.clone(), title_h..title_h + header_h, white);
                let value_box =
                    ink_box(&img, cell, title_h + header_h + 2..title_h + table_h - 2, dark);
                assert!(
                    shape(&img, name_box, white) == alone(fonts::TEXT, size, name, true),
                    "size {size}: {name} is not whole"
                );
                assert!(
                    shape(&img, value_box, dark) == alone(fonts::NUMBER, size, value, false),
                    "size {size}: {value} is not whole"
                );
                for (what, b) in [(name, name_box), (value, value_box)] {
                    let off = (b[0] + b[2]) as f32 / 2.0 - middle;
                    assert!(off.abs() <= 4.0, "size {size}: {what} is {off} px off centre");
                }
            }
        }
    }

    #[test]
    fn column_ranges_tile_the_plotting_area_plotters_uses() {
        let mut rgb = vec![0u8; (NINE_BOX_W * LIVE_PLOT_SPLIT_Y * 3) as usize];
        let root = BitMapBackend::with_buffer(&mut rgb, (NINE_BOX_W, LIVE_PLOT_SPLIT_Y))
            .into_drawing_area();
        let chart = ChartBuilder::on(&root)
            .margin(NINE_BOX_MARGIN)
            .x_label_area_size(10)
            .y_label_area_size(NINE_BOX_Y_LABELS)
            .build_cartesian_2d(0.0f64..9.0f64, 0.0f64..1.0f64)
            .unwrap();
        let (xs, _) = chart.plotting_area().get_pixel_range();
        assert_eq!(column_x_range(0).0, xs.start as f32);
        assert_eq!(column_x_range(8).1, xs.end as f32);
        for k in 0..8 {
            assert!((column_x_range(k).1 - column_x_range(k + 1).0).abs() < 0.01);
        }
    }

    #[test]
    fn boxes_are_drawn_at_their_column_centres() {
        // The median line spans the box, so its midpoint is the box's centre.
        let stats = DataSetStats::from_score_rows(&sample_rows());
        let (w, _, rgba) = render_live_box_plot_rgba(&stats, None).unwrap();
        for k in 0..9 {
            let (l, r) = column_x_range(k);
            let median_row = (0..LIVE_PLOT_SPLIT_Y)
                .map(|y| {
                    (l as u32..r as u32)
                        .filter(|x| {
                            let i = ((y * w + x) * 4) as usize;
                            rgba[i..i + 3] == [MEDIAN_COLOR.0, MEDIAN_COLOR.1, MEDIAN_COLOR.2]
                        })
                        .collect::<Vec<_>>()
                })
                .max_by_key(Vec::len)
                .unwrap();
            let mid = (median_row[0] + median_row[median_row.len() - 1]) as f32 / 2.0;
            assert!((mid - (l + r) / 2.0).abs() <= 1.5, "box {k}: {mid} vs {}", (l + r) / 2.0);
        }
    }

    // Eyeball preview: writes the live figure to temp/live_box_plot_preview.png.
    // Run with: GAKUMAS_NO_MANIFEST=1 cargo test live_box_plot_preview -- --ignored
    #[test]
    #[ignore]
    fn live_box_plot_preview() {
        let stats = DataSetStats::from_score_rows(&sample_rows());
        let (w, h, rgba) = render_live_box_plot_rgba(&stats, None).unwrap();
        let img = image::RgbaImage::from_raw(w, h, rgba).expect("buffer size matches dimensions");
        std::fs::create_dir_all("temp").ok();
        img.save("temp/live_box_plot_preview.png")
            .expect("write preview png");

        // Portrait-labelled variant from the reference start page (if present).
        if let Ok(page) = image::open("temp/sample_start_page.png") {
            let regions = crate::automation::config::AutomationConfig::default().icon_regions;
            let icons = crate::automation::lineup::column_icons_from_page(
                &page.to_rgba8(),
                &regions,
                LIVE_ICON_HEIGHT,
            );
            let (w, h, rgba) = render_live_box_plot_rgba(&stats, Some(&icons)).unwrap();
            image::RgbaImage::from_raw(w, h, rgba)
                .unwrap()
                .save("temp/live_box_plot_preview_icons.png")
                .expect("write icon preview png");
            let icons = crate::automation::lineup::column_icons_from_page(
                &page.to_rgba8(),
                &regions,
                COMBINED_ICON_HEIGHT,
            );
            generate_combined_box_plot(
                &stats,
                Path::new("temp/chart_combined_preview_icons.png"),
                &ChartConfig::default(),
                Some(&icons),
            )
            .expect("write combined preview");
        }
    }

    #[test]
    fn test_calculate_bucket_size() {
        // Small range: should use MIN_BUCKET_SIZE
        assert_eq!(calculate_bucket_size(0, 50000), 1000);

        // Medium range
        assert_eq!(calculate_bucket_size(0, 150000), 1000);

        // Large range
        assert_eq!(calculate_bucket_size(0, 300000), 3000);
    }

    #[test]
    fn test_build_histogram() {
        let values = vec![1000, 1500, 2000, 2500, 3000, 3500];
        let bucket_size = 1000;
        let (starts, counts) = build_histogram(&values, bucket_size);

        assert_eq!(starts, vec![1000, 2000, 3000]);
        assert_eq!(counts, vec![2, 2, 2]);
    }

    #[test]
    fn test_build_histogram_empty() {
        let values: Vec<u32> = vec![];
        let (starts, counts) = build_histogram(&values, 1000);
        assert!(starts.is_empty());
        assert!(counts.is_empty());
    }

    // Eyeball preview of every chart kind (fonts, spacing), written to
    // `<temp dir>/chart_preview_*.png`. Run with:
    // GAKUMAS_NO_MANIFEST=1 cargo test chart_kinds_preview -- --ignored
    #[test]
    #[ignore]
    fn chart_kinds_preview() {
        let rows: Vec<[[u32; 3]; 3]> = (0..60u32)
            .map(|i| {
                std::array::from_fn(|s| {
                    std::array::from_fn(|c| {
                        let k = (s * 3 + c) as u32;
                        116_308 + k * 70_000 + (i * 7_919 + k * 1_311) % 400_000
                    })
                })
            })
            .collect();
        let stats = DataSetStats::from_score_rows(&rows);
        let dir = std::env::temp_dir();
        let icons = fake_icons();
        let (w, h, rgba) = render_live_box_plot_rgba(&stats, Some(&icons)).unwrap();
        image::RgbaImage::from_raw(w, h, rgba)
            .unwrap()
            .save(dir.join("chart_preview_live.png"))
            .unwrap();
        let config = ChartConfig::default();
        let combined = dir.join("chart_preview_combined.png");
        generate_combined_box_plot(&stats, &combined, &config, Some(&icons)).unwrap();
        let values: Vec<u32> = rows.iter().map(|r| r[1][2]).collect();
        let column = dir.join("chart_preview_column.png");
        generate_column_chart("S2C3", &values, &stats.columns[5], 60, &column, &config).unwrap();
        println!("wrote {}", dir.display());
    }
}
