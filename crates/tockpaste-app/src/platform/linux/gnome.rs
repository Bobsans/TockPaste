//! Custom shortcuts for GNOME, Cinnamon and Budgie without a portal binding.
//! Only an explicit shortcut setup action may change desktop settings.
use super::{Message, shortcut::Runner};

const LIST: &str = "custom-keybindings";
const CINNAMON: &str = "org.cinnamon.desktop.keybindings";

#[derive(Clone)]
pub(super) struct Settings {
    media: String,
    path: String,
    entry: String,
    pub restore: Option<String>,
}

impl Settings {
    fn for_desktop(desktops: &str) -> Option<Self> {
        let has = |name| {
            desktops
                .split(':')
                .any(|part| part.eq_ignore_ascii_case(name))
        };
        if has("X-Cinnamon") || has("Cinnamon") {
            let id = "custom-tockpaste";
            return Some(Self {
                media: CINNAMON.into(),
                path: id.into(),
                entry: cinnamon_entry(id),
                restore: None,
            });
        }
        let (namespace, id) = if has("budgie") {
            // labwc_bridge.py only tracks edits to IDs containing "custom".
            ("org.buddiesofbudgie", "custom-tockpaste")
        } else if has("gnome") {
            ("org.gnome", "tockpaste")
        } else {
            return None;
        };
        let media = format!("{namespace}.settings-daemon.plugins.media-keys");
        let path = format!("/{}/{LIST}/{id}/", media.replace('.', "/"));
        let entry = format!("{media}.custom-keybinding:{path}");
        Some(Self {
            media,
            path,
            entry,
            restore: None,
        })
    }

    pub fn detect() -> Option<Self> {
        Self::detect_with(&Runner::new(Default::default()))
    }

    pub fn detect_with(runner: &Runner) -> Option<Self> {
        let mut settings = Self::for_desktop(&std::env::var("XDG_CURRENT_DESKTOP").ok()?)?;
        if settings.media.starts_with("org.buddiesofbudgie.") {
            // Budgie 10.9 uses the GNOME settings daemon. Never fall back merely
            // because the current Budgie schema is read-only.
            let schemas = runner.run("gsettings", &["list-schemas"])?;
            if !schemas.lines().any(|name| name == settings.media) {
                settings = Self::for_desktop("GNOME")?;
            }
        }
        (runner
            .run(
                "gsettings",
                &["writable", &settings.media, settings.list_key()],
            )
            .as_deref()
            == Some("true")
            && runner
                .run("gsettings", &["writable", &settings.entry, "binding"])
                .as_deref()
                == Some("true"))
        .then_some(settings)
    }

    fn entry_value(&self, key: &str, runner: &Runner) -> Option<String> {
        let raw = runner.run("gsettings", &["get", &self.entry, key])?;
        if self.media == CINNAMON && key == "binding" {
            return Some(raw.strip_prefix("['")?.strip_suffix("']")?.to_owned());
        }
        Some(raw.strip_prefix('\'')?.strip_suffix('\'')?.to_owned())
    }

    fn list_key(&self) -> &'static str {
        if self.media == CINNAMON {
            "custom-list"
        } else {
            LIST
        }
    }

    fn entries<'a>(&self, list: &'a str) -> Option<Vec<&'a str>> {
        parse_list(list, self.media == CINNAMON)
    }
}

fn cinnamon_entry(id: &str) -> String {
    format!(
        "{CINNAMON}.custom-keybinding:/org/cinnamon/desktop/keybindings/custom-keybindings/{id}/"
    )
}

fn parse_list(value: &str, ids: bool) -> Option<Vec<&str>> {
    let value = value.strip_prefix("@as ").unwrap_or(value);
    let list = value.strip_prefix('[')?.strip_suffix(']')?;
    if list.trim().is_empty() {
        return Some(Vec::new());
    }
    // Never rewrite an existing list if a path cannot be round-tripped.
    list.split(',')
        .map(|item| {
            let path = item.trim().strip_prefix('\'')?.strip_suffix('\'')?;
            ((if ids {
                !path.is_empty() && !path.contains('/')
            } else {
                path.starts_with('/') && path.ends_with('/')
            }) && path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b)))
            .then_some(path)
        })
        .collect()
}

