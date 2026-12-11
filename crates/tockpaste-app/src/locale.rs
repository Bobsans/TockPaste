use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;
use tockpaste_core::{MigrationError, RecordError, SkipReason, StorageError};

pub const DEFAULT_LANGUAGE: &str = "ru";
const FALLBACK_LANGUAGE: &str = "en";
const MAX_CATALOG_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
struct Catalog {
    name: String,
    messages: BTreeMap<String, String>,
}

type Catalogs = BTreeMap<String, Catalog>;

fn load_catalogs(directory: Option<&Path>) -> Catalogs {
    let mut catalogs = Catalogs::from([
        (
            FALLBACK_LANGUAGE.into(),
            builtin(include_str!("../locales/en.json")),
        ),
        (
            DEFAULT_LANGUAGE.into(),
            builtin(include_str!("../locales/ru.json")),
        ),
    ]);
    if let Some(directory) = directory
        && let Ok(files) = fs::read_dir(directory)
    {
        for entry in files.flatten() {
            let path = entry.path();
            let Some(code) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if path.extension().and_then(|ext| ext.to_str()) != Some("json")
                || !valid_code(code)
                || catalogs.contains_key(code)
                || !entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                continue;
            }
            if let Some(catalog) = read_catalog(&path, &catalogs[FALLBACK_LANGUAGE]) {
                catalogs.insert(code.into(), catalog);
            }
        }
    }
    catalogs
}

fn valid_code(code: &str) -> bool {
    let mut parts = code.split('-');
    let first = parts.next().unwrap_or_default();
    (2..=8).contains(&first.len())
        && first.bytes().all(|byte| byte.is_ascii_lowercase())
        && parts.all(|part| {
            (1..=8).contains(&part.len())
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn builtin(source: &str) -> Catalog {
    serde_json::from_str(source).expect("valid built-in language catalog")
}

fn read_catalog(path: &Path, fallback: &Catalog) -> Option<Catalog> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_CATALOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CATALOG_BYTES {
        return None;
    }
    let mut catalog: Catalog = serde_json::from_slice(&bytes).ok()?;
    if catalog.name.trim().is_empty() {
        return None;
    }
    catalog.messages.retain(|key, text| {
        !text.trim().is_empty()
            && fallback
                .messages
                .get(key)
                .is_some_and(|base| same_placeholders(base, text))
    });
    Some(catalog)
}

fn same_placeholders(base: &str, text: &str) -> bool {
    fn names(mut text: &str) -> Option<Vec<&str>> {
        let mut names = Vec::new();
        while let Some((before, after)) = text.split_once('{') {
            let (name, rest) = after.split_once('}')?;
            if before.contains('}')
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                || name.is_empty()
            {
                return None;
            }
            names.push(name);
            text = rest;
        }
        if text.contains('}') {
            return None;
        }
        names.sort_unstable();
        Some(names)
    }
    names(base)
        .zip(names(text))
        .is_some_and(|(base, text)| base == text)
}

fn catalogs() -> &'static Catalogs {
    static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        let directory =
            crate::preferences::data_directory().map(|directory| directory.join("locales"));
        load_catalogs(directory.as_deref())
    })
}

#[derive(Clone, Copy)]
pub struct Locale {
    code: &'static str,
    catalog: &'static Catalog,
}

impl Locale {
    pub fn from_code(code: &str) -> Self {
        let catalogs = catalogs();
        let (code, catalog) = catalogs.get_key_value(code).unwrap_or_else(|| {
            catalogs
                .get_key_value(DEFAULT_LANGUAGE)
                .expect("default language exists")
        });
        Self { code, catalog }
    }

    pub fn available() -> impl Iterator<Item = Self> {
        catalogs()
            .iter()
            .map(|(code, catalog)| Self { code, catalog })
    }

    pub fn code(self) -> &'static str {
        self.code
    }

    pub fn name(self) -> &'static str {
        &self.catalog.name
    }

    pub fn text(self, key: &'static str) -> &'static str {
        self.catalog
            .messages
            .get(key)
            .or_else(|| catalogs()[FALLBACK_LANGUAGE].messages.get(key))
            .map_or(key, String::as_str)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    key: &'static str,
    arguments: Vec<(&'static str, String)>,
    detail: Option<Box<Message>>,
}

impl Message {
    pub const fn new(key: &'static str) -> Self {
        Self {
            key,
            arguments: Vec::new(),
            detail: None,
        }
    }

    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.arguments.push((name, value.to_string()));
        self
    }

    pub fn with_detail(mut self, detail: Message) -> Self {
        self.detail = Some(Box::new(detail));
        self
    }

    pub fn render(&self, locale: Locale) -> Cow<'static, str> {
        let mut remaining = locale.text(self.key);
        if self.arguments.is_empty() && self.detail.is_none() {
            return Cow::Borrowed(remaining);
        }
        let mut output = String::new();
        while let Some((before, placeholder)) = remaining.split_once('{') {
            let Some((name, after)) = placeholder.split_once('}') else {
                break;
            };
            output.push_str(before);
            if let Some((_, value)) = self.arguments.iter().find(|(param, _)| *param == name) {
                output.push_str(value);
            } else if name == "detail"
                && let Some(detail) = &self.detail
            {
                output.push_str(&detail.render(locale));
            } else {
                output.push('{');
                output.push_str(name);
                output.push('}');
            }
            remaining = after;
        }
        output.push_str(remaining);
        Cow::Owned(output)
    }
}

