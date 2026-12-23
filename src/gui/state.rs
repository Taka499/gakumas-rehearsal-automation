//! GUI application state management.
//!
//! Tracks user input values and automation status for display.

use crate::automation::results_edit::ReviewRow;
use crate::automation::session_meta::{count_captured, read_meta, ResumableSession};
use eframe::egui::TextureHandle;
use std::path::PathBuf;
use std::time::Instant;

/// State for the OCR result review/edit window (see EXECPLAN_OCR_REVIEW_EDIT_GUI).
///
/// Holds the loaded result rows for one finished session, parallel editable text
/// buffers (one nine-cell grid per row), the filter/dirty flags, and the
/// currently-previewed screenshot texture. `Debug` is implemented by hand because
/// `TextureHandle` is a GPU handle we do not want to format.
pub struct ReviewState {
    pub session_path: PathBuf,
    pub rows: Vec<ReviewRow>,
    /// Per-row editable score strings, parallel to `rows`: `edits[row][stage][slot]`.
    pub edits: Vec<[[String; 3]; 3]>,
    /// Master override: when true, every status is shown regardless of the
    /// per-status toggles below (search still narrows).
    pub show_all: bool,
    /// Per-status visibility toggles. Default: flagged only — the rows a human
    /// must act on (repaired rows were auto-fixed and satisfy the checksum, so
    /// they start hidden). Combined with `search` (AND).
    pub show_ok: bool,
    pub show_repaired: bool,
    pub show_flagged: bool,
    pub show_manual: bool,
    /// Rows the user reviewed and confirmed correct without editing (resolved).
    pub show_verified: bool,
    /// Live substring filter over the score cells + iteration (Ctrl+F style).
    /// Independent of the status toggles, so it persists as they change.
    pub search: String,
    /// An edit buffer differs from the saved value (enables 保存).
    pub dirty: bool,
    /// The screenshot currently rendered in the preview pane: `(iteration, texture)`.
    pub preview: Option<(u32, TextureHandle)>,
    /// Iteration whose row is expanded to show inline per-stage crops, or None.
    pub expanded: Option<u32>,
    /// Whether the review window is shown.
    pub open: bool,
}

impl ReviewState {
    /// Fresh review state with the default filters: only `flagged` visible
    /// (per docs/EXECPLAN_CHANGELOG_AND_JP_NOTES.md M1 — the window opens on
    /// the rows that need a human decision).
    pub fn with_default_filters(
        session_path: PathBuf,
        rows: Vec<ReviewRow>,
        edits: Vec<[[String; 3]; 3]>,
    ) -> Self {
        Self {
            session_path,
            rows,
            edits,
            show_all: false,
            show_ok: false,
            show_repaired: false,
            show_flagged: true,
            show_manual: false,
            show_verified: false,
            search: String::new(),
            dirty: false,
            preview: None,
            expanded: None,
            open: true,
        }
    }
}

impl std::fmt::Debug for ReviewState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewState")
            .field("session_path", &self.session_path)
            .field("rows", &self.rows.len())
            .field("show_flagged", &self.show_flagged)
            .field("show_repaired", &self.show_repaired)
            .field("show_verified", &self.show_verified)
            .field("search", &self.search)
            .field("dirty", &self.dirty)
            .field("open", &self.open)
            .field("expanded", &self.expanded)
            .field("preview_iter", &self.preview.as_ref().map(|(i, _)| *i))
            .finish()
    }
}

/// Auto-update UI state, shown in the header panel (see
/// docs/EXECPLAN_AUTO_UPDATE_DISTRIBUTION.md M4). Fed by a background check
/// thread at startup; install runs on a worker thread. All failures are inert:
/// the app keeps working as-is.
#[derive(Clone, Debug, Default)]
pub enum UpdateUiState {
    /// No update known: check still pending, channel unreachable (silent by
    /// design), or already up to date.
    #[default]
    Idle,
    /// A newer release exists; the header shows the one-click update button.
    Available(crate::update::UpdateInfo),
    /// Download + verify + install running on a worker thread.
    Downloading,
    /// Installed and swapped in; the new exe takes over on the next launch.
    ReadyToRestart,
    /// Install failed; the running installation is untouched.
    Failed(String),
}

