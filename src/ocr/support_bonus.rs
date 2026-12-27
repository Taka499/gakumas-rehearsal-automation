//! Reads the support bonus (サポートボーナス, `18.96%`) off a rehearsal start page.
//!
//! The game draws the value in one typeface at one place, so each digit is compared
//! with the ten shapes in `support_bonus_digits.png` instead of going through the
//! score models: those drop digits here when the game window is small. The area is
//! first brought to twice the size it has in a 720x1280 window. A digit that is not
//! clearly one of the shapes makes the whole value unreadable, never a guess; the
//! caller then has the picture of the area ([`crop`]) to show instead.

use std::fmt;
use std::sync::OnceLock;

use anyhow::{Context, Result};
use image::imageops::FilterType;
use image::{GrayImage, ImageBuffer, Luma, Rgba};

use super::preprocess::crop_region;
use crate::automation::config::RelativeRect;

type Picture = ImageBuffer<Rgba<u8>, Vec<u8>>;

/// The box holding the label, the value and the ⓘ button.
const AREA: RelativeRect = RelativeRect {
    x: 20.0 / 720.0,
    y: 1046.0 / 1280.0,
    width: 190.0 / 720.0,
    height: 80.0 / 1280.0,
};
/// Twice the size of the area in a 720x1280 window, so that a digit's edges are found
/// to half a pixel, and the part of it that holds the value. It ends between the percent
/// sign and the edge of the ⓘ button.
const AREA_SIZE: (u32, u32) = (380, 160);
const VALUE_X: std::ops::Range<u32> = 60..284;
const VALUE_Y: std::ops::Range<u32> = 68..152;

/// Side of the square a digit is compared in; it fills the height.
const SHAPE_SIDE: u32 = 24;
/// The ten digits side by side, 0 to 9 (written by the test `write_digit_shapes`).
static SHAPES_PNG: &[u8] = include_bytes!("support_bonus_digits.png");

/// Brightness (0-255) above which a pixel belongs to the text.
const INK: u8 = 127;
/// Largest mean difference (0-255) between a digit and its shape. Over the fixtures at
/// 400 to 1080 px, compared with shapes that never saw the value, a digit was at most
/// 22.5 from its own shape and at least 23.9 from any other.
const MAX_DIFFERENCE: f32 = 23.2;
/// The next most similar digit must differ at least this many times as much.
const MIN_LEAD: f32 = 1.4;

/// A support bonus in hundredths of a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bonus(pub u32);

impl fmt::Display for Bonus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

/// What is known about the bonus a session ran with.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionBonus {
    /// The value at the first and at the latest start; `between` when it was
    /// another one for some of the runs in between.
    Values { first: Bonus, latest: Bonus, between: bool },
    /// The area as captured, because its value could not be read.
    Picture(Picture),
}

impl SessionBonus {
    /// From the session's start pages, oldest first; `None` without any.
    pub fn from_pages(pages: impl IntoIterator<Item = Picture>) -> Option<Self> {
        let mut values: Vec<Bonus> = Vec::new();
        for page in pages {
            match read(&page) {
                Some(value) => values.push(value),
                None => return Some(Self::Picture(crop(&page))),
            }
        }
        let (first, latest) = (*values.first()?, *values.last()?);
        let between = values.iter().any(|v| *v != first && *v != latest)
            || first == latest && values.iter().any(|v| *v != first);
        Some(Self::Values { first, latest, between })
    }
}

/// Whether two start pages show the same bonus: the same value or, when neither can
/// be read, the same picture.
pub fn same(a: &Picture, b: &Picture) -> bool {
    /// Largest mean difference (0-255) between two captures of one picture.
    const SAME_PICTURE: f32 = 2.0;
    match (read(a), read(b)) {
        (None, None) => {
            let (w, h) = AREA_SIZE;
            let sized = |p| image::imageops::resize(&crop(p), w, h, FilterType::Triangle);
            let sum: u64 = sized(a)
                .iter()
                .zip(sized(b).iter())
                .map(|(p, q)| u64::from(p.abs_diff(*q)))
                .sum();
            sum as f32 / (w * h * 4) as f32 <= SAME_PICTURE
        }
        (a, b) => a == b,
    }
}

