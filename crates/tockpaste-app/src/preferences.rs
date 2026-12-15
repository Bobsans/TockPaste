use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::locale::{AUTO_LANGUAGE, Locale, Message};
use crate::palette::Palette;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeDisplay {
    #[default]
    Hidden,
    OnDemand,
    Always,
}

impl CodeDisplay {
    pub fn for_access(self, access: tockpaste_core::AccessMode) -> Self {
        if access == tockpaste_core::AccessMode::EveryRequest && self == Self::Always {
            Self::OnDemand
        } else {
            self
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        locale.text(match self {
            Self::Hidden => "code_hidden",
            Self::OnDemand => "code_on_demand",
            Self::Always => "code_always",
        })
    }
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

const MAX_PREFERENCES_BYTES: usize = 32 * 1024;

#[derive(Default)]
pub(crate) enum Profile {
    #[default]
    Missing,
    Loaded(Vec<u8>),
    Recovered(Vec<u8>),
    Unreadable,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: String,
    pub appearance: Appearance,
    pub palette: Palette,
    pub transparency: u8,
    pub record_order: RecordOrder,
    pub code_display: CodeDisplay,
    pub hotkey: String,
    pub show_tray_icon: bool,
    pub check_for_updates: bool,
    pub last_file: Option<PathBuf>,
    #[serde(flatten)]
    pub(crate) extra: serde_json::Map<String, serde_json::Value>,
    #[serde(skip)]
    pub(crate) profile: Profile,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: AUTO_LANGUAGE.into(),
            appearance: Appearance::System,
            palette: Palette::default(),
            transparency: 20,
            record_order: RecordOrder::Manual,
            code_display: CodeDisplay::default(),
            hotkey: "Ctrl+Alt+Y".into(),
            show_tray_icon: true,
            check_for_updates: true,
            last_file: None,
            extra: Default::default(),
            profile: Profile::Missing,
        }
    }
}

#[test]
fn legacy_profiles_hide_codes_and_display_modes_round_trip() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(prefs.code_display == CodeDisplay::Hidden);
    for mode in [
        CodeDisplay::OnDemand,
        CodeDisplay::Always,
        CodeDisplay::Hidden,
    ] {
        prefs.code_display = mode;
        let saved = serde_json::to_string(&prefs).unwrap();
        assert!(
            serde_json::from_str::<Preferences>(&saved)
                .unwrap()
                .code_display
                == mode
        );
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
fn automatic_checks_default_on_and_can_be_disabled() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(prefs.check_for_updates);
    prefs.check_for_updates = false;
    let saved = serde_json::to_string(&prefs).unwrap();
    assert!(
        !serde_json::from_str::<Preferences>(&saved)
            .unwrap()
            .check_for_updates
    );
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

fn read_profile(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other("Expected a regular preferences file"));
        }
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PREFERENCES_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PREFERENCES_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Preferences exceed size limit",
        ));
    }
    Ok(Some(bytes))
}

impl Preferences {
    pub fn load() -> Self {
        match data_directory() {
            Some(directory) => Self::load_from(&directory),
            None => Self {
                profile: Profile::Unreadable,
                ..Self::default()
            },
        }
    }

    fn load_from(directory: &Path) -> Self {
        let bytes = match read_profile(&directory.join("preferences.json")) {
            Ok(None) => return Self::default(),
            Ok(Some(bytes)) => bytes,
            Err(_) => {
                return Self {
                    profile: Profile::Unreadable,
                    ..Self::default()
                };
            }
        };
        if let Ok(mut prefs) = serde_json::from_slice::<Self>(&bytes) {
            prefs.profile = Profile::Loaded(bytes);
            return prefs;
        }
        // Salvage independent fields using the same schema and defaults as a normal load.
        let mut values =
            serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
                .unwrap_or_default();
        values.retain(|name, value| {
            serde_json::from_value::<Self>(serde_json::json!({(name): value})).is_ok()
        });
        let mut prefs = serde_json::from_value::<Self>(values.into()).unwrap_or_default();
        prefs.profile = Profile::Recovered(bytes);
        prefs
    }

    pub fn warning(&self) -> Option<Message> {
        match self.profile {
            Profile::Recovered(_) => Some(Message::new("preferences_recovered")),
            Profile::Unreadable => Some(Message::new("preferences_unreadable")),
            _ => None,
        }
    }

    pub fn save(&mut self) -> io::Result<bool> {
        let directory =
            data_directory().ok_or_else(|| io::Error::other("No application data directory"))?;
        self.save_to(&directory)
    }

