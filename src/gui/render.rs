//! GUI rendering functions.
//!
//! Contains UI layout and component rendering logic.

use eframe::egui::{self, Color32, RichText, TextureHandle, Vec2};

use super::copyable::CopyToast;
use super::live_layout::{layout_live_panel, LiveLayout, TABLE_ROWS};
use super::resume_icons::{self, ResumeIconCache};
use super::state::{AutomationStatus, GuiState, ReviewState};
use crate::analysis::statistics::{ColumnStats, DataSetStats};

/// One-tap run-count presets shown beneath every run-count input. Edit this
/// single array to change the buttons everywhere they appear.
const COUNT_PRESETS: [u32; 4] = [100, 200, 500, 1000];

/// Column labels for the nine score columns, shared by the live plot and table.
const SCORE_COLUMN_LABELS: [&str; 9] = [
    "S1C1", "S1C2", "S1C3", "S2C1", "S2C2", "S2C3", "S3C1", "S3C2", "S3C3",
];

/// egui families of the live table: the fonts of the figure above it.
const TABLE_TEXT_FONT: &str = "table_text";
const TABLE_NUMBER_FONT: &str = "table_number";

/// Adds the live table's families to `fonts`. If an embedded font is broken, the
/// table uses the window's own font and the log says what to do.
pub fn add_table_fonts(fonts: &mut egui::FontDefinitions) {
    let checked = crate::analysis::fonts::register();
    if let Err(e) = &checked {
        crate::log(&format!("Warning: {:#}", e));
    }
    add_table_families(fonts, checked.is_ok());
}

/// `embedded_ok`: egui panics on font data it cannot read, so the embedded fonts
/// may only be handed to it once they are known to be fonts.
fn add_table_families(fonts: &mut egui::FontDefinitions, embedded_ok: bool) {
    let window_fonts = fonts.families[&egui::FontFamily::Proportional].clone();
    for (name, bytes) in [
        (TABLE_TEXT_FONT, crate::analysis::fonts::TEXT_BOLD),
        (TABLE_NUMBER_FONT, crate::analysis::fonts::NUMBER_MEDIUM),
    ] {
        let family = match embedded_ok {
            true => {
                fonts.font_data.insert(name.to_owned(), egui::FontData::from_static(bytes));
                vec![name.to_owned()]
            }
            false => window_fonts.clone(),
        };
        fonts.families.insert(egui::FontFamily::Name(name.into()), family);
    }
}

/// Abbreviate a score for the compact live table: values >= 1000 use a "k" suffix
/// (e.g. 284103 -> "284k", 1340813 -> "1341k"); smaller values are shown whole.
/// No real score reaches 10 million, but a mistyped correction can; those use "M".
/// Five characters at most, so nine columns fit side by side.
pub fn abbrev_k(v: f64) -> String {
    let r = v.round();
    if r < 1000.0 {
        format!("{}", r as i64)
    } else if r < 9_999_500.0 {
        format!("{}k", (r / 1000.0).round() as i64)
    } else {
        format!("{}M", (r / 1_000_000.0).round() as i64)
    }
}

/// Draw the live figure with its statistics table beneath, filling what is left
/// of `ui`. The table is always whole (see `live_layout`). Rows are Avg, Med,
/// Max, Min, Q1, Q3; columns are S1C1..S3C3, each under its box; values use the
/// `abbrev_k` abbreviation so they fit. Returns the figure's response, which
/// senses clicks, and where everything went; without `live` data the space stays
/// empty.
pub fn render_live_figure(
    ui: &mut egui::Ui,
    live: Option<(egui::TextureId, Vec2, &DataSetStats)>,
) -> Option<(egui::Response, LiveLayout)> {
    // Each metric is a name plus a field accessor (non-capturing closures coerce to
    // function pointers, so they share one type and live in a single array).
    let metrics: [(&str, fn(&ColumnStats) -> f64); TABLE_ROWS - 1] = [
        ("Avg", |c| c.mean),
        ("Med", |c| c.median),
        ("Max", |c| c.max as f64),
        ("Min", |c| c.min as f64),
        ("Q1", |c| c.quartile_1),
        ("Q3", |c| c.quartile_3),
    ];

    let avail = ui.available_rect_before_wrap();
    // Claim the whole area: a resizable panel takes its content's width, so it
    // would shrink to whatever the figure (or its absence) leaves used.
    ui.allocate_rect(avail, egui::Sense::hover());
    let (texture, figure_px, stats) = live?;
    // In a window too narrow for the panel's minimum width, `avail` runs past the
    // visible area; lay out only within what shows.
    let layout = layout_live_panel(avail.intersect(ui.clip_rect()), figure_px);

    // Images are Sense::hover() by default; without an explicit click sense,
    // secondary_clicked() never fires.
    let figure = ui.put(
        layout.figure,
        egui::Image::new((texture, layout.figure.size())).sense(egui::Sense::click()),
    );

    let cell = |ui: &mut egui::Ui, row, column, text: &str, family: &str| {
        let family = egui::FontFamily::Name(family.into());
        let mut text = RichText::new(text).font(egui::FontId::new(layout.font, family));
        if row == 0 || column == None {
            text = text.strong();
        }
        // Not selectable: selecting text would take the clicks that copy a column.
        ui.put(layout.cell(row, column), egui::Label::new(text).extend().selectable(false));
    };
    for row in (1..TABLE_ROWS).step_by(2) {
        ui.painter().rect_filled(layout.row(row), 0.0, ui.visuals().faint_bg_color);
    }
    for (k, label) in SCORE_COLUMN_LABELS.iter().enumerate() {
        cell(ui, 0, Some(k), label, TABLE_TEXT_FONT);
    }
    for (i, (name, accessor)) in metrics.into_iter().enumerate() {
        cell(ui, i + 1, None, name, TABLE_TEXT_FONT);
        for (k, column) in stats.columns.iter().enumerate() {
            cell(ui, i + 1, Some(k), &abbrev_k(accessor(column)), TABLE_NUMBER_FONT);
        }
    }
    Some((figure, layout))
}

