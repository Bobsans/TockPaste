use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::PathBuf;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::locale::{AUTO_LANGUAGE, Locale};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordOrder {
    #[default]
    Manual,
    Alphabetical,
}

impl RecordOrder {
    pub fn label(self, locale: Locale) -> &'static str {
        locale.text(match self {
            Self::Manual => "order_manual",
            Self::Alphabetical => "order_alphabetical",
        })
    }
}

impl Appearance {
    pub fn label(self, locale: Locale) -> &'static str {
        locale.text(match self {
            Self::System => "theme_system",
            Self::Light => "theme_light",
            Self::Dark => "theme_dark",
        })
    }

    pub fn apply(self, ctx: &egui::Context) {
        ctx.set_theme(match self {
            Self::System => egui::ThemePreference::System,
            Self::Light => egui::ThemePreference::Light,
            Self::Dark => egui::ThemePreference::Dark,
        });
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: String,
    pub appearance: Appearance,
    pub record_order: RecordOrder,
    pub hotkey: String,
    pub last_file: Option<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: AUTO_LANGUAGE.into(),
            appearance: Appearance::System,
            record_order: RecordOrder::Manual,
            hotkey: "Ctrl+Alt+O".into(),
            last_file: None,
        }
    }
}

#[cfg(not(windows))]
pub fn data_directory() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().join("TockPaste"))
}

#[cfg(windows)]
pub fn data_directory() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;
    use std::slice;

    use windows_sys::Win32::Globalization::lstrlenW;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

    let mut path = null_mut();
    // The shell allocates the path with the COM allocator, including on failure.
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut path);
        let directory = if result >= 0 && !path.is_null() {
            let path = slice::from_raw_parts(path, lstrlenW(path) as usize);
            Some(PathBuf::from(OsString::from_wide(path)).join("TockPaste"))
        } else {
            None
        };
        CoTaskMemFree(path.cast());
        directory
    }
}

impl Preferences {
    pub fn load() -> Self {
        let Some(directory) = data_directory() else {
            return Self::default();
        };
        let Ok(file) = File::open(directory.join("preferences.json")) else {
            return Self::default();
        };
        let mut contents = Vec::new();
        if file.take(32 * 1024).read_to_end(&mut contents).is_err() {
            return Self::default();
        }
        serde_json::from_slice(&contents).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let directory =
            data_directory().ok_or_else(|| io::Error::other("No application data directory"))?;
        fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer(&mut file, self)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(directory.join("preferences.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }
}
