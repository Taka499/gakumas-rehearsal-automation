//! Lineup icons and lineup fingerprinting from the rehearsal start page.
//!
//! The rehearsal *start page* (the screen with the 開始する button) shows the
//! nine idols of the current unit as clean square portraits, three per stage.
//! Each automation invocation captures that page once (see `state.rs`, the
//! `ClickingStart` arm) and saves it as `<session>/start_page.png`. This module
//! owns that file, crops the nine portraits out of it by `icon_regions`
//! (row-major: index = stage*3 + col, the CSV column order), and compares two
//! pages slot by slot so a resumed/extended run can refuse to continue a
//! session whose lineup has changed (per `docs/EXECPLAN_LINEUP_ICONS.md`).
//!
//! Comparison is a mean absolute RGB difference over a 16×16 downscale of each
//! slot (0–255 scale). It is deliberately not the grayscale-histogram matcher
//! used for button detection: two different portraits can share a histogram.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use image::imageops::FilterType;
use image::{ImageBuffer, Rgba};

use super::config::RelativeRect;
use super::state::{LineupGate, LineupVerdict};
use crate::ocr::preprocess::crop_region;
use crate::ocr::support_bonus::{self, SessionBonus};

/// File name of the once-per-session start-page capture inside a session folder.
pub const START_PAGE_FILENAME: &str = "start_page.png";

/// Side length of the downscale used by [`icon_distance`].
const DISTANCE_SIDE: u32 = 16;

/// An RGBA image (a full page capture or one cropped portrait).
pub type Icon = ImageBuffer<Rgba<u8>, Vec<u8>>;

/// `<session_dir>/start_page.png`.
pub fn start_page_path(session_dir: &Path) -> PathBuf {
    session_dir.join(START_PAGE_FILENAME)
}

/// Saves `page` as the session's start-page baseline. Overwrites; callers that
/// must not clobber an existing baseline check [`load_start_page`] first.
pub fn save_start_page(session_dir: &Path, page: &Icon) -> Result<()> {
    let path = start_page_path(session_dir);
    page.save(&path)
        .with_context(|| format!("Failed to save start page to {}", path.display()))
}

/// Loads the session's saved start page; `None` when absent or unreadable
/// (unreadable is logged — a missing file is the normal legacy-session case).
pub fn load_start_page(session_dir: &Path) -> Option<Icon> {
    let path = start_page_path(session_dir);
    if !path.exists() {
        return None;
    }
    match image::open(&path) {
        Ok(img) => Some(img.to_rgba8()),
        Err(e) => {
            crate::log(&format!("Lineup: cannot read {}: {}", path.display(), e));
            None
        }
    }
}

/// The start pages saved when a resumed or extended run began with another support
/// bonus than before: `start_page_2.png`, `start_page_3.png` …, by number, which is
/// their order in time. The baseline is the first page and not among them.
fn later_start_pages(session_dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(session_dir) else {
        return Vec::new();
    };
    let mut pages: Vec<(u32, PathBuf)> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let n = name.strip_prefix("start_page_")?.strip_suffix(".png")?.parse().ok()?;
            Some((n, path))
        })
        .collect();
    pages.sort();
    pages
}

fn load_later_page(path: &Path) -> Option<Icon> {
    image::open(path)
        .inspect_err(|e| crate::log(&format!("Lineup: cannot read {}: {}", path.display(), e)))
        .ok()
        .map(|img| img.to_rgba8())
}

/// The support bonus the session ran with; `None` without a saved start page.
pub fn session_bonus(session_dir: &Path) -> Option<SessionBonus> {
    let baseline = load_start_page(session_dir)?;
    let later = later_start_pages(session_dir);
    let later = later.iter().filter_map(|(_, path)| load_later_page(path));
    SessionBonus::from_pages(std::iter::once(baseline).chain(later))
}