/// Renders a run-count input: a numeric DragValue (drag or click-to-type,
/// clamped 1..=9999) followed by a row of one-tap preset buttons that set the
/// value directly. Shared by the idle 実行回数 input and the 追加実行 count so
/// both behave identically.
fn render_count_input(ui: &mut egui::Ui, label: &str, value: &mut u32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::DragValue::new(value)
                .range(1..=9999)
                .speed(1.0),
        );
        ui.label("回");
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for preset in COUNT_PRESETS {
            if ui.button(preset.to_string()).clicked() {
                *value = preset;
            }
        }
    });
}

/// The 追加実行 (extend) control: a warning to return to the ② screen, a
/// count input with presets, and a button. Sets `actions.extend` when pressed.
/// `additional` is the GuiState field holding the extend count.
fn render_extend_section(ui: &mut egui::Ui, additional: &mut u32, actions: &mut PanelActions) {
    ui.add_space(16.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("追加実行").strong());
    ui.add_space(4.0);
    ui.label(
        RichText::new("⚠ ②のリハーサル開始画面に戻してから追加実行してください")
            .color(Color32::from_rgb(200, 120, 0))
            .small(),
    );
    ui.add_space(6.0);
    render_count_input(ui, "追加回数:", additional);
    ui.add_space(8.0);
    if ui.button(RichText::new("➕ 追加実行").size(16.0)).clicked() {
        actions.extend = true;
    }
}

/// Render a single guide image with label above.
pub fn render_guide_image(
    ui: &mut egui::Ui,
    texture: &Option<TextureHandle>,
    label: &str,
) {
    // Label above the image
    ui.label(RichText::new(label).strong());
    ui.add_space(4.0);

    let available_width = ui.available_width() - 8.0; // Leave some margin

    if let Some(tex) = texture {
        // Preserve original aspect ratio
        let orig_size = tex.size_vec2();
        let aspect_ratio = orig_size.y / orig_size.x;
        let image_height = available_width * aspect_ratio;
        ui.image((tex.id(), Vec2::new(available_width, image_height)));
    } else {
        // Placeholder when image not loaded (use 16:9 as default)
        let image_height = available_width * 1.78; // 9:16 portrait ratio
        let (rect, _response) = ui.allocate_exact_size(
            Vec2::new(available_width, image_height),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(rect, 4.0, Color32::from_gray(200));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "画像",
            egui::FontId::proportional(16.0),
            Color32::from_gray(100),
        );
    }
}

/// Click signals collected from the state-driven control panel in one frame.
/// Each field is true if the corresponding button was clicked this frame.
#[derive(Default)]
pub struct PanelActions {
    pub start: bool,
    pub stop: bool,
    pub continue_run: bool,
    pub generate_charts: bool,
    pub open_folder: bool,
    pub refresh_resumable: bool,
    pub resume_selected: bool,
    /// Return from a terminal state to Idle (start a fresh run / reach the picker).
    pub back_to_idle: bool,
    /// Dismiss the session at `state.selected_resume` from the resume picker.
    pub dismiss_selected: bool,
    /// Run additional iterations into the most recent session's folder.
    pub extend: bool,
    /// Open the OCR result review/edit window for the latest session.
    pub open_review: bool,
}

/// Signals collected from the review/edit window in one frame.
#[derive(Default)]
pub struct ReviewActions {
    /// 保存 pressed: write the edited rows back to the CSVs.
    pub save: bool,
    /// The window was closed (X) — drop the review state's `open` flag.
    pub close: bool,
    /// A row's 📷 was clicked: toggle that iteration's expanded inline crops.
    pub toggle_expand: Option<u32>,
    /// A row's ✓ was clicked: mark that iteration `verified` (resolve a correct
    /// flagged/repaired row without changing its values).
    pub mark_verified: Option<u32>,
}