/// Feedback-form state (docs/EXECPLAN_FEEDBACK_FORM.md): a floating window
/// opened from the header's フィードバック button. The send runs on a worker
/// thread (like the update check); on failure the typed message is kept so
/// the user can retry.
#[derive(Debug)]
pub struct FeedbackUiState {
    /// Whether the form window is shown.
    pub open: bool,
    /// Selected category; バグ additionally shows the session-log picker.
    pub category: crate::feedback::FeedbackCategory,
    /// The user's message (preserved across failures and cancels).
    pub message: String,
    /// Recent sessions offered by the log picker, newest first. Refreshed
    /// each time the form opens.
    pub sessions: Vec<crate::feedback::SessionLogEntry>,
    /// Index into `sessions` of the log to attach; `None` = 添付しない.
    pub selected_log: Option<usize>,
    /// A send is in flight on a worker thread.
    pub sending: bool,
    /// User-facing error from the last send attempt, shown inline in red.
    pub error: Option<String>,
    /// When the last successful send finished; the header shows a
    /// 「✅ 送信しました」 notice for a few seconds after.
    pub sent_toast: Option<Instant>,
}

impl Default for FeedbackUiState {
    fn default() -> Self {
        Self {
            open: false,
            category: crate::feedback::FeedbackCategory::Bug,
            message: String::new(),
            sessions: Vec::new(),
            selected_log: None,
            sending: false,
            error: None,
            sent_toast: None,
        }
    }
}

/// Automation status for display in GUI.
#[derive(Clone, Debug)]
pub enum AutomationStatus {
    /// Not running, ready to start
    Idle,
    /// Automation is running
    Running {
        current: u32,
        total: u32,
        state_description: String,
        start_time: Instant,
    },
    /// Automation completed successfully (all requested runs finished)
    Completed {
        completed: u32,
        total: u32,
        session_path: PathBuf,
    },
    /// Automation was aborted by the user before finishing all runs
    Aborted {
        completed: u32,
        total: u32,
        session_path: Option<PathBuf>,
    },
    /// Automation stopped early due to a timeout or error
    Error {
        completed: u32,
        total: u32,
        message: String,
        session_path: Option<PathBuf>,
    },
}

impl Default for AutomationStatus {
    fn default() -> Self {
        Self::Idle
    }
}

impl AutomationStatus {
    /// Get display text for current status.
    pub fn status_text(&self) -> String {
        match self {
            Self::Idle => "待機中".to_string(),
            Self::Running { current, total, state_description, .. } => {
                format!("実行中 ({}/{}) - {}", current, total, state_description)
            }
            Self::Completed { completed, total, session_path } => {
                // Extract folder name from path for display
                let folder_name = session_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("output");
                format!("完了 ({}/{}回) → {}", completed, total, folder_name)
            }
            Self::Aborted { completed, total, .. } => {
                format!("中断 ({}/{}回 完了)", completed, total)
            }
            Self::Error { completed, total, message, .. } => {
                format!("エラー ({}/{}回 完了): {}", completed, total, message)
            }
        }
    }