/// The area of the start page that shows the bonus, at the capture's own size.
pub fn crop(page: &Picture) -> Picture {
    crop_region(page, &AREA)
}

/// The bonus shown on a start page; `None` when any part of it is unclear.
pub fn read(page: &Picture) -> Option<Bonus> {
    static SHAPES: OnceLock<Option<Vec<(u8, GrayImage)>>> = OnceLock::new();
    let shapes = SHAPES.get_or_init(|| {
        load_shapes().inspect_err(|e| crate::log(&format!("Support bonus: {e:#}"))).ok()
    });
    read_area(&crop(page), shapes.as_ref()?)
}

fn load_shapes() -> Result<Vec<(u8, GrayImage)>> {
    let strip = image::load_from_memory(SHAPES_PNG).context("reading the digit shapes")?.to_luma8();
    anyhow::ensure!(strip.dimensions() == (SHAPE_SIDE * 10, SHAPE_SIDE), "digit shapes of a wrong size");
    Ok((0..10u8)
        .map(|d| {
            let x = u32::from(d) * SHAPE_SIDE;
            (d, image::imageops::crop_imm(&strip, x, 0, SHAPE_SIDE, SHAPE_SIDE).to_image())
        })
        .collect())
}

fn read_area(area: &Picture, shapes: &[(u8, GrayImage)]) -> Option<Bonus> {
    digit_pictures(area)?
        .iter()
        .try_fold(0, |value, digit| Some(value * 10 + u32::from(closest(digit, shapes)?)))
        .map(Bonus)
}

/// The digit whose shape `picture` clearly has.
fn closest(picture: &GrayImage, shapes: &[(u8, GrayImage)]) -> Option<u8> {
    let mut best = (f32::INFINITY, 0);
    let mut next = f32::INFINITY;
    for (digit, shape) in shapes {
        let d = difference(picture, shape);
        if d < best.0 {
            if best.1 != *digit {
                next = best.0;
            }
            best = (d, *digit);
        } else if *digit != best.1 {
            next = next.min(d);
        }
    }
    (best.0 <= MAX_DIFFERENCE && next >= best.0 * MIN_LEAD).then_some(best.1)
}

/// Mean difference of two digits where they fit best, up to a pixel apart: in a small
/// window a digit's edges land a little off.
fn difference(picture: &GrayImage, shape: &GrayImage) -> f32 {
    const SIDE: usize = SHAPE_SIDE as usize;
    // The picture with a pixel of background around it.
    let mut wide = [0u8; (SIDE + 2) * (SIDE + 2)];
    for (row, pixels) in picture.as_raw().chunks_exact(SIDE).enumerate() {
        let start = (row + 1) * (SIDE + 2) + 1;
        wide[start..start + SIDE].copy_from_slice(pixels);
    }
    let moved_by = |right: usize, down: usize| -> u32 {
        let rows = wide.chunks_exact(SIDE + 2).skip(down).map(|row| &row[right..right + SIDE]);
        rows.zip(shape.as_raw().chunks_exact(SIDE))
            .flat_map(|(a, b)| a.iter().zip(b))
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum()
    };
    let least = (0..9).map(|i| moved_by(i % 3, i / 3)).min();
    least.unwrap_or(u32::MAX) as f32 / (SHAPE_SIDE * SHAPE_SIDE) as f32
}