/// Renders the entire third column as a single state-driven panel: only the
/// controls relevant to the current automation state are shown. The caller
/// must wrap this in a vertical ScrollArea so content can never clip.
pub fn render_control_panel(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    resume_icons: &ResumeIconCache,
) -> PanelActions {
    let mut actions = PanelActions::default();
    // Clone the status so we can read it while mutating other GuiState fields
    // (the run-count DragValue and the resume combo both borrow state mutably).
    let status = state.status.clone();

    match &status {
        AutomationStatus::Idle => render_idle(ui, state, &mut actions, resume_icons),
        AutomationStatus::Running { current, total, .. } => {
            render_running(ui, state, *current, *total, &mut actions)
        }
        AutomationStatus::Completed { .. }
        | AutomationStatus::Aborted { .. }
        | AutomationStatus::Error { .. } => {
            render_finished(ui, state, &status, &mut actions)
        }
    }

    actions
}

/// Idle: run-count input + Start, then the resume picker only if the on-disk
/// scan found interrupted sessions.
fn render_idle(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut PanelActions,
    resume_icons: &ResumeIconCache,
) {
    ui.label(RichText::new("② 回数を設定して開始").strong());
    ui.add_space(8.0);

    render_count_input(ui, "実行回数:", &mut state.iterations);

    ui.add_space(8.0);
    // Pre-run preference: when on, the running panel shows a live score-distribution
    // figure that updates as each iteration completes. Chosen here, before Start,
    // because once a run begins the automation takes over the mouse and the user is
    // asked not to move it — so it cannot be toggled from the running panel.
    ui.checkbox(&mut state.show_live_chart, "ライブ分布を表示")
        .on_hover_text("実行中に9つのスコア分布（箱ひげ図）をリアルタイム表示します");

    ui.add_space(12.0);
    if ui.button(RichText::new("▶ 開始").size(18.0)).clicked() {
        actions.start = true;
    }

    // Shortcut to the most recent session's results, so charts/folder stay
    // reachable after returning to Idle (e.g. via the terminal-state 戻る button)
    // without having to re-enter a finished state.
    if state.latest_session_path.is_some() {
        ui.add_space(16.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(RichText::new("前回の結果").strong());
        ui.add_space(6.0);
        if ui.button("📊 グラフを生成").clicked() {
            actions.generate_charts = true;
        }
        ui.add_space(6.0);
        if ui.button("📁 フォルダを開く").clicked() {
            actions.open_folder = true;
        }
        ui.add_space(6.0);
        if ui
            .button("📝 結果を確認・修正")
            .on_hover_text("OCR結果を一覧し、画像を見ながら手動で修正できます")
            .clicked()
        {
            actions.open_review = true;
        }
        render_extend_section(ui, &mut state.additional_iterations, actions);
    }

    if !state.resumable_sessions.is_empty() {
        ui.add_space(20.0);
        ui.separator();
        render_resume_section(ui, state, actions, resume_icons);
    }
}

/// Running: read-only count derived from the live run, warning, progress,
/// elapsed, and Stop. No editable input and no Start, so the count shown here
/// can never contradict the run in progress.
fn render_running(
    ui: &mut egui::Ui,
    state: &GuiState,
    current: u32,
    total: u32,
    actions: &mut PanelActions,
) {
    ui.heading(RichText::new("実行中").color(Color32::from_rgb(0, 120, 200)));
    ui.add_space(8.0);

    let line = if current >= 1 {
        format!("{}回 実行中 — {}回目", total, current)
    } else {
        format!("{}回 実行中 — 準備中", total)
    };
    ui.label(RichText::new(line).size(15.0));

    ui.add_space(4.0);
    ui.label(
        RichText::new("⚠ 実行中はマウスを動かさないでください")
            .color(Color32::from_rgb(200, 120, 0))
            .small(),
    );

    ui.add_space(8.0);
    ui.add(
        egui::ProgressBar::new(state.status.progress())
            .show_percentage()
            .animate(true),
    );

    if let Some(elapsed) = state.status.elapsed_text() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("経過時間:");
            ui.label(elapsed);
        });
    }

    ui.add_space(12.0);
    if ui.button(RichText::new("◼ 停止").size(18.0)).clicked() {
        actions.stop = true;
    }
    // The live score-distribution figure (when enabled) is shown large in a separate
    // right-hand side panel, not here, so it is actually readable.
}

