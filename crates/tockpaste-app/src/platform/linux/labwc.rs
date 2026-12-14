//! Explicit shortcut setup for labwc sessions without GlobalShortcuts.
use super::{Message, gnome, shortcut::Runner};
use quick_xml::{Reader, XmlVersion, events::Event};
use std::{env, fs, io::Write, path::PathBuf};

#[derive(Clone)]
pub(super) struct Settings(PathBuf);

fn key(binding: &str) -> Option<String> {
    let accel = gnome::accelerator(binding)?;
    Some(
        accel
            .replace("<Control>", "C-")
            .replace("<Alt>", "A-")
            .replace("<Shift>", "S-")
            .replace("<Super>", "W-"),
    )
}

fn entry(key: &str, command: &str) -> String {
    format!(
        r#"<keybind key="{key}"><action name="Execute" command="{}" /></keybind>"#,
        quick_xml::escape::escape(command)
    )
}

// Preserve unrelated XML byte-for-byte, including comments and key chains.
// Only replace an exact binding previously generated for this executable.
fn update(xml: &str, command: &str, old: Option<&str>, new: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut insert = None;
    let mut keyboard = false;
    let mut found = None;
    let mut depth = 0usize;
    let previous = old.map(|key| entry(key, command));
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                match tag.name().as_ref() {
                    b"labwc_config" if depth == 0 => (),
                    _ if depth == 0 => return None,
                    b"keyboard" if depth == 1 => {
                        if insert.is_some() || !matches!(event, Event::Start(_)) {
                            return None;
                        }
                        keyboard = true;
                    }
                    b"keybind" if keyboard && depth == 2 => {
                        let attr = tag.try_get_attribute("key").ok()??;
                        let k = attr.normalized_value(XmlVersion::Implicit1_0).ok()?;
                        if let Some(ref prev) = previous
                            && xml[start..].starts_with(prev)
                        {
                            if found.replace(start..start + prev.len()).is_some() {
                                return None;
                            }
                        } else if k.split_whitespace().any(|k| k.eq_ignore_ascii_case(new)) {
                            return None;
                        }
                    }
                    _ => (),
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1)?;
                if tag.name().as_ref() == b"keyboard" && depth == 1 {
                    keyboard = false;
                    insert = Some(start);
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => (),
        }
    }
    if depth != 0 {
        return None;
    }
    let mut result = xml.to_owned();
    let item = entry(new, command);
    match (found, old) {
        (Some(range), _) => result.replace_range(range, &item),
        (None, None) => result.insert_str(insert?, &format!("  {item}\n  ")),
        _ => return None,
    }
    Some(result)
}

impl Settings {
    pub fn detect() -> Option<Self> {
        let desktop = env::var("XDG_CURRENT_DESKTOP").ok()?.to_ascii_lowercase();
        let pid = env::var("LABWC_PID").ok()?.parse::<u32>().ok()?;
        let proc = PathBuf::from(format!("/proc/{pid}"));
        if fs::read_to_string(proc.join("comm")).ok()?.trim() != "labwc" {
            return None;
        }
        let config = directories::BaseDirs::new()?
            .config_dir()
            .join(if desktop == "xfce" {
                "xfce4/labwc"
            } else if desktop.split(':').any(|part| part == "labwc") {
                "labwc"
            } else {
                return None;
            })
            .join("rc.xml");
        // Do not guess where a custom compositor instance reads its settings.
        let args = fs::read_to_string(proc.join("cmdline")).ok()?;
        if args.contains("--config")
            && !args
                .split('\0')
                .any(|arg| std::path::Path::new(arg) == config)
        {
            return None;
        }
        Some(Self(config))
    }

    pub fn active(&self, binding: &str) -> bool {
        let (Ok(xml), Some(command), Some(key)) =
            (fs::read_to_string(&self.0), gnome::command(), key(binding))
        else {
            return false;
        };
        update(&xml, &command, Some(&key), &key).is_some()
    }

    pub fn register(
        &self,
        previous: Option<&str>,
        binding: &str,
        runner: &Runner,
    ) -> Result<(), Message> {
        self.register_with(previous, binding, |rollback| {
            let cleanup;
            let runner = if rollback {
                cleanup = Runner::cleanup();
                &cleanup
            } else {
                runner
            };
            runner.run("labwc", &["--reconfigure"]).is_some()
        })
    }

