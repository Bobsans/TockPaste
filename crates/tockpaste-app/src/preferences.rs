use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::PathBuf;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::locale::{AUTO_LANGUAGE, Locale};
use crate::palette::Palette;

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
    pub palette: Palette,
    pub transparency: u8,
    pub record_order: RecordOrder,
    pub hotkey: String,
    pub show_tray_icon: bool,
    pub last_file: Option<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: AUTO_LANGUAGE.into(),
            appearance: Appearance::System,
            palette: Palette::default(),
            transparency: 20,
            record_order: RecordOrder::Manual,
            hotkey: "Ctrl+Alt+Y".into(),
            show_tray_icon: true,
            last_file: None,
        }
    }
}

#[test]
fn new_profiles_use_y_and_saved_bindings_survive_upgrades() {
    let fresh: Preferences = serde_json::from_str("{}").unwrap();
    assert_eq!(fresh.hotkey, "Ctrl+Alt+Y");
    let saved: Preferences = serde_json::from_str(r#"{"hotkey":"Ctrl+Alt+O"}"#).unwrap();
    assert_eq!(saved.hotkey, "Ctrl+Alt+O");
}

#[test]
fn legacy_preferences_use_sand_and_palette_round_trips_independently() {
    let mut prefs: Preferences =
        serde_json::from_str(r#"{"appearance":"Dark","transparency":31}"#).unwrap();
    assert_eq!(prefs.palette, Palette::Sand);
    for palette in Palette::ALL {
        prefs.palette = palette;
        let saved = serde_json::to_string(&prefs).unwrap();
        let restored: Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.palette, palette);
        assert!(restored.appearance == Appearance::Dark);
        assert_eq!(restored.transparency, 31);
    }
}

#[test]
fn tray_icon_is_visible_by_default_and_can_stay_hidden() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(prefs.show_tray_icon);
    prefs.show_tray_icon = false;
    let saved = serde_json::to_string(&prefs).unwrap();
    let restored: Preferences = serde_json::from_str(&saved).unwrap();
    assert!(!restored.show_tray_icon);
}

#[test]
fn transparency_defaults_to_twenty_without_replacing_saved_values() {
    let legacy: Preferences = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.transparency, 20);
    for transparency in [0, 20, 44, 46] {
        let prefs = Preferences {
            transparency,
            ..Default::default()
        };
        let saved = serde_json::to_string(&prefs).unwrap();
        let restored: Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.transparency, transparency);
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