pub(super) fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.to_str()?;
    if path.contains(['\n', '\r', '\'', '\\']) {
        return None;
    }
    Some(format!(
        "\"{}\" --quick",
        path.replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
    ))
}

pub(super) fn accelerator(binding: &str) -> Option<String> {
    let mut keys = binding.split('+');
    let key = keys.next_back()?;
    let mut result = String::new();
    for modifier in keys {
        result.push_str(match modifier {
            "Ctrl" => "<Control>",
            "Shift" => "<Shift>",
            "Alt" => "<Alt>",
            "Super" => "<Super>",
            _ => return None,
        });
    }
    let symbol = xkeysym::Keysym::new(super::x11::keysym(key)?);
    result.push_str(symbol.name()?.strip_prefix("XK_")?);
    Some(result)
}

impl Settings {
    fn assigned(&self, binding: &str, runner: &Runner) -> bool {
        let Some(list) = runner.run("gsettings", &["get", &self.media, self.list_key()]) else {
            return false;
        };
        self.entries(&list)
            .is_some_and(|p| p.contains(&self.path.as_str()))
            && self.entry_value("name", runner).as_deref() == Some("TockPaste")
            && self
                .entry_value("binding", runner)
                .is_some_and(|key| Some(key) == accelerator(binding))
    }

    pub fn active(&self, binding: &str) -> bool {
        self.active_with(binding, &Runner::new(Default::default()))
    }

    pub fn active_with(&self, binding: &str, runner: &Runner) -> bool {
        self.assigned(binding, runner)
            && self
                .entry_value("command", runner)
                .is_some_and(|cmd| Some(cmd) == command())
    }

    // The compositor still consumes the old accelerator, so it cannot be
    // recorded again. Offer to repair our missing executable on explicit setup.
    pub fn missing_target(&self, binding: &str) -> bool {
        self.missing_target_with(binding, &Runner::new(Default::default()))
    }

    pub fn missing_target_with(&self, binding: &str, runner: &Runner) -> bool {
        self.assigned(binding, runner)
            && self.entry_value("command", runner).is_some_and(|cmd| {
                quick_target(&cmd).is_some_and(|path| matches!(path.try_exists(), Ok(false)))
            })
    }

    pub fn register(&self, binding: &str, runner: &Runner) -> Result<(), Message> {
        let cleanup = std::cell::OnceCell::new();
        self.register_with(
            binding,
            |args| runner.run("gsettings", args),
            |args| cleanup.get_or_init(Runner::cleanup).run("gsettings", args),
        )
    }