    /// Get progress as percentage (0.0 to 1.0).
    ///
    /// For terminal states the bar reflects how many of the requested runs
    /// actually completed, so a timeout/abort shows real progress, not 100%.
    pub fn progress(&self) -> f32 {
        match self {
            Self::Running { current, total, .. } if *total > 0 => {
                *current as f32 / *total as f32
            }
            Self::Completed { completed, total, .. }
            | Self::Aborted { completed, total, .. }
            | Self::Error { completed, total, .. }
                if *total > 0 =>
            {
                (*completed as f32 / *total as f32).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    /// Get elapsed time string if running.
    pub fn elapsed_text(&self) -> Option<String> {
        match self {
            Self::Running { start_time, .. } => {
                let elapsed = start_time.elapsed();
                let secs = elapsed.as_secs();
                let mins = secs / 60;
                let secs = secs % 60;
                Some(format!("{:02}:{:02}", mins, secs))
            }
            _ => None,
        }
    }

    /// Check if automation is currently running.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// The state after 追加実行 on `session_path` was refused. Nothing ran, so it
    /// shows the session's own counts: a finished one can be extended again, an
    /// interrupted one can still be continued.
    pub fn extend_refused(session_path: PathBuf, message: String) -> Self {
        let completed = count_captured(&session_path);
        let total = read_meta(&session_path).map_or(completed, |m| m.total.max(completed));
        Self::Error { completed, total, message, session_path: Some(session_path) }
    }

    /// If this terminal state can be resumed (interrupted with runs remaining and
    /// a known session folder), returns (completed, total, session_path).
    pub fn resumable(&self) -> Option<(u32, u32, std::path::PathBuf)> {
        match self {
            Self::Aborted { completed, total, session_path: Some(p) }
            | Self::Error { completed, total, session_path: Some(p), .. }
                if *completed < *total =>
            {
                Some((*completed, *total, p.clone()))
            }
            _ => None,
        }
    }
}

/// GUI application state.
#[derive(Debug)]
pub struct GuiState {
    /// Number of iterations to run (user input).
    pub iterations: u32,
    /// Number of *additional* runs for the 追加実行 (extend) control, kept
    /// separate from `iterations` so the fresh-run count and the extend count do
    /// not overwrite each other.
    pub additional_iterations: u32,
    /// Current automation status.
    pub status: AutomationStatus,
    /// Path to the latest session folder (for "Open Folder" button).
    pub latest_session_path: Option<PathBuf>,
    /// Start time of current automation run.
    pub automation_start_time: Option<Instant>,
    /// Interrupted sessions discovered on disk (for the resume picker).
    pub resumable_sessions: Vec<ResumableSession>,
    /// Index of the currently selected resumable session in the picker.
    pub selected_resume: Option<usize>,
    /// (flagged, repaired) row counts for `latest_session_path`. Set when a run
    /// reaches a terminal state and re-computed after each review save, so the
    /// finished panel can prompt the user to check remaining attention rows.
    pub attention_counts: Option<(u32, u32)>,
    /// Whether the live score-distribution figure is shown in the running panel.
    /// The texture itself lives on `GuiApp` (a `TextureHandle` is not `Debug`);
    /// this is just the user's show/hide preference.
    pub show_live_chart: bool,
    /// Auto-update notice state for the header panel.
    pub update: UpdateUiState,
    /// Feedback-form window state (opened from the header).
    pub feedback: FeedbackUiState,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            iterations: 100,
            additional_iterations: 100,
            status: AutomationStatus::Idle,
            latest_session_path: None,
            automation_start_time: None,
            resumable_sessions: Vec::new(),
            selected_resume: None,
            attention_counts: None,
            show_live_chart: false,
            update: UpdateUiState::Idle,
            feedback: FeedbackUiState::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_extension_keeps_the_sessions_own_counts() {
        use crate::automation::session_meta::{write_meta, RunMeta};
        let dir = tempfile::tempdir().unwrap();
        let session = dir.path().to_path_buf();
        std::fs::create_dir(session.join("screenshots")).unwrap();
        for i in 0..3 {
            std::fs::write(session.join(format!("screenshots/{i}.png")), b"").unwrap();
        }
        let refused = || AutomationStatus::extend_refused(session.clone(), "refused".into());
        let counts = |s: AutomationStatus| match s {
            AutomationStatus::Error { completed, total, .. } => (completed, total),
            other => panic!("{other:?}"),
        };
        assert_eq!(counts(refused()), (3, 3), "no metadata: the captured runs");
        for (total, resumable) in [(10, true), (3, false)] {
            let meta = RunMeta {
                total,
                completed: 3,
                status: "aborted".into(),
                message: None,
                dismissed: false,
            };
            write_meta(&session, &meta);
            assert_eq!(refused().resumable().is_some(), resumable);
            assert_eq!(counts(refused()), (3, total));
        }
    }

    /// The review window must open showing only the rows that need a human
    /// decision: `flagged` on, everything else (incl. auto-`repaired`) off.
    #[test]
    fn review_default_filter_is_flagged_only() {
        let s = ReviewState::with_default_filters(PathBuf::from("x"), Vec::new(), Vec::new());
        assert!(s.show_flagged);
        assert!(!s.show_repaired);
        assert!(!s.show_ok);
        assert!(!s.show_manual);
        assert!(!s.show_verified);
        assert!(!s.show_all);
        assert!(s.open);
    }
}