impl From<StorageError> for Message {
    fn from(error: StorageError) -> Self {
        Self::new(match error {
            StorageError::Io(error) => return Self::new("storage_io").with("detail", error),
            StorageError::Format => "storage_format",
            StorageError::Authentication => "storage_authentication",
            StorageError::Password => "storage_password",
            StorageError::Encryption => "storage_encryption",
            StorageError::Changed => "storage_changed",
            StorageError::Exists => "storage_exists",
            StorageError::TooLarge => "storage_too_large",
            StorageError::InvalidRecord(error) => return error.into(),
        })
    }
}

impl From<RecordError> for Message {
    fn from(error: RecordError) -> Self {
        Self::new(match error {
            RecordError::Names => "record_names_error",
            RecordError::Secret => "record_secret_error",
            RecordError::Parameters => "record_parameters_error",
            RecordError::Uri => "record_uri_error",
            RecordError::Clock => "record_clock_error",
        })
    }
}

impl From<MigrationError> for Message {
    fn from(error: MigrationError) -> Self {
        match error {
            MigrationError::Invalid => Self::new("migration_invalid"),
            MigrationError::Version(version) => {
                Self::new("migration_version").with("version", version)
            }
        }
    }
}

impl From<SkipReason> for Message {
    fn from(reason: SkipReason) -> Self {
        Self::new(match reason {
            SkipReason::Hotp => "migration_hotp",
            SkipReason::Type => "migration_type",
            SkipReason::Algorithm => "migration_algorithm",
            SkipReason::Digits => "migration_digits",
            SkipReason::Secret => "migration_secret",
            SkipReason::Names => "migration_names",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::{Appearance, Preferences};

    #[test]
    fn built_in_catalogs_have_matching_keys_and_placeholders() {
        let catalogs = load_catalogs(None);
        let english = &catalogs["en"].messages;
        let russian = &catalogs["ru"].messages;
        assert_eq!(
            english.keys().collect::<Vec<_>>(),
            russian.keys().collect::<Vec<_>>()
        );
        for (key, base) in english {
            let translated = &russian[key];
            assert!(
                !base.trim().is_empty() && !translated.trim().is_empty(),
                "{key}"
            );
            assert!(same_placeholders(base, translated), "{key}");
        }
    }

    #[test]
    fn loads_partial_catalogs_and_skips_invalid_translations() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(
            directory.path().join("de.json"),
            r#"{"name":"Deutsch","messages":{"settings":"Einstellungen","record_count":"Einträge: {total}"}}"#,
        ).unwrap();
        fs::write(directory.path().join("fr.json"), "invalid json").unwrap();
        fs::write(
            directory.path().join("ru.json"),
            r#"{"name":"Override","messages":{}}"#,
        )
        .unwrap();
        let catalogs = load_catalogs(Some(directory.path()));
        assert_eq!(catalogs["de"].name, "Deutsch");
        assert_eq!(catalogs["de"].messages["settings"], "Einstellungen");
        assert!(!catalogs["de"].messages.contains_key("record_count"));
        assert!(
            catalogs[FALLBACK_LANGUAGE]
                .messages
                .contains_key("record_count")
        );
        assert_eq!(catalogs["ru"].name, "Русский");
        assert!(!catalogs.contains_key("fr"));
    }

    #[test]
    fn existing_preferences_keep_the_default_and_a_saved_choice_renders_messages() {
        let mut preferences: Preferences =
            serde_json::from_str(r#"{"appearance":"Light","hotkey":"Ctrl+Shift+O"}"#).unwrap();
        assert_eq!(preferences.language, DEFAULT_LANGUAGE);
        assert!(preferences.appearance == Appearance::Light);
        assert_eq!(preferences.hotkey, "Ctrl+Shift+O");

        let message = Message::new("qr_image_error")
            .with("index", 2)
            .with_detail(MigrationError::Version(3).into());
        assert_eq!(
            message.render(Locale::from_code(&preferences.language)),
            "Изображение 2. Версия экспорта Google Authenticator 3 не поддерживается",
        );
        preferences.language = "en".into();
        let saved = serde_json::to_string(&preferences).unwrap();
        let loaded: Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            message.render(Locale::from_code(&loaded.language)),
            "Image 2. Google Authenticator export version 3 is unsupported",
        );
        assert_eq!(Locale::from_code("missing").code(), DEFAULT_LANGUAGE);
    }
}