/// Finished (Completed/Aborted/Error): colored summary + progress, one
/// Continue button when interrupted with runs left, the generated-files list,
/// and chart/folder actions.
fn render_finished(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    status: &AutomationStatus,
    actions: &mut PanelActions,
) {
    // Always offer a way back to Idle. Without this, a terminal state (notably a
    // "game not running" error with no session) would be a dead end: no Start
    // (idle-only) and possibly no 続行, leaving the panel unmanipulable.
    if ui
        .button("← 戻る")
        .on_hover_text("待機中に戻り、新しい実行を開始できます")
        .clicked()
    {
        actions.back_to_idle = true;
    }
    ui.add_space(8.0);

    let (heading, color) = match status {
        AutomationStatus::Completed { .. } => ("完了", Color32::from_rgb(0, 150, 0)),
        AutomationStatus::Aborted { .. } => ("中断", Color32::from_rgb(200, 150, 0)),
        AutomationStatus::Error { .. } => ("エラー", Color32::from_rgb(200, 0, 0)),
        _ => ("", Color32::GRAY),
    };
    ui.heading(RichText::new(heading).color(color));
    ui.add_space(8.0);
    ui.label(RichText::new(status.status_text()).color(color));

    ui.add_space(8.0);
    ui.add(egui::ProgressBar::new(status.progress()).show_percentage());

    if let Some((completed, total, _)) = status.resumable() {
        let remaining = total.saturating_sub(completed);
        ui.add_space(12.0);
        // Prominent instruction: the user must return to the ② screen first.
        ui.label(
            RichText::new("⚠ ②のリハーサル開始画面に戻してから「続行」を押してください")
                .color(Color32::from_rgb(200, 120, 0))
                .strong(),
        );
        ui.add_space(6.0);
        if ui
            .button(RichText::new(format!("⏵ 続行 (残り {}回)", remaining)).size(18.0))
            .clicked()
        {
            actions.continue_run = true;
        }
    }

    let session_path = match status {
        AutomationStatus::Completed { session_path, .. } => Some(session_path.clone()),
        AutomationStatus::Aborted { session_path, .. } => session_path.clone(),
        AutomationStatus::Error { session_path, .. } => session_path.clone(),
        _ => None,
    };
    // A refused start or resume ran nothing: the result actions below would open
    // the previous session's results as if they were this one's.
    let Some(session_path) = session_path else {
        return;
    };
    render_generated_files(ui, &session_path);

    ui.add_space(16.0);
    ui.heading("アクション");
    ui.add_space(8.0);
    if ui.button("📊 グラフを生成").clicked() {
        actions.generate_charts = true;
    }
    ui.add_space(8.0);
    ui.add_enabled_ui(state.latest_session_path.is_some(), |ui| {
        if ui.button("📁 フォルダを開く").clicked() {
            actions.open_folder = true;
        }
    });
    ui.add_space(8.0);
    // Prompt the user to check rows that still need attention. The count is
    // cached at run-finish and recomputed after each review save, so it shrinks
    // as rows are verified/corrected (no per-frame CSV read here).
    if let Some((flagged, repaired)) = state.attention_counts {
        if flagged > 0 || repaired > 0 {
            let (msg, color) = if flagged > 0 {
                let mut m = format!("⚠ 要確認の行が {}件 あります", flagged);
                if repaired > 0 {
                    m.push_str(&format!("（自動修復 {}件）", repaired));
                }
                m.push_str("。「結果を確認・修正」で確認してください。");
                (m, Color32::from_rgb(200, 60, 0))
            } else {
                (
                    format!(
                        "自動修復された行が {}件 あります。「結果を確認・修正」で確認できます。",
                        repaired
                    ),
                    Color32::from_rgb(0, 120, 200),
                )
            };
            ui.label(RichText::new(msg).color(color).strong());
            ui.add_space(6.0);
        }
    }
    ui.add_enabled_ui(state.latest_session_path.is_some(), |ui| {
        if ui
            .button("📝 結果を確認・修正")
            .on_hover_text("OCR結果を一覧し、画像を見ながら手動で修正できます")
            .clicked()
        {
            actions.open_review = true;
        }
    });

    // 追加実行 (extend): only for a finished series that is NOT resumable
    // (Completed, or a non-resumable terminal state) and that has a folder.
    // Mutually exclusive with the 続行 button rendered above.
    if status.resumable().is_none() {
        render_extend_section(ui, &mut state.additional_iterations, actions);
    }
}

/// Lists which result files exist in a finished session's folder.
fn render_generated_files(ui: &mut egui::Ui, session_path: &std::path::Path) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("生成ファイル:").strong());
    ui.add_space(4.0);

    let results_csv = session_path.join("results.csv");
    let stats_json = session_path.join("statistics.json");
    let charts_dir = session_path.join("charts");

    if results_csv.exists() {
        ui.label("  ✓ results.csv (OCR結果)");
    }
    if stats_json.exists() {
        ui.label("  ✓ statistics.json (統計データ)");
    }
    if charts_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(&charts_dir) {
            let chart_count = entries
                .filter(|e| {
                    e.as_ref()
                        .map(|e| {
                            e.path().extension().map(|x| x == "png").unwrap_or(false)
                        })
                        .unwrap_or(false)
                })
                .count();
            if chart_count > 0 {
                ui.label(format!("  ✓ charts/ ({}個のグラフ)", chart_count));
            }
        }
    }

    ui.add_space(4.0);
    ui.label(
        RichText::new("「フォルダを開く」で結果を確認")
            .color(Color32::from_rgb(0, 120, 200)),
    );
}