/// Saves `page` beside the `baseline` when its support bonus is not the one the
/// session last ran with, so the share card can show both. Reads one kept page at
/// most, however many there are.
fn keep_changed_bonus(session_dir: &Path, baseline: &Icon, page: &Icon) {
    let later = later_start_pages(session_dir);
    // A kept page that cannot be loaded says nothing about the last bonus, so this one
    // is kept too; the baseline stands for it only when no other page was kept.
    let last = match later.last() {
        Some((_, path)) => load_later_page(path),
        None => Some(baseline.clone()),
    };
    if last.as_ref().is_some_and(|last| support_bonus::same(last, page)) {
        return;
    }
    let show = |p: Option<&Icon>| {
        p.and_then(support_bonus::read).map_or("unreadable".to_string(), |b| format!("{b}%"))
    };
    crate::log(&format!("Lineup: support bonus {} -> {}", show(last.as_ref()), show(Some(page))));
    let n = later.last().map_or(2, |(n, _)| n.saturating_add(1));
    let path = session_dir.join(format!("start_page_{n}.png"));
    if let Err(e) = page.save(&path) {
        crate::log(&format!("Lineup: cannot save {}: {}", path.display(), e));
    }
}

/// Crops the nine portrait slots out of a start page, row-major
/// (stage 1 col 1..3, stage 2, stage 3).
pub fn crop_icons(page: &Icon, regions: &[RelativeRect; 9]) -> [Icon; 9] {
    std::array::from_fn(|i| crop_region(page, &regions[i]))
}

/// Mean absolute per-channel RGB difference (0.0–255.0) between two images
/// after resizing both to 16×16. Alpha is ignored. 0.0 = identical.
pub fn icon_distance(a: &Icon, b: &Icon) -> f32 {
    if a.width() == 0 || a.height() == 0 || b.width() == 0 || b.height() == 0 {
        return 255.0; // an empty crop never matches anything
    }
    let sa = image::imageops::resize(a, DISTANCE_SIDE, DISTANCE_SIDE, FilterType::Triangle);
    let sb = image::imageops::resize(b, DISTANCE_SIDE, DISTANCE_SIDE, FilterType::Triangle);
    let mut sum: u64 = 0;
    for (pa, pb) in sa.pixels().zip(sb.pixels()) {
        for c in 0..3 {
            sum += (pa[c] as i32 - pb[c] as i32).unsigned_abs() as u64;
        }
    }
    sum as f32 / (DISTANCE_SIDE * DISTANCE_SIDE * 3) as f32
}

/// Result of comparing two start pages slot by slot.
#[derive(Debug, Clone, PartialEq)]
pub struct LineupComparison {
    /// Per-slot distance, row-major.
    pub distances: [f32; 9],
    /// Largest per-slot distance.
    pub max_distance: f32,
    /// True iff every slot's distance is below the threshold.
    pub matched: bool,
}

/// Compares the nine slots of `saved` and `fresh`; `matched` iff all nine
/// distances are strictly below `threshold`.
pub fn compare_lineups(
    saved: &Icon,
    fresh: &Icon,
    regions: &[RelativeRect; 9],
    threshold: f32,
) -> LineupComparison {
    let a = crop_icons(saved, regions);
    let b = crop_icons(fresh, regions);
    let distances: [f32; 9] = std::array::from_fn(|i| icon_distance(&a[i], &b[i]));
    let max_distance = distances.iter().cloned().fold(0.0f32, f32::max);
    LineupComparison {
        distances,
        max_distance,
        matched: distances.iter().all(|&d| d < threshold),
    }
}

/// Human-readable slot name for row-major index `i` (0..9): `S1C1` … `S3C3`.
pub fn slot_name(i: usize) -> String {
    format!("S{}C{}", i / 3 + 1, i % 3 + 1)
}