    fn register_with(
        &self,
        binding: &str,
        run: impl Fn(&[&str]) -> Option<String>,
        cleanup: impl Fn(&[&str]) -> Option<String>,
    ) -> Result<(), Message> {
        let failed = || Message::new("shortcut_register_error");
        let shortcut = accelerator(binding).ok_or_else(failed)?;
        let command = command().ok_or_else(failed)?;
        let list = run(&["get", &self.media, self.list_key()]).ok_or_else(failed)?;
        let mut existing = self.entries(&list).ok_or_else(failed)?;
        let name = run(&["get", &self.entry, "name"]).ok_or_else(failed)?;
        if name != "''" && name != "'TockPaste'" {
            return Err(failed());
        }
        for path in &existing {
            if *path != self.path.as_str() {
                let schema = if self.media == CINNAMON {
                    if *path == "__dummy__" {
                        continue;
                    }
                    cinnamon_entry(path)
                } else {
                    format!("{}.custom-keybinding:{path}", self.media)
                };
                let other = run(&["get", &schema, "binding"]).ok_or_else(failed)?;
                if other.trim_matches(['[', ']']).split(',').any(|other| {
                    other
                        .trim()
                        .trim_matches('\'')
                        .replace("<Primary>", "<Control>")
                        .eq_ignore_ascii_case(&shortcut)
                }) {
                    return Err(failed());
                }
            }
        }
        let mut changes = Vec::new();
        for (key, value) in [
            ("name", "TockPaste"),
            ("command", command.as_str()),
            ("binding", shortcut.as_str()),
        ] {
            let value = format!("'{}'", value.replace('\\', "\\\\"));
            let value = if key == "binding" && self.media == CINNAMON {
                format!("[{value}]")
            } else {
                value
            };
            let before = if key == "name" {
                name.clone()
            } else {
                run(&["get", &self.entry, key]).ok_or_else(failed)?
            };
            changes.push((self.entry.as_str(), key, before, value));
        }
        let new_entry = !existing.contains(&self.path.as_str());
        if new_entry {
            existing.push(self.path.as_str());
        } else if self.media == CINNAMON {
            // Cinnamon watches the list, not each changed accelerator.
            if existing.contains(&"__dummy__") {
                existing.retain(|id| *id != "__dummy__");
            } else {
                existing.push("__dummy__");
            }
        }
        let updated = if new_entry || self.media == CINNAMON {
            format!("['{}']", existing.join("', '"))
        } else {
            list.clone()
        };
        changes.push((&self.media, self.list_key(), list, updated));

        let mut written = Vec::new();
        let applied = changes.iter().all(|(schema, key, before, after)| {
            if run(&["get", schema, key]).as_ref() != Some(before) {
                return false;
            }
            if before == after {
                return true;
            }
            // Even a timeout can follow a committed write. Check it during recovery.
            written.push((*schema, *key, before, after));
            run(&["set", schema, key, after]).is_some()
        });
        if applied
            && changes
                .iter()
                .all(|(schema, key, _, after)| run(&["get", schema, key]).as_ref() == Some(after))
        {
            return Ok(());
        }

        // Restore the list last so Cinnamon picks up the restored fields.
        let mut restored = true;
        for (schema, key, before, after) in written {
            let current = cleanup(&["get", schema, key]);
            if current.as_ref() == Some(before) {
                continue;
            }
            if current.as_ref() != Some(after)
                || cleanup(&["set", schema, key, before]).is_none()
                || cleanup(&["get", schema, key]).as_ref() != Some(before)
            {
                restored = false;
            }
        }
        Err(if restored {
            failed()
        } else {
            Message::new("shortcut_partial")
        })
    }
}