/// Colour for a recovery flag badge.
fn recovery_color(recovery: &str) -> Color32 {
    match recovery {
        "ok" => Color32::from_rgb(0, 150, 0),
        "repaired" => Color32::from_rgb(0, 120, 200),
        "manual" => Color32::from_rgb(150, 0, 150),
        "verified" => Color32::from_rgb(0, 160, 130), // teal: human-confirmed
        _ => Color32::from_rgb(200, 60, 0), // flagged / unknown
    }
}

/// Renders the body of the review/edit window: a filtered, editable table of OCR
/// results on the left and a screenshot preview pane on the right. Reads and
/// mutates `review` (the edit buffers, filter, dirty flag) and emits clicks into
/// `actions` for the caller to dispatch (load preview / save / close).
pub fn render_review_window_contents(
    ui: &mut egui::Ui,
    review: &mut ReviewState,
    actions: &mut ReviewActions,
    copy_toast: &mut Option<CopyToast>,
) {
    ui.horizontal(|ui| {
        // Per-status visibility toggles (attention-first). Each is colour-matched
        // to its recovery badge.
        let status_chk = |ui: &mut egui::Ui, on: &mut bool, label: &str| {
            ui.checkbox(on, RichText::new(label).color(recovery_color(label)));
        };
        status_chk(ui, &mut review.show_flagged, "flagged");
        status_chk(ui, &mut review.show_repaired, "repaired");
        status_chk(ui, &mut review.show_ok, "ok");
        status_chk(ui, &mut review.show_manual, "manual");
        status_chk(ui, &mut review.show_verified, "verified");
        ui.checkbox(&mut review.show_all, "すべて表示");
        ui.separator();
        // Live substring search over the score cells + iteration (Ctrl+F style).
        // Ctrl+F focuses the box — `ui.input` here reads this review viewport's
        // own input, so the shortcut only fires while the review window is active.
        let focus_search = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F));
        ui.label("🔍");
        let search_resp = ui.add(
            egui::TextEdit::singleline(&mut review.search)
                .hint_text("スコア検索 (Ctrl+F)")
                .desired_width(120.0),
        );
        if focus_search {
            search_resp.request_focus();
        }
        if !review.search.is_empty() && ui.small_button("✕").on_hover_text("検索をクリア").clicked() {
            review.search.clear();
        }
    });
    ui.add_space(2.0);

    // Snapshot which rows to show (index list) so the borrow on `review.rows`
    // during filtering does not collide with the mutable cell editing below.
    // Status toggle AND the search filter both apply; search persists across
    // status changes because it is independent state.
    let q = review.search.trim().to_lowercase();
    let visible: Vec<usize> = (0..review.rows.len())
        .filter(|&i| {
            let status_on = review.show_all
                || match review.rows[i].recovery.as_str() {
                    "repaired" => review.show_repaired,
                    "flagged" => review.show_flagged,
                    "manual" => review.show_manual,
                    "verified" => review.show_verified,
                    _ => review.show_ok, // "ok" and any legacy/blank value
                };
            if !status_on {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            // Match the saved scores as well as the live edit buffers: a row
            // found via a cell value must not vanish mid-edit when the buffer
            // stops matching — it only drops out once a save changes the data.
            review.rows[i].iteration.to_string().contains(&q)
                || review.rows[i]
                    .scores
                    .iter()
                    .flatten()
                    .any(|v| v.to_string().contains(&q))
                || review.edits[i]
                    .iter()
                    .flatten()
                    .any(|s| s.to_lowercase().contains(&q))
        })
        .collect();

    ui.horizontal(|ui| {
        ui.label(format!("表示 {} / 全 {} 件", visible.len(), review.rows.len()));
        ui.separator();
        if ui
            .add_enabled(review.dirty, egui::Button::new(RichText::new("💾 保存").strong()))
            .clicked()
        {
            actions.save = true;
        }
        if review.dirty {
            ui.label(
                RichText::new("● 未保存の変更")
                    .color(Color32::from_rgb(200, 120, 0))
                    .small(),
            );
        }
        ui.separator();
        ui.label(
            RichText::new("📷 で画像を表示・セルを編集して「保存」")
                .small()
                .color(Color32::from_rgb(0, 120, 200)),
        );
    });
    ui.separator();

    if visible.is_empty() {
        ui.label("要確認の行はありません（「すべて表示」で全件表示）");
        return;
    }

    // Dynamic column sizing: the cells fill the window width and grow when the
    // window is widened (no fixed 72px cap). Reserve room for the leading "#"
    // column and the trailing cluster (状態 badge + the ✓ verify button + the 📷
    // expand button), split the rest over the nine score cells, and clamp so
    // cells stay readable but never absurdly wide.
    let iter_w = 44.0_f32; // fits "1000"
    let trailing_w = 200.0_f32; // 状態 badge + ✓ + 📷 (must fit all three)
    let avail_w = ui.available_width();
    let cell_w = ((avail_w - iter_w - trailing_w) / 9.0).clamp(60.0, 160.0);
    let sp = ui.spacing().item_spacing.x;
    // A stage's three cells laid out in a `ui.horizontal` span 3 cells + 2 gaps.
    // The per-stage crop below uses this exact width so it sits flush under them.
    let group_w = cell_w * 3.0 + sp * 2.0;

    egui::ScrollArea::both()
        .id_source("review_table_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Header row, aligned to the same widths as the data rows.
            ui.horizontal(|ui| {
                ui.add_sized([iter_w, 20.0], egui::Label::new(RichText::new("#").strong()));
                for name in ["ステージ1", "ステージ2", "ステージ3"] {
                    ui.add_sized([group_w, 20.0], egui::Label::new(RichText::new(name).strong()));
                }
                ui.label(RichText::new("状態").strong());
            });
            ui.separator();

            for &i in &visible {
                let iteration = review.rows[i].iteration;
                let expanded = review.expanded == Some(iteration);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [iter_w, 20.0],
                        egui::Label::new(RichText::new(iteration.to_string())),
                    );
                    for s in 0..3 {
                        ui.vertical(|ui| {
                            // The three editable cells for this stage.
                            ui.horizontal(|ui| {
                                for c in 0..3 {
                                    let resp = ui.add_sized(
                                        [cell_w, 20.0],
                                        egui::TextEdit::singleline(&mut review.edits[i][s][c])
                                            .id_source(("cell", i, s, c)),
                                    );
                                    if resp.changed() {
                                        review.dirty = true;
                                    }
                                }
                            });
                            // When expanded, this stage's crop (character icons +
                            // printed scores) sits directly under its three cells,
                            // exactly as wide as the cell group. The mutable borrow
                            // of `review.edits` above has ended, so the immutable
                            // read of `review.preview` here is fine.
                            if expanded {
                                draw_stage_crop(ui, review, iteration, s, group_w, copy_toast);
                            }
                        });
                    }
                    let rec = review.rows[i].recovery.clone();
                    ui.label(RichText::new(&rec).color(recovery_color(&rec)).small());
                    // Resolve a correct-but-flagged (or repaired) row: mark it
                    // `verified` without touching its values. Not offered for
                    // already-resolved (ok/manual/verified) rows.
                    if rec == "flagged" || rec == "repaired" {
                        if ui
                            .small_button("✓")
                            .on_hover_text("確認済みにする（値はそのまま）")
                            .clicked()
                        {
                            actions.mark_verified = Some(iteration);
                        }
                    }
                    let label = if expanded { "📷✓" } else { "📷" };
                    if ui
                        .button(label)
                        .on_hover_text("画像で確認（クリックで開閉）")
                        .clicked()
                    {
                        actions.toggle_expand = Some(iteration);
                    }
                });
                ui.separator();
            }
        });
}