/// Crops the nine portraits and scales each to `target_h` pixels tall (aspect
/// kept), stripping alpha, ready for the chart label strips.
pub fn column_icons_from_page(
    page: &Icon,
    regions: &[RelativeRect; 9],
    target_h: u32,
) -> crate::analysis::charts::ColumnIcons {
    let icons = crop_icons(page, regions);
    crate::analysis::charts::ColumnIcons(std::array::from_fn(|i| {
        let icon = &icons[i];
        if icon.width() == 0 || icon.height() == 0 || target_h == 0 {
            return (0, 0, Vec::new());
        }
        let w = ((icon.width() as f32 * target_h as f32 / icon.height() as f32).round() as u32).max(1);
        let scaled = image::imageops::resize(icon, w, target_h, FilterType::Triangle);
        let mut rgb = Vec::with_capacity((w * target_h * 3) as usize);
        for px in scaled.pixels() {
            rgb.extend_from_slice(&px.0[..3]);
        }
        (w, target_h, rgb)
    }))
}

/// Loads a session's `start_page.png` and turns it into chart portraits of
/// `target_h` px; `None` when the session has no saved start page.
pub fn column_icons_for_session(
    session_dir: &Path,
    regions: &[RelativeRect; 9],
    target_h: u32,
) -> Option<crate::analysis::charts::ColumnIcons> {
    load_start_page(session_dir).map(|page| column_icons_from_page(&page, regions, target_h))
}

/// User-facing message when a resumed/extended run's lineup differs.
pub const MISMATCH_MESSAGE: &str = "編成が前回のセッションと異なります";

/// Production [`LineupGate`]: the baseline is `<session>/start_page.png`.
/// First call in a session without a baseline saves the page (`Saved`);
/// later invocations compare against it and never overwrite it. One that starts
/// with another support bonus runs, and its page is kept beside the baseline.
pub struct FileLineupGate {
    session_dir: PathBuf,
    regions: [RelativeRect; 9],
    threshold: f32,
    /// Compares and keeps the support bonus, so that the first click does not wait for
    /// the disk.
    bonus_worker: Option<std::thread::JoinHandle<()>>,
}

impl FileLineupGate {
    pub fn new(session_dir: PathBuf, regions: [RelativeRect; 9], threshold: f32) -> Self {
        Self { session_dir, regions, threshold, bonus_worker: None }
    }
}

impl FileLineupGate {
    fn wait_for_bonus(&mut self) {
        if let Some(worker) = self.bonus_worker.take()
            && worker.join().is_err()
        {
            crate::log("Lineup: keeping the support bonus failed");
        }
    }
}

/// A run is over only once its gate is dropped, so the page of one run is kept before
/// the next run of the session looks at the pages.
impl Drop for FileLineupGate {
    fn drop(&mut self) {
        self.wait_for_bonus();
    }
}