/// The digits of the value, each filling the height of its square; `None` unless the
/// area holds one or two digits, a point, two digits and a percent sign.
fn digit_pictures(area: &Picture) -> Option<Vec<GrayImage>> {
    if area.width() == 0 || area.height() == 0 {
        return None;
    }
    let (w, h) = AREA_SIZE;
    let sized = image::imageops::resize(area, w, h, FilterType::Lanczos3);
    let value = white_on_black(&sized)?;
    let parts = parts(&value);
    let tallest = parts.iter().map(|p| p.3).max()?;
    let kinds: String = parts
        .iter()
        .map(|&(_, _, pw, ph)| match (ph * 100 / tallest, pw * 100 / tallest) {
            (86.., 25..) => 'D',
            (..=40, ..=40) => '.',
            _ => '%',
        })
        .collect();
    // The percent sign may fall apart into several parts.
    let digits_and_point = kinds.trim_end_matches('%');
    if digits_and_point == kinds || !["D.DD", "DD.DD"].contains(&digits_and_point) {
        return None;
    }
    Some(
        parts
            .iter()
            .zip(kinds.chars())
            .filter(|(_, kind)| *kind == 'D')
            .map(|(&(x, y, pw, ph), _)| square(&value, x, y, pw, ph))
            .collect(),
    )
}

/// The value's part of the area as white text on black: the darkest channel, which
/// the blue background leaves low, stretched to the full range.
fn white_on_black(area: &Picture) -> Option<GrayImage> {
    let (x0, y0) = (VALUE_X.start, VALUE_Y.start);
    let dark = GrayImage::from_fn(VALUE_X.end - x0, VALUE_Y.end - y0, |x, y| {
        let p = area.get_pixel(x + x0, y + y0).0;
        Luma([p[0].min(p[1]).min(p[2])])
    });
    let mut levels: Vec<u8> = dark.pixels().map(|p| p[0]).collect();
    levels.sort_unstable();
    let (low, high) = (f32::from(levels[levels.len() * 3 / 10]), f32::from(*levels.last()?));
    if high - low < 60.0 {
        return None; // no text
    }
    Some(GrayImage::from_fn(dark.width(), dark.height(), |x, y| {
        let v = (f32::from(dark.get_pixel(x, y)[0]) - low) / (high - low);
        Luma([(v.clamp(0.0, 1.0) * 255.0).round() as u8])
    }))
}

/// The parts of the text that a gap separates, left to right: `(x, y, width, height)`.
fn parts(text: &GrayImage) -> Vec<(u32, u32, u32, u32)> {
    let inked = |x: u32, y: u32| text.get_pixel(x, y)[0] > INK;
    let mut out = Vec::new();
    let mut x = 0;
    while x < text.width() {
        let column = |x: u32| (0..text.height()).any(|y| inked(x, y));
        let end = (x..text.width()).find(|x| !column(*x)).unwrap_or(text.width());
        if end > x {
            let rows: Vec<u32> = (0..text.height()).filter(|y| (x..end).any(|x| inked(x, *y))).collect();
            let (top, bottom) = (rows[0], rows[rows.len() - 1]);
            out.push((x, top, end - x, bottom - top + 1));
        }
        x = end + 1;
    }
    out
}

