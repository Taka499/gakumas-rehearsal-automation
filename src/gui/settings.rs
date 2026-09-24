//! The 設定 tab: edits the four automation timing values (per
//! `docs/EXECPLAN_SETTINGS_TAB_TIMING.md`).
//!
//! The page edits a LOCAL copy (`SettingsPage::edit`) and only an explicit
//! 保存 writes it out. `GuiApp::handle_save_settings` does the actual write
//! (`config.json` first, then the in-memory config), because that needs the
//! config global; this module stays free of it so its conversions are unit
//! testable. Values apply from the next automation invocation, so the
//! controls are disabled while a series runs.

use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::automation::{AutomationConfig, ConfigFileState};

/// Allowed range of the loading-wait timeout, in seconds.
pub const LOADING_TIMEOUT_RANGE_S: RangeInclusive<u64> = 5..=300;
/// Allowed range of the result-page timeout, in seconds.
pub const RESULT_TIMEOUT_RANGE_S: RangeInclusive<u64> = 5..=300;
/// Allowed range of the pause before the result screenshot, in milliseconds.
pub const CAPTURE_DELAY_RANGE_MS: RangeInclusive<u64> = 0..=5000;
/// Allowed range of the click retry count.
pub const MAX_CLICK_RETRIES_RANGE: RangeInclusive<u32> = 0..=10;

/// How long the 「✅ 保存しました」 notice stays visible.
const SAVED_TOAST_DURATION: Duration = Duration::from_secs(4);

/// The four editable values in their DISPLAY units: whole seconds for the two
/// timeouts, milliseconds for the capture delay, a count for retries. The
/// stored `config.json` fields stay in milliseconds; the conversion is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimingSettings {
    pub loading_timeout_s: u64,
    pub result_timeout_s: u64,
    pub capture_delay_ms: u64,
    pub max_click_retries: u32,
}

impl TimingSettings {
    /// Reads the four fields from a config, converting ms → whole seconds
    /// (integer division) and clamping every value into its allowed range, so
    /// a hand-edited out-of-range value shows (and later saves) as the bound.
    pub fn from_config(cfg: &AutomationConfig) -> Self {
        Self {
            loading_timeout_s: clamp(cfg.loading_timeout_ms / 1000, &LOADING_TIMEOUT_RANGE_S),
            result_timeout_s: clamp(cfg.result_timeout_ms / 1000, &RESULT_TIMEOUT_RANGE_S),
            capture_delay_ms: clamp(cfg.capture_delay_ms, &CAPTURE_DELAY_RANGE_MS),
            max_click_retries: clamp(cfg.max_click_retries, &MAX_CLICK_RETRIES_RANGE),
        }
    }

    /// Writes the four fields back (seconds × 1000), leaving every other field
    /// of `cfg` untouched.
    pub fn apply_to(&self, cfg: &mut AutomationConfig) {
        cfg.loading_timeout_ms = self.loading_timeout_s * 1000;
        cfg.result_timeout_ms = self.result_timeout_s * 1000;
        cfg.capture_delay_ms = self.capture_delay_ms;
        cfg.max_click_retries = self.max_click_retries;
    }

    /// The shipped defaults.
    pub fn defaults() -> Self {
        Self::from_config(&AutomationConfig::default())
    }
}

fn clamp<T: PartialOrd + Copy>(v: T, range: &RangeInclusive<T>) -> T {
    if v < *range.start() {
        *range.start()
    } else if v > *range.end() {
        *range.end()
    } else {
        v
    }
}

/// Per-page UI state held on `GuiApp`.
pub struct SettingsPage {
    /// What the controls edit.
    pub edit: TimingSettings,
    /// What is currently saved (in memory and on disk).
    pub saved: TimingSettings,
    /// Set on a successful save; shows 「✅ 保存しました」 for a few seconds.
    pub saved_toast: Option<Instant>,
    /// Last save failure, shown inline until the next successful save.
    pub error: Option<String>,
}

impl SettingsPage {
    /// A page whose edit and saved copies both mirror `cfg`.
    pub fn new(cfg: &AutomationConfig) -> Self {
        let current = TimingSettings::from_config(cfg);
        Self {
            edit: current,
            saved: current,
            saved_toast: None,
            error: None,
        }
    }

    /// Whether the edit copy differs from what is saved.
    pub fn is_dirty(&self) -> bool {
        self.edit != self.saved
    }

    /// Whether the saved notice is still within its display window.
    pub fn toast_visible(&self) -> bool {
        self.saved_toast
            .is_some_and(|t| t.elapsed() < SAVED_TOAST_DURATION)
    }

    /// Drops an expired notice; returns true while one is still showing (the
    /// caller keeps repainting so the fade happens without input).
    pub fn tick_toast(&mut self) -> bool {
        if self.saved_toast.is_some() && !self.toast_visible() {
            self.saved_toast = None;
        }
        self.saved_toast.is_some()
    }
}

/// What the page asked `GuiApp` to do this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    /// 保存 was clicked: write `page.edit` to disk, then to the config global.
    Save,
}

