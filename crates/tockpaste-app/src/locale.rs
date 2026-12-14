use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;
use tockpaste_core::{MigrationError, RecordError, SkipReason, StorageError};

mod system;

pub const AUTO_LANGUAGE: &str = "auto";
const LEGACY_LANGUAGE: &str = "ru";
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
            LEGACY_LANGUAGE.into(),
            builtin(include_str!("../locales/ru.json")),
        ),
        ("be".into(), builtin(include_str!("../locales/be.json"))),
        ("de".into(), builtin(include_str!("../locales/de.json"))),
        ("es".into(), builtin(include_str!("../locales/es.json"))),
        ("fr".into(), builtin(include_str!("../locales/fr.json"))),
        ("it".into(), builtin(include_str!("../locales/it.json"))),
        ("ja".into(), builtin(include_str!("../locales/ja.json"))),
        ("kk".into(), builtin(include_str!("../locales/kk.json"))),
        ("ko".into(), builtin(include_str!("../locales/ko.json"))),
        ("pl".into(), builtin(include_str!("../locales/pl.json"))),
        (
            "pt-br".into(),
            builtin(include_str!("../locales/pt-br.json")),
        ),
        ("tr".into(), builtin(include_str!("../locales/tr.json"))),
        ("uk".into(), builtin(include_str!("../locales/uk.json"))),
        (
            "zh-cn".into(),
            builtin(include_str!("../locales/zh-cn.json")),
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
                || code == AUTO_LANGUAGE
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

fn match_system_language(
    catalogs: &Catalogs,
    preferences: impl IntoIterator<Item = impl AsRef<str>>,
) -> &str {
    for preference in preferences {
        let tag = preference
            .as_ref()
            .trim()
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .replace('_', "-");
        let mut candidate = tag.as_str();
        loop {
            if let Some((code, _)) = catalogs.get_key_value(candidate) {
                return code;
            }
            // Match simplified Chinese without claiming traditional Chinese locales.
            if matches!(candidate, "zh-hans" | "zh-sg") || tag == "zh" {
                return "zh-cn";
            }
            if tag == "pt" || candidate == "pt-latn-br" {
                return "pt-br";
            }
            let Some((parent, _)) = candidate.rsplit_once('-') else {
                break;
            };
            candidate = parent;
        }
    }
    FALLBACK_LANGUAGE
}

#[derive(Clone, Copy)]
pub struct Locale {
    code: &'static str,
    catalog: &'static Catalog,
}

impl Locale {
    pub fn from_code(code: &str) -> Self {
        let catalogs = catalogs();
        let code = if code == AUTO_LANGUAGE {
            match_system_language(catalogs, system::preferred_languages())
        } else {
            code
        };
        let (code, catalog) = catalogs.get_key_value(code).unwrap_or_else(|| {
            catalogs
                .get_key_value(LEGACY_LANGUAGE)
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

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.arguments.push((name, value.into()));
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
            StorageError::Io(error) => {
                return Self::new("storage_io").with("detail", error.to_string());
            }
            StorageError::Format => "storage_format",
            StorageError::Authentication => "storage_authentication",
            StorageError::Password => "storage_password",
            StorageError::Encryption => "storage_encryption",
            StorageError::Changed => "storage_changed",
            StorageError::SyncUnconfirmed => "storage_sync_unconfirmed",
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
                Self::new("migration_version").with("version", version.to_string())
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
        assert_eq!(
            catalogs.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "be", "de", "en", "es", "fr", "it", "ja", "kk", "ko", "pl", "pt-br", "ru", "tr",
                "uk", "zh-cn"
            ]
        );
        for (code, catalog) in &catalogs {
            assert!(english.keys().eq(catalog.messages.keys()), "{code}");
            for (key, base) in english {
                let translated = &catalog.messages[key];
                assert!(!translated.trim().is_empty(), "{code}: {key}");
                assert!(same_placeholders(base, translated), "{code}: {key}");
            }
        }
    }

    #[test]
    fn bundled_fonts_cover_every_builtin_translation() {
        let catalogs = load_catalogs(None);
        let ctx = eframe::egui::Context::default();
        ctx.set_fonts(crate::views::icons::bundled_fonts("en"));
        let _ = ctx.run_ui(Default::default(), |root_ui| {
            let ctx = &root_ui.ctx().clone();
            ctx.fonts_mut(|fonts| {
                let font = eframe::egui::FontId::default();
                for (code, catalog) in &catalogs {
                    for text in std::iter::once(&catalog.name).chain(catalog.messages.values()) {
                        assert!(fonts.has_glyphs(&font, text), "{code}: {text}");
                    }
                }
            });
        });
    }

    #[test]
    fn auto_uses_preference_order_regional_matches_and_english_fallback() {
        let mut catalogs = load_catalogs(None);
        catalogs.insert("de-ch".into(), builtin(include_str!("../locales/de.json")));
        assert_eq!(
            match_system_language(&catalogs, ["DE-ch", "pl-PL"]),
            "de-ch"
        );
        assert_eq!(match_system_language(&catalogs, ["de-AT", "pl-PL"]), "de");
        assert_eq!(
            match_system_language(&catalogs, ["nl-NL", "pl_PL.UTF-8"]),
            "pl"
        );
        assert_eq!(
            match_system_language(&catalogs, ["kk-Cyrl-KZ", "ru-RU"]),
            "kk"
        );
        for (tag, code) in [
            ("be_BY.UTF-8", "be"),
            ("es-MX", "es"),
            ("fr-FR", "fr"),
            ("it-IT", "it"),
            ("ja-JP", "ja"),
            ("ko-KR", "ko"),
            ("pt_BR.UTF-8", "pt-br"),
            ("pt-Latn-BR", "pt-br"),
            ("pt", "pt-br"),
            ("tr-TR", "tr"),
            ("uk-UA", "uk"),
            ("zh_CN.UTF-8", "zh-cn"),
            ("zh-Hans-SG", "zh-cn"),
            ("zh-SG", "zh-cn"),
            ("zh", "zh-cn"),
        ] {
            assert_eq!(match_system_language(&catalogs, [tag, "ru"]), code, "{tag}");
        }
        assert_eq!(match_system_language(&catalogs, ["zh-Hant-TW", "fr"]), "fr");
        assert_eq!(match_system_language(&catalogs, ["zh-TW", "nl"]), "en");
        assert_eq!(
            match_system_language(&catalogs, std::iter::empty::<&str>()),
            "en"
        );
    }

    #[test]
    fn loads_partial_catalogs_and_skips_invalid_translations() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(
            directory.path().join("fr-ca.json"),
            r#"{"name":"Français","messages":{"settings":"Paramètres","record_count":"Entrées : {total}"}}"#,
        ).unwrap();
        fs::write(directory.path().join("nl.json"), "invalid json").unwrap();
        fs::write(
            directory.path().join("auto.json"),
            r#"{"name":"Override","messages":{}}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join("ru.json"),
            r#"{"name":"Override","messages":{}}"#,
        )
        .unwrap();
        let catalogs = load_catalogs(Some(directory.path()));
        assert_eq!(catalogs["fr-ca"].name, "Français");
        assert_eq!(catalogs["fr-ca"].messages["settings"], "Paramètres");
        assert!(!catalogs["fr-ca"].messages.contains_key("record_count"));
        assert!(
            catalogs[FALLBACK_LANGUAGE]
                .messages
                .contains_key("record_count")
        );
        assert_eq!(catalogs["ru"].name, "Русский");
        assert!(!catalogs.contains_key("nl"));
        assert!(!catalogs.contains_key(AUTO_LANGUAGE));
    }

    #[test]
    fn existing_preferences_keep_the_default_and_a_saved_choice_renders_messages() {
        let mut preferences: Preferences =
            serde_json::from_str(r#"{"appearance":"Light","hotkey":"Ctrl+Shift+O"}"#).unwrap();
        assert_eq!(preferences.language, AUTO_LANGUAGE);
        assert!(preferences.appearance == Appearance::Light);
        assert_eq!(preferences.hotkey, "Ctrl+Shift+O");

        let message = Message::new("qr_image_error")
            .with("index", 2.to_string())
            .with_detail(MigrationError::Version(3).into());
        preferences.language = "ru".into();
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
        assert_eq!(Locale::from_code("missing").code(), LEGACY_LANGUAGE);
    }
}
