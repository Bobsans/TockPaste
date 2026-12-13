//! Custom shortcuts for GNOME, Cinnamon and Budgie without a portal binding.
//! Only an explicit shortcut setup action may change desktop settings.
use super::Message;
use std::process::Command;

const LIST: &str = "custom-keybindings";
const CINNAMON: &str = "org.cinnamon.desktop.keybindings";

pub(super) struct Settings {
    media: String,
    path: String,
    entry: String,
    pub restore: Option<String>,
}

fn run(args: &[&str]) -> Option<String> {
    let output = Command::new("gsettings").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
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
        let settings = Self::for_desktop(&std::env::var("XDG_CURRENT_DESKTOP").ok()?)?;
        (run(&["writable", &settings.media, settings.list_key()]).as_deref() == Some("true")
            && run(&["writable", &settings.entry, "binding"]).as_deref() == Some("true"))
        .then_some(settings)
    }

    fn entry_value(&self, key: &str) -> Option<String> {
        let raw = run(&["get", &self.entry, key])?;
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
    fn assigned(&self, binding: &str) -> bool {
        let Some(list) = run(&["get", &self.media, self.list_key()]) else {
            return false;
        };
        self.entries(&list)
            .is_some_and(|p| p.contains(&self.path.as_str()))
            && self.entry_value("name").as_deref() == Some("TockPaste")
            && self
                .entry_value("binding")
                .is_some_and(|key| Some(key) == accelerator(binding))
    }

    pub fn active(&self, binding: &str) -> bool {
        self.assigned(binding)
            && self
                .entry_value("command")
                .is_some_and(|cmd| Some(cmd) == command())
    }

    // The compositor still consumes the old accelerator, so it cannot be
    // recorded again. Offer to repair our missing executable on explicit setup.
    pub fn missing_target(&self, binding: &str) -> bool {
        self.assigned(binding)
            && self.entry_value("command").is_some_and(|cmd| {
                quick_target(&cmd).is_some_and(|path| matches!(path.try_exists(), Ok(false)))
            })
    }

    pub fn register(&self, binding: &str) -> Result<(), Message> {
        let failed = || Message::new("shortcut_register_error");
        let shortcut = accelerator(binding).ok_or_else(failed)?;
        let command = command().ok_or_else(failed)?;
        let list = run(&["get", &self.media, self.list_key()]).ok_or_else(failed)?;
        let mut existing = self.entries(&list).ok_or_else(failed)?;
        let name = self.entry_value("name").ok_or_else(failed)?;
        if !name.is_empty() && name != "TockPaste" {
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
                if let Some(other) = run(&["get", &schema, "binding"])
                    && other.trim_matches(['[', ']']).split(',').any(|other| {
                        other
                            .trim()
                            .trim_matches('\'')
                            .replace("<Primary>", "<Control>")
                            .eq_ignore_ascii_case(&shortcut)
                    })
                {
                    return Err(failed());
                }
            }
        }
        // Use argument vectors and quoted GVariant strings, never a shell command.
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
            run(&["set", &self.entry, key, &value]).ok_or_else(failed)?;
        }
        let new_entry = !existing.contains(&self.path.as_str());
        if new_entry || self.media == CINNAMON {
            if run(&["get", &self.media, self.list_key()]).as_ref() != Some(&list) {
                return Err(failed());
            }
            if new_entry {
                existing.push(self.path.as_str());
            } else {
                // Cinnamon only watches the list. Toggle its reserved sentinel
                // so a changed command or accelerator is picked up immediately.
                if existing.contains(&"__dummy__") {
                    existing.retain(|id| *id != "__dummy__");
                } else {
                    existing.push("__dummy__");
                }
            }
            let updated = format!("['{}']", existing.join("', '"));
            run(&["set", &self.media, self.list_key(), &updated]).ok_or_else(failed)?;
        }
        if !self.active(binding) {
            return Err(failed());
        }
        Ok(())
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