/// Draws the page. `running` disables the controls (values only apply from
/// the next invocation); an `Unparseable` `file_state` disables 保存 so a
/// hand-maintained file that failed to parse is never overwritten.
pub fn render(
    ui: &mut egui::Ui,
    page: &mut SettingsPage,
    running: bool,
    file_state: &ConfigFileState,
) -> SettingsAction {
    let mut action = SettingsAction::None;
    let unparseable = matches!(file_state, ConfigFileState::Unparseable(_));

    ui.add_space(8.0);
    ui.heading("設定");
    ui.label(
        egui::RichText::new("変更は次回の開始・続行・追加実行から適用されます")
            .small()
            .weak(),
    );
    if running {
        ui.label(
            egui::RichText::new("実行中は変更できません")
                .small()
                .color(egui::Color32::from_rgb(0xb2, 0x6a, 0x00)),
        );
    }
    if unparseable {
        ui.label(
            egui::RichText::new(
                "⚠ config.json の読み込みに失敗したため、設定は保存できません。ファイルを修正するか削除してから再起動してください",
            )
            .color(egui::Color32::RED),
        );
    }
    ui.add_space(12.0);

    ui.add_enabled_ui(!running, |ui| {
        egui::Grid::new("timing_settings_grid")
            .num_columns(3)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("読み込み待ちタイムアウト（開始ボタン・スキップボタンが押せるようになるまで）");
                ui.add(
                    egui::DragValue::new(&mut page.edit.loading_timeout_s)
                        .range(LOADING_TIMEOUT_RANGE_S)
                        .clamp_existing_to_range(true)
                        .speed(1.0),
                );
                ui.label("秒");
                ui.end_row();

                ui.label("結果画面待ちタイムアウト");
                ui.add(
                    egui::DragValue::new(&mut page.edit.result_timeout_s)
                        .range(RESULT_TIMEOUT_RANGE_S)
                        .clamp_existing_to_range(true)
                        .speed(1.0),
                );
                ui.label("秒");
                ui.end_row();

                ui.label("結果撮影までの待ち時間");
                ui.add(
                    egui::DragValue::new(&mut page.edit.capture_delay_ms)
                        .range(CAPTURE_DELAY_RANGE_MS)
                        .clamp_existing_to_range(true)
                        .speed(10.0),
                );
                ui.label("ms");
                ui.end_row();

                ui.label("クリック再試行回数");
                ui.add(
                    egui::DragValue::new(&mut page.edit.max_click_retries)
                        .range(MAX_CLICK_RETRIES_RANGE)
                        .clamp_existing_to_range(true)
                        .speed(1.0),
                );
                ui.label("回");
                ui.end_row();
            });
    });

    ui.add_space(12.0);
    let dirty = page.is_dirty();
    ui.horizontal(|ui| {
        let can_save = dirty && !running && !unparseable;
        if ui
            .add_enabled(can_save, egui::Button::new("保存"))
            .clicked()
        {
            action = SettingsAction::Save;
        }
        if ui
            .add_enabled(!running, egui::Button::new("初期値に戻す"))
            .on_hover_text("4つの値を初期値に戻します（保存を押すまでファイルは変わりません）")
            .clicked()
        {
            page.edit = TimingSettings::defaults();
        }
        if dirty {
            ui.label(egui::RichText::new("未保存の変更があります").small().weak());
        }
        if page.toast_visible() {
            ui.label(
                egui::RichText::new("✅ 保存しました")
                    .color(egui::Color32::from_rgb(0x2e, 0x7d, 0x32)),
            );
        }
    });
    if let Some(err) = &page.error {
        ui.label(egui::RichText::new(err).color(egui::Color32::RED).small());
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_shipped_values() {
        assert_eq!(
            TimingSettings::defaults(),
            TimingSettings {
                loading_timeout_s: 30,
                result_timeout_s: 30,
                capture_delay_ms: 500,
                max_click_retries: 3,
            }
        );
    }

    #[test]
    fn from_config_clamps_out_of_range_values() {
        let mut cfg = AutomationConfig::default();
        cfg.loading_timeout_ms = 1000; // below the 5 s floor
        cfg.max_click_retries = 99; // above the 10 ceiling
        cfg.capture_delay_ms = 9999; // above 5000
        let t = TimingSettings::from_config(&cfg);
        assert_eq!(t.loading_timeout_s, 5);
        assert_eq!(t.max_click_retries, 10);
        assert_eq!(t.capture_delay_ms, 5000);
    }

    #[test]
    fn apply_to_touches_only_the_four_fields() {
        let mut cfg = AutomationConfig::default();
        cfg.brightness_threshold = 123.0;
        let t = TimingSettings {
            loading_timeout_s: 90,
            result_timeout_s: 45,
            capture_delay_ms: 750,
            max_click_retries: 5,
        };
        t.apply_to(&mut cfg);
        assert_eq!(cfg.loading_timeout_ms, 90_000);
        assert_eq!(cfg.result_timeout_ms, 45_000);
        assert_eq!(cfg.capture_delay_ms, 750);
        assert_eq!(cfg.max_click_retries, 5);
        assert_eq!(cfg.brightness_threshold, 123.0);
    }

    #[test]
    fn in_range_values_round_trip() {
        let t = TimingSettings {
            loading_timeout_s: 120,
            result_timeout_s: 60,
            capture_delay_ms: 0,
            max_click_retries: 0,
        };
        let mut cfg = AutomationConfig::default();
        t.apply_to(&mut cfg);
        assert_eq!(TimingSettings::from_config(&cfg), t);
    }

    #[test]
    fn page_is_dirty_only_when_edit_differs() {
        let mut page = SettingsPage::new(&AutomationConfig::default());
        assert!(!page.is_dirty());
        page.edit.loading_timeout_s += 1;
        assert!(page.is_dirty());
        page.edit = TimingSettings::defaults();
        assert!(!page.is_dirty());
    }
}