/// Draw one stage's inline review crop — the character portraits and their
/// printed scores — as a UV sub-region of the expanded row's already-loaded
/// full screenshot texture. `width` is the stage's three-cell width; the height
/// follows the crop's native pixel aspect so the image is never distorted.
fn draw_stage_crop(
    ui: &mut egui::Ui,
    review: &ReviewState,
    iteration: u32,
    stage: usize,
    width: f32,
    copy_toast: &mut Option<CopyToast>,
) {
    let tex = match &review.preview {
        Some((iter, tex)) if *iter == iteration => tex,
        _ => {
            // Texture not yet cached for this row (loads on the dispatch after the
            // 📷 click); show a hint rather than a blank gap.
            ui.add_space(2.0);
            ui.label(RichText::new("画像を読み込み中…").small().weak());
            return;
        }
    };
    let cfg = crate::automation::get_config();
    let crop = crate::automation::review_crop_rect(&cfg, stage);
    if crop.width <= 0.0 || crop.height <= 0.0 {
        return;
    }
    let uv = egui::Rect::from_min_max(
        egui::pos2(crop.x, crop.y),
        egui::pos2(crop.x + crop.width, crop.y + crop.height),
    );
    // Native aspect from the actual loaded texture (e.g. 721x1281), not a
    // hardcoded constant, so any capture resolution renders undistorted.
    let tex_sz = tex.size_vec2();
    let crop_w_px = (crop.width * tex_sz.x).max(1.0);
    let crop_h_px = (crop.height * tex_sz.y).max(1.0);
    let height = width * (crop_h_px / crop_w_px);
    ui.add_space(2.0);
    // Sense::click is required: egui images default to Sense::hover, on which
    // secondary_clicked() never fires.
    let resp = ui.add(
        egui::Image::new((tex.id(), Vec2::new(width, height)))
            .uv(uv)
            .sense(egui::Sense::click()),
    );
    // Right-click copies this crop at the screenshot's native resolution. The
    // full-screenshot RGBA is not retained after texture upload, so re-read the
    // PNG from disk and cut the same relative rect out of it. `crop` is Copy;
    // the path is snapshotted so the closure borrows nothing from `review`.
    let path = review
        .rows
        .iter()
        .find(|r| r.iteration == iteration)
        .map(|r| r.screenshot.clone());
    super::copyable::copy_on_right_click(
        ui,
        &resp,
        egui::Id::new(("copy_stage_crop", iteration, stage)),
        copy_toast,
        move || {
            let path =
                path.ok_or_else(|| anyhow::anyhow!("iteration {} not in review rows", iteration))?;
            let img = image::open(&path)?.to_rgba8();
            let (iw, ih) = (img.width(), img.height());
            let x = ((crop.x * iw as f32).round() as u32).min(iw.saturating_sub(1));
            let y = ((crop.y * ih as f32).round() as u32).min(ih.saturating_sub(1));
            let w = ((crop.width * iw as f32).round() as u32).clamp(1, iw - x);
            let h = ((crop.height * ih as f32).round() as u32).clamp(1, ih - y);
            let cropped = image::imageops::crop_imm(&img, x, y, w, h).to_image();
            Ok((w, h, cropped.into_raw()))
        },
    );
}