/// One part of the text scaled to the height of a shape and centred in its square.
fn square(text: &GrayImage, x: u32, y: u32, w: u32, h: u32) -> GrayImage {
    let part = image::imageops::crop_imm(text, x, y, w, h).to_image();
    let width = ((w * SHAPE_SIDE + h / 2) / h).clamp(1, SHAPE_SIDE);
    let part = image::imageops::resize(&part, width, SHAPE_SIDE, FilterType::Triangle);
    let mut out = GrayImage::new(SHAPE_SIDE, SHAPE_SIDE);
    image::imageops::replace(&mut out, &part, i64::from((SHAPE_SIDE - width) / 2), 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The areas in `tests/fixtures/support_bonus/<value>_<window width>.png`.
    fn fixtures() -> Vec<(Bonus, u32, Picture)> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/support_bonus");
        let mut out: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_stem().unwrap().to_str().unwrap().to_string();
                let (value, width) = name.split_once('_').unwrap();
                let value = Bonus(value.replace('.', "").parse().unwrap());
                (value, width.parse().unwrap(), image::open(&path).unwrap().to_rgba8())
            })
            .collect();
        out.sort_by_key(|f| (f.0.0, f.1));
        assert!(out.len() >= 28);
        out
    }

    /// Runs `check` on every fixture, each on a thread of its own: unoptimised, the
    /// resizing is slow.
    fn check_each(all: &[(Bonus, u32, Picture)], check: impl Fn(Bonus, u32, &Picture) + Sync) {
        std::thread::scope(|scope| {
            for (value, width, area) in all {
                let check = &check;
                scope.spawn(move || check(*value, *width, area));
            }
        });
    }

    /// `area`, captured in a window `from` wide, as one `to` wide would show it.
    fn scaled(area: &Picture, from: u32, to: u32) -> Picture {
        let (w, h) = (area.width() * to / from, area.height() * to / from);
        image::imageops::resize(area, w, h, FilterType::Triangle)
    }

    /// The average look of each digit in `areas`.
    fn average_shapes<'a>(areas: impl Iterator<Item = &'a (Bonus, u32, Picture)>) -> Vec<(u8, GrayImage)> {
        let mut sums = vec![(0u32, vec![0u32; (SHAPE_SIDE * SHAPE_SIDE) as usize]); 10];
        for (value, width, area) in areas {
            let pictures = digit_pictures(area).unwrap_or_else(|| panic!("{value} at {width}"));
            let digits = value.to_string().replace('.', "");
            assert_eq!(pictures.len(), digits.len(), "{value} at {width}");
            for (picture, digit) in pictures.iter().zip(digits.bytes()) {
                let (n, sum) = &mut sums[usize::from(digit - b'0')];
                *n += 1;
                sum.iter_mut().zip(picture.pixels()).for_each(|(s, p)| *s += u32::from(p[0]));
            }
        }
        (0..10u8)
            .zip(sums)
            .filter(|(_, (n, _))| *n > 0)
            .map(|(d, (n, sum))| {
                let px = sum.iter().map(|s| ((s + n / 2) / n) as u8).collect();
                (d, GrayImage::from_raw(SHAPE_SIDE, SHAPE_SIDE, px).unwrap())
            })
            .collect()
    }

    /// Run after adding a fixture:
    /// GAKUMAS_NO_MANIFEST=1 cargo test write_digit_shapes -- --ignored
    #[test]
    #[ignore]
    fn write_digit_shapes() {
        let mut strip = GrayImage::new(SHAPE_SIDE * 10, SHAPE_SIDE);
        for (d, shape) in average_shapes(fixtures().iter()) {
            image::imageops::replace(&mut strip, &shape, i64::from(u32::from(d) * SHAPE_SIDE), 0);
        }
        strip.save(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/ocr/support_bonus_digits.png")).unwrap();
    }

    #[test]
    fn the_shapes_are_the_average_of_the_fixtures() {
        assert!(load_shapes().unwrap() == average_shapes(fixtures().iter()));
    }

    #[test]
    fn every_fixture_is_read_at_every_window_size() {
        let shapes = load_shapes().unwrap();
        check_each(&fixtures(), |value, width, area| {
            assert_eq!(read_area(area, &shapes), Some(value), "{value} at {width}");
            for target in [400, 450, 500, 600, 800, 1080, 1440] {
                assert_eq!(read_area(&scaled(area, width, target), &shapes), Some(value), "{value} from {width} at {target}");
            }
        });
    }

    /// With shapes that never saw the value: right, or unreadable when it holds a
    /// digit no other value has, but never wrong.
    #[test]
    fn an_unseen_value_is_read_right_or_not_at_all() {
        let all = fixtures();
        check_each(&all, |value, width, area| {
            let shapes = average_shapes(all.iter().filter(|f| f.0 != value));
            let known = value.to_string().bytes().all(|b| b == b'.' || shapes.iter().any(|s| s.0 == b - b'0'));
            assert_eq!(read_area(area, &shapes), known.then_some(value), "{value} at {width}");
        });
    }

    #[test]
    fn a_digit_without_its_shape_is_never_taken_for_another() {
        let all = load_shapes().unwrap();
        check_each(&fixtures(), |value, width, area| {
            for digit in value.to_string().replace('.', "").bytes() {
                let shapes: Vec<_> = all.iter().filter(|s| s.0 != digit - b'0').cloned().collect();
                assert_eq!(read_area(area, &shapes), None, "{value} at {width} without {}", digit as char);
            }
        });
    }

    /// A window of another shape moves the text in the area; a page still fading in or
    /// another brightness changes its contrast.
    #[test]
    fn a_distorted_area_is_never_read_wrong() {
        let shapes = load_shapes().unwrap();
        let unread = std::sync::atomic::AtomicU32::new(0);
        check_each(&fixtures(), |value, width, area| {
            let check = |changed: &Picture, how: String| {
                let got = read_area(changed, &shapes);
                assert!(got.is_none() || got == Some(value), "{value} at {width}, {how}: {got:?}");
                unread.fetch_add(u32::from(got.is_none()), std::sync::atomic::Ordering::Relaxed);
            };
            for (dx, dy) in (-40..=40).step_by(10).flat_map(|x| (-16..=16).step_by(8).map(move |y| (x, y))) {
                let mut moved = Picture::from_pixel(area.width(), area.height(), *area.get_pixel(24, 50));
                image::imageops::replace(&mut moved, area, dx, dy);
                check(&moved, format!("moved by {dx}, {dy}"));
            }
            let mix = |to: f32, share: f32, gamma: f32| {
                let mut out = area.clone();
                for c in out.pixels_mut().flat_map(|p| &mut p.0[..3]) {
                    let v = (f32::from(*c) / 255.0).powf(gamma) * 255.0;
                    *c = (v + (to - v) * share).round() as u8;
                }
                out
            };
            for share in [0.1, 0.3, 0.5, 0.7, 0.9] {
                check(&mix(0.0, share, 1.0), format!("{share} black"));
                check(&mix(255.0, share, 1.0), format!("{share} white"));
            }
            for gamma in [0.4, 0.6, 0.8, 1.3] {
                check(&mix(0.0, 0.0, gamma), format!("gamma {gamma}"));
            }
        });
        assert!(unread.into_inner() > 0, "the hardest of these are meant to be beyond reading");
    }

    #[test]
    fn a_partly_covered_digit_is_never_read_wrong() {
        let shapes = load_shapes().unwrap();
        check_each(&fixtures(), |value, width, area| {
            let scaled = |x: u32| x * area.width() / 190;
            for (x, patch) in (48..142).step_by(2).flat_map(|x| [4, 8, 12].map(|w| (x, w))) {
                let mut covered = area.clone();
                let patch_area = Picture::from_pixel(scaled(patch), area.height(), *area.get_pixel(24, 40));
                image::imageops::replace(&mut covered, &patch_area, i64::from(scaled(x)), 0);
                let got = read_area(&covered, &shapes);
                assert!(got.is_none() || got == Some(value), "{value} at {width}, {patch} covered from {x}: {got:?}");
            }
        });
    }

    #[test]
    fn covered_cut_or_empty_areas_are_unreadable() {
        let shapes = load_shapes().unwrap();
        let (_, _, area) = fixtures().into_iter().find(|f| f.0 == Bonus(1896)).unwrap();
        for (x, width) in [(66, 16), (92, 22), (120, 26), (0, 190)] {
            let mut covered = area.clone();
            let patch = Picture::from_pixel(width, area.height(), *area.get_pixel(24, 60));
            image::imageops::replace(&mut covered, &patch, x, 0);
            assert_eq!(read_area(&covered, &shapes), None, "covered from {x}");
        }
        assert_eq!(read_area(&Picture::new(0, 0), &shapes), None);
        assert_eq!(read(&Picture::from_pixel(720, 1280, Rgba([255; 4]))), None);
    }

    /// Prints how clearly each fixture's digits are told apart, for the two limits.
    #[test]
    #[ignore]
    fn digit_differences() {
        let shapes = load_shapes().unwrap();
        for (value, width, area, target) in fixtures().into_iter().flat_map(|(v, w, a)| {
            [w, 600, 500, 450, 400].map(|t| (v, w, scaled(&a, w, t), t))
        }) {
            let Some(pictures) = digit_pictures(&area) else {
                println!("{value}_{width} at {target}: no digits found");
                continue;
            };
            for (picture, digit) in pictures.iter().zip(value.to_string().replace('.', "").bytes()) {
                let own = difference(picture, &shapes[usize::from(digit - b'0')].1);
                let other = shapes.iter().filter(|s| s.0 != digit - b'0').map(|s| difference(picture, &s.1)).fold(f32::INFINITY, f32::min);
                println!("{value}_{width}@{target} {} own {own:.1} other {other:.1}", digit as char);
            }
        }
    }

    /// Reads every start page in the folder START_PAGES, such as downloaded uploads:
    /// START_PAGES=<folder> GAKUMAS_NO_MANIFEST=1 cargo test start_page_folder -- --ignored --nocapture
    #[test]
    #[ignore]
    fn start_page_folder() {
        let shapes = load_shapes().unwrap();
        for entry in std::fs::read_dir(std::env::var("START_PAGES").unwrap()).unwrap() {
            let path = entry.unwrap().path();
            let Ok(page) = image::open(&path) else { continue };
            let area = crop(&page.to_rgba8());
            let value = read_area(&area, &shapes).map_or("unreadable".to_string(), |b| b.to_string());
            println!("{}: {value}", path.file_name().unwrap().display());
            for picture in digit_pictures(&area).unwrap_or_default() {
                let mut all: Vec<_> = shapes.iter().map(|s| (difference(&picture, &s.1), s.0)).collect();
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                println!("    {} at {:.1}, then {} at {:.1}", all[0].1, all[0].0, all[1].1, all[1].0);
            }
        }
    }

    /// A start page showing the fixture `value`.
    fn page(value: u32) -> Picture {
        let (_, _, area) = fixtures().into_iter().find(|f| f.0 == Bonus(value) && f.1 == 720).unwrap();
        let mut page = Picture::from_pixel(720, 1280, Rgba([0, 60, 200, 255]));
        image::imageops::replace(&mut page, &area, 20, 1046);
        page
    }

    #[test]
    fn a_session_shows_its_first_and_latest_bonus_or_the_unreadable_picture() {
        let (a, b, c) = (page(1812), page(1854), page(1856));
        let of = |pages: &[&Picture]| SessionBonus::from_pages(pages.iter().map(|p| (*p).clone()));
        let values = |first, latest, between| {
            Some(SessionBonus::Values { first: Bonus(first), latest: Bonus(latest), between })
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[&a, &a]), values(1812, 1812, false));
        assert_eq!(of(&[&a, &b]), values(1812, 1854, false));
        assert_eq!(of(&[&a, &a, &b, &b]), values(1812, 1854, false));
        assert_eq!(of(&[&a, &b, &c]), values(1812, 1856, true));
        assert_eq!(of(&[&a, &b, &a]), values(1812, 1812, true));
        assert_eq!(of(&[&a, &b, &c, &b]), values(1812, 1854, true));
        let blank = Picture::from_pixel(720, 1280, Rgba([0, 60, 200, 255]));
        assert_eq!(of(&[&a, &blank]), Some(SessionBonus::Picture(crop(&blank))));
        assert_eq!(Bonus(808).to_string(), "8.08");
    }
}