impl LineupGate for FileLineupGate {
    fn check(&mut self, page: &Icon) -> LineupVerdict {
        match load_start_page(&self.session_dir) {
            None => {
                if let Err(e) = save_start_page(&self.session_dir, page) {
                    // Not fatal for the run: charts fall back to text labels and
                    // the next invocation simply tries to save again.
                    crate::log(&format!("Lineup: {}", e));
                }
                LineupVerdict::Saved
            }
            Some(saved) => {
                let cmp = compare_lineups(&saved, page, &self.regions, self.threshold);
                let per_slot: Vec<String> = cmp
                    .distances
                    .iter()
                    .enumerate()
                    .map(|(i, d)| format!("{}={:.1}", slot_name(i), d))
                    .collect();
                crate::log(&format!(
                    "Lineup: max distance {:.1} (threshold {:.1}) [{}]",
                    cmp.max_distance,
                    self.threshold,
                    per_slot.join(" ")
                ));
                if cmp.matched {
                    self.wait_for_bonus(); // keeps the pages in order
                    let (dir, page) = (self.session_dir.clone(), page.clone());
                    self.bonus_worker = std::thread::Builder::new()
                        .name("support-bonus".to_string())
                        .spawn(move || keep_changed_bonus(&dir, &saved, &page))
                        .inspect_err(|e| crate::log(&format!("Lineup: support bonus not kept: {e}")))
                        .ok();
                    LineupVerdict::Matched
                } else {
                    LineupVerdict::Mismatch(MISMATCH_MESSAGE.to_string())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::support_bonus::Bonus;

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Icon {
        ImageBuffer::from_pixel(w, h, Rgba([rgb[0], rgb[1], rgb[2], 255]))
    }

    /// Nine full-height column stripes; `colors[i]` fills slot i's region.
    fn page_with_slots(colors: [[u8; 3]; 9]) -> (Icon, [RelativeRect; 9]) {
        let mut page = solid(90, 30, [0, 0, 0]);
        let regions: [RelativeRect; 9] = std::array::from_fn(|i| RelativeRect {
            x: i as f32 / 9.0,
            y: 0.0,
            width: 1.0 / 9.0,
            height: 1.0,
        });
        for (i, c) in colors.iter().enumerate() {
            for x in (i as u32 * 10)..((i as u32 + 1) * 10) {
                for y in 0..30 {
                    page.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
                }
            }
        }
        (page, regions)
    }

    #[test]
    fn slot_names_are_row_major() {
        assert_eq!(slot_name(0), "S1C1");
        assert_eq!(slot_name(2), "S1C3");
        assert_eq!(slot_name(3), "S2C1");
        assert_eq!(slot_name(8), "S3C3");
    }

    #[test]
    fn crop_icons_follows_row_major_regions() {
        let colors: [[u8; 3]; 9] = std::array::from_fn(|i| [i as u8 * 20, 0, 0]);
        let (page, regions) = page_with_slots(colors);
        let icons = crop_icons(&page, &regions);
        for (i, icon) in icons.iter().enumerate() {
            assert_eq!(icon.dimensions(), (10, 30));
            assert_eq!(icon.get_pixel(5, 15)[0], i as u8 * 20, "slot {i}");
        }
    }

    #[test]
    fn icon_distance_identity_and_extremes() {
        let a = solid(40, 50, [10, 200, 30]);
        assert_eq!(icon_distance(&a, &a), 0.0);
        let black = solid(20, 20, [0, 0, 0]);
        let white = solid(64, 64, [255, 255, 255]); // different size on purpose
        assert_eq!(icon_distance(&black, &white), 255.0);
        let empty: Icon = ImageBuffer::new(0, 0);
        assert_eq!(icon_distance(&empty, &black), 255.0);
    }

    #[test]
    fn compare_lineups_matches_identical_and_rejects_one_changed_slot() {
        let colors: [[u8; 3]; 9] = std::array::from_fn(|i| [i as u8 * 25, 100, 200 - i as u8 * 20]);
        let (page, regions) = page_with_slots(colors);
        let same = compare_lineups(&page, &page, &regions, 30.0);
        assert!(same.matched);
        assert_eq!(same.max_distance, 0.0);

        let mut changed = colors;
        changed[4] = [255, 255, 255];
        let (page2, _) = page_with_slots(changed);
        let diff = compare_lineups(&page, &page2, &regions, 30.0);
        assert!(!diff.matched);
        assert!(diff.distances[4] > 30.0, "{:?}", diff.distances);
        assert!(diff.distances.iter().enumerate().all(|(i, &d)| i == 4 || d == 0.0));
        assert_eq!(diff.max_distance, diff.distances[4]);
    }

    #[test]
    fn save_and_load_start_page_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lineup_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load_start_page(&dir).is_none());
        let page = solid(12, 8, [1, 2, 3]);
        save_start_page(&dir, &page).unwrap();
        let back = load_start_page(&dir).expect("saved page loads");
        assert_eq!(back.dimensions(), (12, 8));
        assert_eq!(back.get_pixel(0, 0), &Rgba([1, 2, 3, 255]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn column_icons_scale_to_target_height_and_strip_alpha() {
        let colors: [[u8; 3]; 9] = std::array::from_fn(|i| [i as u8 * 25, 100, 7]);
        let (page, regions) = page_with_slots(colors); // slots are 10×30
        let icons = column_icons_from_page(&page, &regions, 60);
        for (i, (w, h, rgb)) in icons.0.iter().enumerate() {
            assert_eq!(*h, 60);
            assert_eq!(*w, 20, "aspect 10:30 kept at 60 px tall");
            assert_eq!(rgb.len(), (w * h * 3) as usize);
            assert_eq!(&rgb[0..3], &[i as u8 * 25, 100, 7]);
        }
        assert_eq!(icons.max_height(), 60);
    }

    #[test]
    fn file_gate_saves_then_matches_then_rejects_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("lineup_gate_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let colors: [[u8; 3]; 9] = std::array::from_fn(|i| [i as u8 * 25, 100, 200 - i as u8 * 20]);
        let (page, regions) = page_with_slots(colors);
        let mut gate = FileLineupGate::new(dir.clone(), regions, 20.0);

        assert_eq!(gate.check(&page), LineupVerdict::Saved);
        assert!(start_page_path(&dir).exists());
        let saved_bytes = std::fs::read(start_page_path(&dir)).unwrap();

        assert_eq!(gate.check(&page), LineupVerdict::Matched);

        let mut changed = colors;
        changed[7] = [255, 255, 255];
        let (page2, _) = page_with_slots(changed);
        assert_eq!(gate.check(&page2), LineupVerdict::Mismatch(MISMATCH_MESSAGE.to_string()));
        assert_eq!(std::fs::read(start_page_path(&dir)).unwrap(), saved_bytes, "baseline untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A 720x1280 page with the support bonus of a fixture on it.
    fn page_with_bonus(value: &str) -> Icon {
        let path = format!("{}/tests/fixtures/support_bonus/{value}_720.png", env!("CARGO_MANIFEST_DIR"));
        let mut page = solid(720, 1280, [0, 60, 200]);
        image::imageops::replace(&mut page, &image::open(path).unwrap().to_rgba8(), 20, 1046);
        page
    }

    #[test]
    fn a_later_start_is_kept_only_when_the_support_bonus_changed() {
        let dir = std::env::temp_dir().join(format!("lineup_bonus_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(session_bonus(&dir), None);
        let regions = crate::automation::config::AutomationConfig::default().icon_regions;
        let mut gate = FileLineupGate::new(dir.clone(), regions, 20.0);
        let files = || std::fs::read_dir(&dir).unwrap().count();
        let values = |first, latest, between| {
            Some(SessionBonus::Values { first: Bonus(first), latest: Bonus(latest), between })
        };

        assert_eq!(gate.check(&page_with_bonus("18.12")), LineupVerdict::Saved);
        let mut start = |page: &Icon| {
            assert_eq!(gate.check(page), LineupVerdict::Matched);
            gate.wait_for_bonus();
        };
        start(&page_with_bonus("18.12"));
        assert_eq!(files(), 1);
        assert_eq!(session_bonus(&dir), values(1812, 1812, false));

        start(&page_with_bonus("18.54"));
        start(&page_with_bonus("18.54"));
        assert_eq!(files(), 2);
        assert_eq!(session_bonus(&dir), values(1812, 1854, false));

        start(&page_with_bonus("18.56"));
        assert_eq!(files(), 3);
        assert_eq!(session_bonus(&dir), values(1812, 1856, true));

        // A missing page hides none after it, and its number is not used again.
        std::fs::remove_file(dir.join("start_page_2.png")).unwrap();
        assert_eq!(session_bonus(&dir), values(1812, 1856, false));
        start(&page_with_bonus("18.12"));
        assert!(dir.join("start_page_4.png").exists());
        assert_eq!(session_bonus(&dir), values(1812, 1812, true));

        // A damaged newest page does not hide a change behind the baseline's value.
        std::fs::write(dir.join("start_page_5.png"), "damaged").unwrap();
        start(&page_with_bonus("18.12"));
        assert!(dir.join("start_page_6.png").exists());

        // An unreadable bonus is kept once, not at every start.
        let blank = solid(720, 1280, [0, 60, 200]);
        start(&blank);
        start(&blank);
        assert_eq!(files(), 6);
        assert_eq!(session_bonus(&dir), Some(SessionBonus::Picture(support_bonus::crop(&blank))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_that_is_over_has_kept_its_changed_bonus() {
        let dir = std::env::temp_dir().join(format!("lineup_runs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let regions = crate::automation::config::AutomationConfig::default().icon_regions;
        for (n, value) in ["18.12", "18.54", "18.56", "18.12"].into_iter().enumerate() {
            // One gate for each run, as in the runner.
            FileLineupGate::new(dir.clone(), regions, 20.0).check(&page_with_bonus(value));
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), n + 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Visual + calibration aid: dumps the nine default-region crops of the
    /// reference start page to temp/lineup_icons/ and prints the 9×9 cross-slot
    /// distance matrix (off-diagonal = "different idols") plus same-slot jitter
    /// distances (1 px shift, JPEG q85 re-encode = "same idol, other capture").
    /// Run: GAKUMAS_NO_MANIFEST=1 cargo test lineup_icons_dump -- --ignored --nocapture
    #[test]
    #[ignore]
    fn lineup_icons_dump() {
        let page = image::open("temp/sample_start_page.png")
            .expect("temp/sample_start_page.png present")
            .to_rgba8();
        let regions = crate::automation::config::AutomationConfig::default().icon_regions;
        let icons = crop_icons(&page, &regions);
        let out = Path::new("temp/lineup_icons");
        std::fs::create_dir_all(out).unwrap();
        for (i, icon) in icons.iter().enumerate() {
            icon.save(out.join(format!("{}.png", slot_name(i).to_lowercase()))).unwrap();
        }

        println!("cross-slot distances (row=saved slot, col=fresh slot):");
        print!("      ");
        for j in 0..9 {
            print!("{:>6}", slot_name(j));
        }
        println!();
        let mut min_off = f32::MAX;
        for i in 0..9 {
            print!("{:>6}", slot_name(i));
            for j in 0..9 {
                let d = icon_distance(&icons[i], &icons[j]);
                if i != j {
                    min_off = min_off.min(d);
                }
                print!("{:>6.1}", d);
            }
            println!();
        }

        // Same-idol jitter: whole-page 1px shift (re-crop) and JPEG re-encode.
        let mut shifted = Icon::new(page.width(), page.height());
        for (x, y, p) in page.enumerate_pixels() {
            if x + 1 < page.width() && y + 1 < page.height() {
                shifted.put_pixel(x + 1, y + 1, *p);
            }
        }
        let mut jpeg_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(page.clone())
            .to_rgb8()
            .write_to(&mut jpeg_bytes, image::ImageFormat::Jpeg)
            .unwrap();
        let jpeg = image::load_from_memory(jpeg_bytes.get_ref()).unwrap().to_rgba8();
        let shift_cmp = compare_lineups(&page, &shifted, &regions, f32::MAX);
        let jpeg_cmp = compare_lineups(&page, &jpeg, &regions, f32::MAX);
        println!("same-slot jitter: 1px shift max {:.1} {:?}", shift_cmp.max_distance, shift_cmp.distances);
        println!("same-slot jitter: jpeg      max {:.1} {:?}", jpeg_cmp.max_distance, jpeg_cmp.distances);
        println!("min different-idol distance {:.1}", min_off);
    }
}