/// Idle-only resume picker, collapsed by default so it never feels always-on.
/// The caller guarantees the list is non-empty. Each interrupted session gets
/// its own row with a ▶再開 (resume) and a ✕ (dismiss) button; dismissing marks
/// the session done on disk so it never lists again.
fn render_resume_section(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut PanelActions,
    resume_icons: &ResumeIconCache,
) {
    let count = state.resumable_sessions.len();

    // Snapshot the row labels (and paths, for the portrait strips) first so the
    // picker can mutate `state` (the selected-index channel) inside the loop
    // without a borrow conflict.
    let rows: Vec<(usize, String, std::path::PathBuf)> = state
        .resumable_sessions
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let name = s.path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            (i, format!("{} — {}/{}回", name, s.completed, s.total), s.path.clone())
        })
        .collect();

    egui::CollapsingHeader::new(format!("中断したセッションを再開 ({}件)", count))
        .id_source("resume_sessions_collapsing")
        .show(ui, |ui| {
            ui.label(
                RichText::new("⚠ ②のリハーサル開始画面に戻してから再開してください")
                    .color(Color32::from_rgb(200, 120, 0))
                    .small(),
            );
            ui.add_space(6.0);

            for (i, label, path) in rows {
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("▶ 再開").size(14.0)).clicked() {
                        state.selected_resume = Some(i);
                        actions.resume_selected = true;
                    }
                    if ui
                        .button("非表示")
                        .on_hover_text("このセッションをリストに表示しません（フォルダとデータは残ります）")
                        .clicked()
                    {
                        state.selected_resume = Some(i);
                        actions.dismiss_selected = true;
                    }
                    // Nine portraits of this session's lineup (none for sessions
                    // predating start-page capture), then the name and count.
                    resume_icons::draw_strip(ui, resume_icons, &path);
                    ui.label(label);
                });
            }

            ui.add_space(6.0);
            if ui.button("🔄 更新").clicked() {
                actions.refresh_resumable = true;
            }
        });
}

#[cfg(test)]
mod finished_panel_tests {
    use super::*;

    /// The texts of the finished panel for an error in `session_path`, while an
    /// earlier session with rows to check is the latest one.
    fn texts(session_path: Option<&str>) -> Vec<String> {
        let status = AutomationStatus::Error {
            completed: 1,
            total: 5,
            message: "refused".into(),
            session_path: session_path.map(Into::into),
        };
        let mut state = GuiState {
            latest_session_path: Some("previous".into()),
            attention_counts: Some((2, 0)),
            ..Default::default()
        };
        let out = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_finished(ui, &mut state, &status, &mut PanelActions::default());
            });
        });
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_error_without_a_session_offers_no_results_of_another() {
        let has = |texts: &[String], part: &str| texts.iter().any(|t| t.contains(part));
        let (with, without) = (texts(Some("this")), texts(None));
        for part in ["グラフを生成", "フォルダを開く", "結果を確認・修正", "要確認の行"] {
            assert!(has(&with, part), "{part}");
            assert!(!has(&without, part), "{part}");
        }
        assert!(has(&without, "refused") && has(&without, "戻る"));
    }
}

