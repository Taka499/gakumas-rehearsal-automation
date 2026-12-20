//! The fonts every chart is drawn with, embedded in the executable so charts
//! look the same on every machine (docs/EXECPLAN_SHARE_COLUMN_CARD.md).
//!
//! Two families: [`TEXT`] (LINE Seed JP) for words and column labels, and
//! [`NUMBER`] (IBM Plex Sans) for scores and counts, because LINE Seed JP's
//! digits have unequal widths and columns of numbers do not line up in it.
//! plotters' `ab_glyph` backend knows only registered fonts, so every public
//! renderer calls [`register`] first; an unregistered family is a draw error.

use anyhow::{anyhow, Result};
use plotters::style::{register_font, FontStyle};
use std::sync::OnceLock;

/// Family for words and labels.
pub const TEXT: &str = "LINE Seed JP";
/// Family for scores and counts (equal-width digits). Latin only.
pub const NUMBER: &str = "IBM Plex Sans";
/// Family plotters falls back to where a chart sets none.
const PLOTTERS_DEFAULT: &str = "sans-serif";

const TEXT_REGULAR: &[u8] = include_bytes!("../../resources/fonts/LINESeedJP-Regular.ttf");
pub const TEXT_BOLD: &[u8] = include_bytes!("../../resources/fonts/LINESeedJP-Bold.ttf");
pub const NUMBER_MEDIUM: &[u8] = include_bytes!("../../resources/fonts/IBMPlexSans-Medium.ttf");
const NUMBER_BOLD: &[u8] = include_bytes!("../../resources/fonts/IBMPlexSans-Bold.ttf");

/// Registers the embedded fonts with plotters, once per process.
pub fn register() -> Result<()> {
    static DONE: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    DONE.get_or_init(|| {
        for (family, style, bytes) in [
            (TEXT, FontStyle::Normal, TEXT_REGULAR),
            (TEXT, FontStyle::Bold, TEXT_BOLD),
            (PLOTTERS_DEFAULT, FontStyle::Normal, TEXT_REGULAR),
            (PLOTTERS_DEFAULT, FontStyle::Bold, TEXT_BOLD),
            (NUMBER, FontStyle::Normal, NUMBER_MEDIUM),
            (NUMBER, FontStyle::Bold, NUMBER_BOLD),
        ] {
            register_font(family, style, bytes).map_err(|_| {
                format!(
                    "embedded font {family} ({}) is not a font; if resources/fonts/*.ttf are \
                     Git LFS pointers, run `git lfs pull` and rebuild",
                    style.as_str()
                )
            })?;
        }
        Ok(())
    })
    .clone()
    .map_err(|e| anyhow!(e))
}

/// How far down to move text of `family` at `px` so capitals and digits are
/// centred in the line box plotters lays out. Its `ab_glyph` backend puts the
/// baseline at half the font size, which leaves text too high by a fixed
/// fraction of the size that depends on the font's own metrics.
pub fn drop_px(family: &str, px: u32) -> i32 {
    let fraction = if family == NUMBER { 0.17 } else { 0.23 };
    (px as f32 * fraction).round() as i32
}

/// How far below its draw position [`TEXT`] at `px` reaches, descenders
/// included: the baseline is at half the size, the descenders end below it.
pub fn text_reach_px(px: u32) -> i32 {
    (px as f32 * 0.72).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use plotters::prelude::*;

    fn width(family: &str, style: FontStyle, text: &str) -> u32 {
        register().unwrap();
        (family, 200).into_font().style(style).box_size(text).unwrap().0
    }

    /// Dark pixels left by drawing `text`; a glyph the font lacks leaves a
    /// placeholder or nothing, so callers compare against other glyphs.
    fn ink(text: &str) -> Vec<u8> {
        register().unwrap();
        let mut rgb = vec![0u8; 80 * 80 * 3];
        {
            let root = BitMapBackend::with_buffer(&mut rgb, (80, 80)).into_drawing_area();
            root.fill(&WHITE).unwrap();
            root.draw_text(text, &(TEXT, 50).into_font().color(&BLACK), (10, 10)).unwrap();
        }
        rgb
    }

    #[test]
    fn number_digits_share_one_width() {
        for style in [FontStyle::Normal, FontStyle::Bold] {
            // Twenty copies, so a difference of a fraction of a pixel adds up.
            let widths: Vec<u32> =
                (0..10).map(|d| width(NUMBER, style, &d.to_string().repeat(20))).collect();
            let spread = widths.iter().max().unwrap() - widths.iter().min().unwrap();
            assert!(spread <= 8, "20 digits differ by {spread} px at size 200: {widths:?}");
        }
    }

    #[test]
    fn dropped_text_is_centred_in_its_line_box() {
        register().unwrap();
        for family in [TEXT, NUMBER] {
            for px in [12u32, 22, 28, 60] {
                let mut rgb = vec![0u8; 100 * 100 * 3];
                {
                    let root = BitMapBackend::with_buffer(&mut rgb, (100, 100)).into_drawing_area();
                    root.fill(&WHITE).unwrap();
                    let style = (family, px).into_font().color(&BLACK);
                    root.draw_text("H", &style, (10, 10 + drop_px(family, px))).unwrap();
                }
                let dark: Vec<usize> =
                    (0..100).filter(|y| rgb[y * 300..(y + 1) * 300].iter().any(|v| *v < 128)).collect();
                let centre = (dark[0] + dark[dark.len() - 1] + 1) as f32 / 2.0;
                let (_, box_h) = (family, px).into_font().box_size("H").unwrap();
                let want = 10.0 + box_h as f32 / 2.0;
                assert!((centre - want).abs() <= 1.5, "{family} {px}px: centre {centre}, box {want}");
            }
        }
    }

    #[test]
    fn text_font_draws_every_japanese_label() {
        let blank = ink("");
        let missing = ink("\u{10FFFD}"); // private use: no font has it
        for c in "最大中央小平均ステージ".chars() {
            let drawn = ink(&c.to_string());
            assert_ne!(drawn, blank, "{c} left no ink");
            assert_ne!(drawn, missing, "{c} drew the missing-glyph shape");
        }
    }
}
