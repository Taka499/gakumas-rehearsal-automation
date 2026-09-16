//! Per-session idol-portrait textures for the resume picker.
//!
//! Each interrupted session listed in the idle panel's "中断したセッションを再開"
//! picker gets a strip of its nine portraits, cropped from the session's
//! `start_page.png` (see `automation::lineup`), so the user can see which
//! lineup they would be continuing. Sessions without a saved start page get
//! no strip (text only). Lives on `GuiApp` because `TextureHandle` is not
//! `Debug`; the render function receives it read-only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, TextureHandle};

use crate::automation::session_meta::ResumableSession;

/// Portrait height requested from the crop (2× the on-screen 28 px for crispness).
const STRIP_ICON_SOURCE_H: u32 = 56;
/// On-screen height of each portrait in the picker row.
pub const STRIP_ICON_DISPLAY_H: f32 = 28.0;

#[derive(Default)]
pub struct ResumeIconCache {
    /// `None` = the session was checked and has no `start_page.png`.
    textures: HashMap<PathBuf, Option<Vec<TextureHandle>>>,
}

impl ResumeIconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bring the cache in line with the current picker list: upload textures for
    /// sessions not seen yet, drop sessions no longer listed. Disk is touched only
    /// for new paths, so calling this every frame is cheap.
    pub fn sync(&mut self, ctx: &egui::Context, sessions: &[ResumableSession]) {
        self.textures
            .retain(|path, _| sessions.iter().any(|s| &s.path == path));
        for s in sessions {
            if self.textures.contains_key(&s.path) {
                continue;
            }
            let loaded = load_strip(ctx, &s.path);
            self.textures.insert(s.path.clone(), loaded);
        }
    }

    /// Forget everything so the next `sync` re-reads from disk (after a rescan,
    /// when a legacy session may have gained its start page).
    pub fn clear(&mut self) {
        self.textures.clear();
    }

    /// The nine portrait textures for a session, if it has a saved start page.
    pub fn get(&self, session: &Path) -> Option<&[TextureHandle]> {
        self.textures.get(session).and_then(|o| o.as_deref())
    }
}

fn load_strip(ctx: &egui::Context, session: &Path) -> Option<Vec<TextureHandle>> {
    let regions = crate::automation::config::get_config().icon_regions;
    let icons = crate::automation::lineup::column_icons_for_session(
        session,
        &regions,
        STRIP_ICON_SOURCE_H,
    )?;
    let name = session
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("session")
        .to_string();
    let mut out = Vec::with_capacity(9);
    for (i, (w, h, rgb)) in icons.0.iter().enumerate() {
        if *w == 0 || *h == 0 {
            continue;
        }
        let img = egui::ColorImage::from_rgb([*w as usize, *h as usize], rgb);
        out.push(ctx.load_texture(
            format!("resume_icon_{}_{}", name, i),
            img,
            egui::TextureOptions::LINEAR,
        ));
    }
    Some(out)
}

/// Draws a session's portrait strip inline (no-op when the session has none).
pub fn draw_strip(ui: &mut egui::Ui, cache: &ResumeIconCache, session: &Path) {
    if let Some(texs) = cache.get(session) {
        ui.spacing_mut().item_spacing.x = 2.0;
        for tex in texs {
            let size = tex.size_vec2();
            let w = if size.y > 0.0 { size.x * STRIP_ICON_DISPLAY_H / size.y } else { 0.0 };
            ui.add(egui::Image::new((tex.id(), egui::Vec2::new(w, STRIP_ICON_DISPLAY_H))));
        }
    }
}