#[cfg(test)]
mod live_figure_tests {
    use super::*;

    #[test]
    fn scores_take_five_characters_at_most() {
        for (score, text) in [
            (999, "999"),
            (284_103, "284k"),
            (1_340_813, "1341k"),
            (9_999_499, "9999k"),
            (9_999_500, "10M"),
            (u32::MAX, "4295M"),
        ] {
            assert_eq!(abbrev_k(score as f64), text);
        }
    }

    #[test]
    fn a_broken_embedded_font_leaves_the_table_readable() {
        // The broken data is never handed over, or egui would panic on it.
        let mut fonts = egui::FontDefinitions::default();
        let known = fonts.font_data.len();
        add_table_families(&mut fonts, false);
        assert_eq!(fonts.font_data.len(), known);
        let texts = texts_with(fonts, Vec2::new(1380.0, 760.0), 1_199_234);
        assert_eq!(texts.iter().filter(|t| t.0 == "1199k").count(), 54);
    }

    /// Every text the live panel draws in a window of `size` when all scores are
    /// `score`, as `(text, where it is, visible area)`, after the layout has settled.
    fn texts(size: Vec2, score: u32) -> Vec<(String, egui::Rect, egui::Rect)> {
        let mut fonts = egui::FontDefinitions::default();
        add_table_fonts(&mut fonts);
        texts_with(fonts, size, score)
    }

    fn texts_with(
        fonts: egui::FontDefinitions,
        size: Vec2,
        score: u32,
    ) -> Vec<(String, egui::Rect, egui::Rect)> {
        let stats = DataSetStats::from_score_rows(&[[[score; 3]; 3]; 5]);
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let out = ctx.run(input, |ctx| {
                egui::SidePanel::left("guide").exact_width(300.0).show(ctx, |_| {});
                egui::SidePanel::right("live").default_width(760.0).min_width(380.0).show(
                    ctx,
                    |ui| {
                        ui.heading("heading");
                        let size = Vec2::new(1200.0, 670.0);
                        render_live_figure(ui, Some((egui::TextureId::default(), size, &stats)));
                    },
                );
            });
            shapes = out.shapes;
        }
        shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                    s.clip_rect.intersect(screen),
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn panel_keeps_its_width_with_and_without_data() {
        let stats = DataSetStats::from_score_rows(&[[[500_000; 3]; 3]; 5]);
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        add_table_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        // A wide, short window: the figure is far narrower than the panel.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1380.0, 450.0));
        for frame in 0..8 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut width = 0.0;
            let _ = ctx.run(input, |ctx| {
                let panel = egui::SidePanel::right("live").default_width(760.0).min_width(380.0);
                width = panel
                    .show(ctx, |ui| {
                        let size = Vec2::new(1200.0, 670.0);
                        let live = (egui::TextureId::default(), size, &stats);
                        render_live_figure(ui, (frame >= 4).then_some(live));
                    })
                    .response
                    .rect
                    .width();
            });
            assert!((width - 760.0).abs() < 20.0, "frame {frame}: {width}");
        }
    }

    #[test]
    fn whole_table_is_visible_at_every_window_size() {
        let sizes =
            [(1380.0, 760.0), (560.0, 450.0), (1380.0, 450.0), (2400.0, 450.0), (700.0, 1400.0)];
        // A high real score, and the widest text a mistyped one can give.
        let scores = [(1_199_234, "1199k", 2.0), (4_294_000_000, "4294M", 1.0)];
        for ((w, h), (score, shown, min_gap)) in
            sizes.into_iter().flat_map(|size| scores.map(|score| (size, score)))
        {
            let texts = texts(Vec2::new(w, h), score);
            for name in ["Avg", "Med", "Max", "Min", "Q1", "Q3"] {
                assert_eq!(texts.iter().filter(|t| t.0 == name).count(), 1, "{w}x{h}: {name}");
            }
            assert_eq!(texts.iter().filter(|t| t.0 == shown).count(), 54, "{w}x{h}: {shown}");
            for (text, rect, visible) in &texts {
                assert!(visible.contains_rect(*rect), "{w}x{h}: {text} at {rect:?}, visible {visible:?}");
            }
            // Texts side by side in a row keep a readable gap.
            for (i, a) in texts.iter().enumerate() {
                for b in &texts[i + 1..] {
                    if a.1.y_range().contains(b.1.center().y) {
                        let gap = (b.1.left() - a.1.right()).max(a.1.left() - b.1.right());
                        assert!(gap >= min_gap, "{w}x{h}: {} and {} are {gap} apart", a.0, b.0);
                    }
                }
            }
        }
    }
}