fn quick_target(cmd: &str) -> Option<&std::path::Path> {
    let exe = cmd.strip_prefix('"')?.strip_suffix("\" --quick")?;
    let path = std::path::Path::new(exe);
    (path.is_absolute() && !exe.contains(['"', '\\']) && path.file_name()? == "tockpaste")
        .then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_updates_restore_each_written_field_and_preserve_external_edits() {
        use std::{
            cell::{Cell, RefCell},
            collections::HashMap,
        };
        for desktop in ["GNOME", "Cinnamon", "Budgie"] {
            let settings = Settings::for_desktop(desktop).unwrap();
            let initial = HashMap::from([
                ("name".to_owned(), "''".to_owned()),
                ("command".to_owned(), "'old'".to_owned()),
                ("binding".to_owned(), "''".to_owned()),
                (settings.list_key().to_owned(), "@as []".to_owned()),
            ]);
            for fail_at in 1..=5 {
                let values = RefCell::new(initial.clone());
                let writes = Cell::new(0);
                let access = |args: &[&str]| {
                    if args[0] == "get" {
                        return values.borrow().get(args[2]).cloned();
                    }
                    values.borrow_mut().insert(args[2].into(), args[3].into());
                    Some(String::new())
                };
                let run = |args: &[&str]| {
                    let result = access(args);
                    if args[0] == "set" {
                        writes.set(writes.get() + 1);
                        if writes.get() == fail_at {
                            return None;
                        }
                    } else if fail_at == 5 && writes.get() == 4 {
                        values
                            .borrow_mut()
                            .insert("command".into(), "'user edit'".into());
                        return None;
                    }
                    result
                };
                let error = settings
                    .register_with("Ctrl+Alt+Y", run, access)
                    .unwrap_err();
                let mut expected = initial.clone();
                if fail_at == 5 {
                    expected.insert("command".into(), "'user edit'".into());
                    assert_eq!(error, Message::new("shortcut_partial"));
                } else {
                    assert_eq!(error, Message::new("shortcut_register_error"));
                }
                assert_eq!(*values.borrow(), expected);
                if fail_at != 5 {
                    settings
                        .register_with("Ctrl+Alt+Y", access, access)
                        .unwrap();
                    assert!(values.borrow()["binding"].contains("<Control><Alt>y"));
                }
            }
        }
    }

    #[test]
    #[ignore = "requires an isolated GNOME keyfile backend"]
    fn isolated_gnome_shortcut_roundtrip() {
        assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("keyfile"));
        assert!(
            std::env::var("XDG_CONFIG_HOME")
                .unwrap()
                .starts_with("/tmp/tp-shortcut-")
        );
        let settings = Settings::detect().unwrap();
        for key in ["Ctrl+Alt+Y", "Ctrl+Alt+O"] {
            settings
                .register(key, &Runner::new(Default::default()))
                .unwrap();
            assert!(settings.active(key));
        }
        assert!(!settings.active("Ctrl+Alt+Y"));
    }

    #[test]
    fn repair_only_recognizes_standalone_quick_launches() {
        assert!(quick_target(r#""/old folder/tockpaste" --quick"#).is_some());
        for other in [
            r#""tockpaste" --quick"#,
            r#""/tmp/other" --quick"#,
            r#""/tmp/tockpaste" --quick --extra"#,
            r#""/tmp/tockpaste""#,
        ] {
            assert!(quick_target(other).is_none());
        }
    }
    #[test]
    fn selects_the_active_desktops_settings_even_with_multiple_schemas_installed() {
        let budgie = Settings::for_desktop("Budgie:GNOME").unwrap();
        assert_eq!(
            budgie.media,
            "org.buddiesofbudgie.settings-daemon.plugins.media-keys"
        );
        assert_eq!(
            budgie.path,
            "/org/buddiesofbudgie/settings-daemon/plugins/media-keys/custom-keybindings/custom-tockpaste/"
        );
        let gnome = Settings::for_desktop("ubuntu:GNOME").unwrap();
        assert_eq!(
            gnome.path,
            "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/tockpaste/"
        );
        assert!(Settings::for_desktop("KDE").is_none());
    }
    #[test]
    fn keeps_other_desktop_entries_and_rejects_malformed_lists() {
        let cinnamon = Settings::for_desktop("X-Cinnamon").unwrap();
        assert_eq!(cinnamon.list_key(), "custom-list");
        assert_eq!(
            cinnamon.entries("['custom0', '__dummy__']"),
            Some(vec!["custom0", "__dummy__"])
        );
        assert!(cinnamon.entries("['/custom0/']").is_none());
        assert_eq!(parse_list("@as []", false), Some(vec![]));
        assert_eq!(
            parse_list("['/custom0/', '/my_shortcut/']", false),
            Some(vec!["/custom0/", "/my_shortcut/"])
        );
        assert!(parse_list("['/custom0/', broken]", false).is_none());
    }
    #[test]
    fn converts_key_names_to_gnome_accelerators() {
        assert_eq!(
            accelerator("Ctrl+Alt+O").as_deref(),
            Some("<Control><Alt>o")
        );
        assert_eq!(
            accelerator("Ctrl+Shift+Enter").as_deref(),
            Some("<Control><Shift>Return")
        );
        assert!(accelerator("Ctrl+Unknown").is_none());
    }
}