    fn register_with(
        &self,
        previous: Option<&str>,
        binding: &str,
        reload: impl Fn(bool) -> bool,
    ) -> Result<(), Message> {
        let failed = || Message::new("shortcut_register_error");
        let key_name = key(binding).ok_or_else(failed)?;
        let command = gnome::command().ok_or_else(failed)?;
        let file = &self.0;
        if file.is_symlink() {
            return Err(failed());
        }
        let original = match fs::read_to_string(file) {
            Ok(text) => Some(text),
            Err(err)
                if err.kind() == std::io::ErrorKind::NotFound
                    && !std::path::Path::new("/etc/xdg/labwc/rc.xml").exists() =>
            {
                None
            }
            _ => return Err(failed()),
        };
        let xml=original.as_deref().unwrap_or("<labwc_config>\n  <keyboard><default/>\n  </keyboard>\n  <mouse><default/></mouse>\n</labwc_config>\n");
        let modified = update(xml, &command, previous.and_then(key).as_deref(), &key_name)
            .ok_or_else(failed)?;
        let dir = file.parent().ok_or_else(failed)?;
        fs::create_dir_all(dir).map_err(|_| failed())?;
        let replace = |expected: Option<&str>, content: &str| -> std::io::Result<()> {
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(content.as_bytes())?;
            if let Some(expected) = expected {
                tmp.as_file()
                    .set_permissions(fs::metadata(file)?.permissions())?;
                if file.is_symlink() || fs::read_to_string(file)? != expected {
                    return Err(std::io::Error::other("configuration changed"));
                }
                tmp.persist(file)?;
            } else {
                tmp.persist_noclobber(file)?;
            }
            Ok(())
        };
        replace(original.as_deref(), &modified).map_err(|_| failed())?;
        if reload(false) && self.active(binding) {
            return Ok(());
        }
        let restored = match original {
            Some(original) => replace(Some(&modified), &original).is_ok(),
            None => {
                !file.is_symlink()
                    && fs::read_to_string(file).ok().as_ref() == Some(&modified)
                    && fs::remove_file(file).is_ok()
            }
        };
        if !restored || !reload(true) {
            return Err(Message::new("shortcut_partial"));
        }
        Err(failed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_reload_restores_the_original_unless_another_writer_changed_it() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings(dir.path().join("rc.xml"));
        let xml = "<labwc_config><keyboard><!-- keep --></keyboard></labwc_config>";
        fs::write(&settings.0, xml).unwrap();
        settings
            .register_with(None, "Ctrl+Alt+Y", |_| true)
            .unwrap();
        let original = fs::read(&settings.0).unwrap();
        let result = settings.register_with(Some("Ctrl+Alt+Y"), "Ctrl+Alt+O", |rollback| rollback);
        assert_eq!(result, Err(Message::new("shortcut_register_error")));
        assert_eq!(fs::read(&settings.0).unwrap(), original);
        settings
            .register_with(Some("Ctrl+Alt+Y"), "Ctrl+Alt+O", |_| true)
            .unwrap();
        assert!(settings.active("Ctrl+Alt+O"));
        let result = settings.register_with(Some("Ctrl+Alt+O"), "Ctrl+Alt+Y", |rollback| {
            assert!(!rollback);
            fs::write(&settings.0, xml).unwrap();
            false
        });
        assert_eq!(result, Err(Message::new("shortcut_partial")));
        assert_eq!(fs::read_to_string(&settings.0).unwrap(), xml);
    }

    #[test]
    fn only_replaces_the_owned_keybind_in_a_valid_keyboard_section() {
        let xml = "<labwc_config><keyboard><!-- keep --><default/><keybind key=\"W-q\"/></keyboard></labwc_config>";
        let cmd = "\"/a & b/tockpaste\" --quick";
        assert_eq!(key("Ctrl+Alt+Y").as_deref(), Some("C-A-y"));
        let first = update(xml, cmd, None, "C-A-y").unwrap();
        assert!(first.contains("&amp;"));
        let changed = update(&first, cmd, Some("C-A-y"), "C-A-o").unwrap();
        assert_eq!(changed, first.replace("C-A-y", "C-A-o"));
        assert!(update(&first, cmd, Some("C-A-y"), "W-Q").is_none());
        assert!(update(&first, "different", Some("C-A-y"), "C-A-o").is_none());
        assert!(update("<labwc_config><keyboard>", cmd, None, "C-A-y").is_none());
    }
}