    // Returns true only when this save preserved a damaged profile in a separate file.
    fn save_to(&mut self, directory: &Path) -> io::Result<bool> {
        let expected = match &self.profile {
            Profile::Missing => None,
            Profile::Loaded(bytes) | Profile::Recovered(bytes) => Some(bytes.as_slice()),
            Profile::Unreadable => {
                return Err(io::Error::other("Cannot replace unread preferences"));
            }
        };
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_PREFERENCES_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Preferences exceed size limit",
            ));
        }
        let path = directory.join("preferences.json");
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.as_file().sync_all()?;
        if read_profile(&path)?.as_deref() != expected {
            return Err(io::Error::other("Preferences changed on disk"));
        }
        let recovered = matches!(self.profile, Profile::Recovered(_));
        if let Profile::Recovered(original) = &self.profile {
            let mut backup = tempfile::Builder::new()
                .prefix("preferences-recovery-")
                .suffix(".json")
                .tempfile_in(directory)?;
            backup.write_all(original)?;
            backup.as_file().sync_all()?;
            backup.keep().map_err(|error| error.error)?;
            if read_profile(&path)?.as_deref() != expected {
                return Err(io::Error::other("Preferences changed during recovery"));
            }
        }
        if expected.is_some() {
            file.persist(path).map_err(|error| error.error)?;
        } else {
            file.persist_noclobber(path).map_err(|error| error.error)?;
        }
        self.profile = Profile::Loaded(bytes);
        Ok(recovered)
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    fn backups(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("preferences-recovery-")
            })
            .collect()
    }

    #[test]
    fn valid_fields_survive_an_unknown_enum_and_the_original_is_saved_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let original = br#"{"appearance":"Future","last_file":"test.tockpaste","language":"en","show_tray_icon":false,"future":{"option":7}}"#;
        fs::write(&path, original).unwrap();
        let mut prefs = Preferences::load_from(dir.path());
        assert_eq!(prefs.warning(), Some(Message::new("preferences_recovered")));
        assert_eq!(
            prefs.last_file.as_deref(),
            Some(Path::new("test.tockpaste"))
        );
        assert!(prefs.appearance == Appearance::System);
        assert!(!prefs.show_tray_icon);
        assert_eq!(prefs.language, "en");
        assert!(backups(dir.path()).is_empty());
        assert_eq!(fs::read(&path).unwrap(), original);
        prefs.appearance = Appearance::Dark;
        assert!(prefs.save_to(dir.path()).unwrap());
        assert!(prefs.warning().is_none());
        assert!(!prefs.save_to(dir.path()).unwrap());
        let copies = backups(dir.path());
        assert_eq!(copies.len(), 1);
        assert_eq!(fs::read(&copies[0]).unwrap(), original);
        let restored = Preferences::load_from(dir.path());
        assert!(restored.appearance == Appearance::Dark);
        assert_eq!(restored.extra["future"]["option"], 7);
        assert_eq!(restored.last_file, prefs.last_file);
        assert!(restored.warning().is_none());
    }

    #[test]
    fn malformed_json_is_backed_up_before_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        fs::write(&path, b"{truncated").unwrap();
        let mut prefs = Preferences::load_from(dir.path());
        assert!(prefs.warning().is_some());
        assert!(prefs.save_to(dir.path()).unwrap());
        assert_eq!(fs::read(&backups(dir.path())[0]).unwrap(), b"{truncated");
        assert!(Preferences::load_from(dir.path()).warning().is_none());
    }

    #[test]
    fn read_failure_and_later_disk_changes_cannot_be_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let mut fresh = Preferences::load_from(dir.path());
        assert!(fresh.warning().is_none());
        fs::create_dir(&path).unwrap();
        let mut failed = Preferences::load_from(dir.path());
        assert_eq!(
            failed.warning(),
            Some(Message::new("preferences_unreadable"))
        );
        fs::remove_dir(&path).unwrap();
        let valid = br#"{"language":"de"}"#;
        fs::write(&path, valid).unwrap();
        assert!(failed.save_to(dir.path()).is_err());
        assert!(fresh.save_to(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), valid);
        let mut restored = Preferences::load_from(dir.path());
        assert_eq!(restored.language, "de");
        fs::write(&path, b"{}").unwrap();
        assert!(restored.save_to(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{}");
        assert!(backups(dir.path()).is_empty());
    }

    #[test]
    fn read_and_write_use_the_same_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let mut prefs = Preferences::load_from(dir.path());
        assert!(!prefs.save_to(dir.path()).unwrap());
        let saved = fs::read(&path).unwrap();
        prefs.hotkey = "a".repeat(MAX_PREFERENCES_BYTES);
        assert!(prefs.save_to(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        let mut bytes = b"{}".to_vec();
        bytes.resize(MAX_PREFERENCES_BYTES, b' ');
        fs::write(&path, &bytes).unwrap();
        assert!(Preferences::load_from(dir.path()).warning().is_none());
        bytes.push(b' ');
        fs::write(&path, &bytes).unwrap();
        let mut large = Preferences::load_from(dir.path());
        assert_eq!(
            large.warning(),
            Some(Message::new("preferences_unreadable"))
        );
        assert!(large.save_to(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
