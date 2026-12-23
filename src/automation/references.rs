//! The three button reference images a run needs to recognise the game's pages.
//!
//! They are loaded together before a run starts. If any is missing, the run is
//! refused: without them the automation cannot tell the pages apart and would
//! click blindly. The usual causes are starting the exe from inside the release
//! ZIP, where Windows extracts only the exe to a temporary folder, and moving
//! only the exe out of its folder.

use std::path::{Path, PathBuf};

use crate::automation::config::AutomationConfig;
use crate::automation::detection::{load_reference_histogram, ReferenceImage};

/// The loaded Start (開始する), Skip and End (終了) button references.
pub struct ButtonReferences {
    pub start: ReferenceImage,
    pub skip: ReferenceImage,
    pub end: ReferenceImage,
}

impl ButtonReferences {
    /// Loads all three images from the config's paths, relative to `base_dir`
    /// (the exe's folder). The error lists every image that failed.
    pub fn load(base_dir: &Path, config: &AutomationConfig) -> Result<Self, ReferencesUnavailable> {
        let load = |relative: &str| {
            load_reference_histogram(&base_dir.join(relative))
                .map_err(|e| (PathBuf::from(relative), e.to_string()))
        };
        match (
            load(&config.start_button_reference),
            load(&config.skip_button_reference),
            load(&config.end_button_reference),
        ) {
            (Ok(start), Ok(skip), Ok(end)) => Ok(Self { start, skip, end }),
            (start, skip, end) => Err(ReferencesUnavailable {
                failed: [start.err(), skip.err(), end.err()].into_iter().flatten().collect(),
            }),
        }
    }
}

/// One or more reference images could not be loaded. `Display` is the Japanese
/// message shown to the user; `log_detail` is the English text for the log.
#[derive(Debug)]
pub struct ReferencesUnavailable {
    /// Path relative to the exe's folder, and why it did not load.
    failed: Vec<(PathBuf, String)>,
}

impl ReferencesUnavailable {
    /// Names each failed file (relative path only) and its cause.
    pub fn log_detail(&self) -> String {
        let files: Vec<String> = self
            .failed
            .iter()
            .map(|(path, cause)| format!("{} ({})", path.display(), cause))
            .collect();
        format!("button reference images could not be loaded: {}", files.join("; "))
    }
}

impl std::fmt::Display for ReferencesUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<String> = self
            .failed
            .iter()
            .map(|(path, _)| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into())
            .collect();
        write!(
            f,
            "ボタン判定用の画像を読み込めないため、開始できません（{}）。exeと同じ場所に「resources」フォルダが必要です。ZIPをすべて展開し、exeだけを移動せずに起動してください",
            names.join("、")
        )
    }
}

impl std::error::Error for ReferencesUnavailable {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder holding copies of the shipped reference images.
    fn shipped_folder() -> (tempfile::TempDir, AutomationConfig) {
        let config = AutomationConfig::default();
        let dir = tempfile::tempdir().unwrap();
        for relative in [
            &config.start_button_reference,
            &config.skip_button_reference,
            &config.end_button_reference,
        ] {
            let to = dir.path().join(relative);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative), to).unwrap();
        }
        (dir, config)
    }

    #[test]
    fn shipped_images_load() {
        let (dir, config) = shipped_folder();
        assert!(ButtonReferences::load(dir.path(), &config).is_ok());
    }

    #[test]
    fn exe_alone_in_a_folder_is_refused_with_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        let err = ButtonReferences::load(dir.path(), &AutomationConfig::default())
            .err()
            .expect("no images: must be refused");
        assert_eq!(
            err.to_string(),
            "ボタン判定用の画像を読み込めないため、開始できません（start_button_ref.png、skip_button_ref.png、end_button_ref.png）。exeと同じ場所に「resources」フォルダが必要です。ZIPをすべて展開し、exeだけを移動せずに起動してください"
        );
    }

    #[test]
    fn each_single_missing_image_is_refused_and_named() {
        for name in ["start_button_ref.png", "skip_button_ref.png", "end_button_ref.png"] {
            let (dir, config) = shipped_folder();
            std::fs::remove_file(dir.path().join("resources/template/rehearsal").join(name)).unwrap();
            let err = ButtonReferences::load(dir.path(), &config).err().expect(name);
            assert_eq!(err.failed.len(), 1);
            assert!(err.to_string().contains(name));
        }
    }

    #[test]
    fn an_unreadable_image_is_refused_without_leaking_the_folder() {
        let (dir, config) = shipped_folder();
        std::fs::write(dir.path().join(&config.skip_button_reference), b"not a png").unwrap();
        let err = ButtonReferences::load(dir.path(), &config).err().expect("must be refused");
        assert!(err.log_detail().contains("skip_button_ref.png"));
        let folder = dir.path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(!err.log_detail().contains(&folder), "{}", err.log_detail());
    }
}
