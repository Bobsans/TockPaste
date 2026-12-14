use std::io;

#[cfg(windows)]
mod registration {
    use super::*;
    use std::{ffi::OsString, path::Path};
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows_sys::Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    };
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "TockPaste";
    const TASK_ID: &str = "TockPasteStartup";

    // The MSIX installation directory changes on every update. Windows tracks
    // the manifest task by ID, while portable copies still use the Run key.
    fn packaged_task() -> io::Result<Option<StartupTask>> {
        let mut length = 0;
        // SAFETY: A null buffer and zero capacity query only the required length.
        match unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) } {
            APPMODEL_ERROR_NO_PACKAGE => Ok(None),
            ERROR_INSUFFICIENT_BUFFER => StartupTask::GetAsync(&TASK_ID.into())
                .and_then(|op| op.join())
                .map(Some)
                .map_err(io::Error::other),
            error => Err(io::Error::from_raw_os_error(error as i32)),
        }
    }

    fn is_enabled(state: StartupTaskState) -> bool {
        matches!(
            state,
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
        )
    }

    fn command(exe: &Path) -> OsString {
        let mut value = OsString::from("\"");
        value.push(exe);
        value.push("\" --background");
        value
    }

    pub fn enabled() -> io::Result<bool> {
        if let Some(task) = packaged_task()? {
            return task.State().map(is_enabled).map_err(io::Error::other);
        }
        let current = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN, KEY_QUERY_VALUE)
            .and_then(|key| key.get_value::<OsString, _>(NAME));
        match current {
            Ok(value) => Ok(value == command(&std::env::current_exe()?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn set(enabled: bool) -> io::Result<()> {
        if let Some(task) = packaged_task()? {
            let state = if enabled {
                task.RequestEnableAsync().and_then(|op| op.join())
            } else {
                task.Disable().and_then(|()| task.State())
            }
            .map_err(io::Error::other)?;
            return if is_enabled(state) == enabled {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            };
        }
        let user = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            let (key, _) = user.create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
            key.set_value(NAME, &command(&std::env::current_exe()?))
        } else {
            user.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                .delete_value(NAME)
        }
    }

    #[test]
    fn msix_startup_is_opt_in_and_runs_locked_in_the_background() {
        let manifest = include_str!("../../../../packaging/windows/AppxManifest.xml");
        assert!(manifest.contains(&format!(r#"TaskId="{TASK_ID}" Enabled="false""#)));
        assert!(manifest.contains(r#"uap11:Parameters="--background""#));
        assert!(is_enabled(StartupTaskState::Enabled));
        assert!(is_enabled(StartupTaskState::EnabledByPolicy));
        assert!(!is_enabled(StartupTaskState::DisabledByPolicy));
        assert!(!is_enabled(StartupTaskState::DisabledByUser));
        assert!(!is_enabled(StartupTaskState::Disabled));
    }

    #[test]
    fn run_command_quotes_the_executable_separately() {
        assert_eq!(
            command(Path::new(r"C:\My Tools\Сейф\tockpaste.exe")),
            OsString::from(r#""C:\My Tools\Сейф\tockpaste.exe" --background"#)
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod registration {
    use super::*;
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    #[cfg(target_os = "linux")]
    use super::super::linux::desktop::{APP_ID, escape_exec};

    #[cfg(target_os = "linux")]
    const MANAGED: &str = "X-TockPaste-Managed=true\n";

    #[cfg(target_os = "linux")]
    fn desktop_entry(exe: &str) -> String {
        entry_for_command(&escape_exec(exe))
    }

    #[cfg(target_os = "linux")]
    fn entry_for_command(command: &str) -> String {
        format!(
            "[Desktop Entry]\n{MANAGED}Type=Application\nName=TockPaste\nExec=\"{command}\" --background\nTerminal=false\nStartupNotify=false\n"
        )
    }

    #[cfg(target_os = "linux")]
    fn entry(base: &directories::BaseDirs, exe: &str) -> (PathBuf, String) {
        let path = base
            .config_dir()
            .join("autostart")
            .join(format!("{APP_ID}.desktop"));
        (path, desktop_entry(exe))
    }

    #[cfg(target_os = "macos")]
    fn entry(base: &directories::BaseDirs, exe: &str) -> (PathBuf, String) {
        let path = base
            .home_dir()
            .join("Library/LaunchAgents/io.github.Bobsans.TockPaste.plist");
        let exe = exe
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        (
            path,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>io.github.Bobsans.TockPaste</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--background</string></array>
<key>RunAtLoad</key><true/>
<key>LimitLoadToSessionType</key><string>Aqua</string>
</dict></plist>
"#
            ),
        )
    }

    #[cfg(target_os = "macos")]
    fn write_changed(path: &Path, contents: &[u8]) -> io::Result<()> {
        use std::io::Write;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(contents)?;
        tmp.persist(path)?;
        Ok(())
    }

    fn current() -> io::Result<(PathBuf, String)> {
        let base =
            directories::BaseDirs::new().ok_or_else(|| io::Error::other("No home directory"))?;
        let exe = std::env::current_exe()?;
        let exe = exe
            .to_str()
            .filter(|s| !s.contains(['\n', '\r']))
            .ok_or_else(|| io::Error::other("Invalid executable path"))?;
        Ok(entry(&base, exe))
    }

    #[cfg(target_os = "macos")]
    fn matches(path: &Path, expected: &str) -> io::Result<bool> {
        match fs::read_to_string(path) {
            Ok(content) => Ok(content == expected),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn enabled() -> io::Result<bool> {
        let (path, expected) = current()?;
        matches(&path, &expected)
    }

    #[cfg(target_os = "linux")]
    fn snapshot(path: &Path) -> io::Result<Option<Vec<u8>>> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() && meta.len() <= 64 * 1024 => fs::read(path).map(Some),
            Ok(_) => Err(io::Error::other("Not a regular desktop entry")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    #[cfg(target_os = "linux")]
    fn is_current(data: &[u8], expected: &str) -> bool {
        data == expected.as_bytes() || data == expected.replacen(MANAGED, "", 1).as_bytes()
    }

    #[cfg(target_os = "linux")]
    fn matches(path: &Path, expected: &str) -> io::Result<bool> {
        Ok(snapshot(path)?.is_some_and(|data| is_current(&data, expected)))
    }

    #[cfg(target_os = "linux")]
    fn managed(data: &[u8]) -> bool {
        // A marker alone is insufficient: preserve edited keys and custom actions.
        let Ok(text) = std::str::from_utf8(data) else {
            return false;
        };
        let Some(command) = text
            .lines()
            .find_map(|line| line.strip_prefix("Exec=\""))
            .and_then(|line| line.strip_suffix("\" --background"))
        else {
            return false;
        };
        command.starts_with('/') && !command.contains('"') && text == entry_for_command(command)
    }

    #[cfg(target_os = "linux")]
    fn change_entry(path: &Path, before: Option<&[u8]>, after: Option<&[u8]>) -> io::Result<()> {
        use std::io::Write;
        let dir = path.parent().expect("autostart directory");
        fs::create_dir_all(dir)?;
        let pending = if let Some(data) = after {
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(data)?;
            if before.is_some() {
                tmp.as_file()
                    .set_permissions(fs::metadata(path)?.permissions())?;
            }
            Some(tmp)
        } else {
            None
        };
        if snapshot(path)?.as_deref() != before {
            return Err(io::Error::other("Autostart entry changed"));
        }
        match pending {
            Some(tmp) if before.is_none() => {
                tmp.persist_noclobber(path)?;
            }
            Some(tmp) => {
                tmp.persist(path)?;
            }
            None => fs::remove_file(path)?,
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn configure_xdg(
        path: &Path,
        contents: &str,
        enabled: bool,
        approved: Option<&[u8]>,
        configure: impl FnOnce(bool) -> io::Result<()>,
    ) -> io::Result<Option<Vec<u8>>> {
        let previous = snapshot(path)?;
        if let Some(approved) = approved
            && previous.as_deref() != Some(approved)
        {
            return Err(io::Error::other(
                "Autostart entry changed during confirmation",
            ));
        }
        let current = previous
            .as_deref()
            .is_some_and(|bytes| is_current(bytes, contents));
        if !enabled {
            if !current {
                return Err(io::Error::other("Autostart entry is not ours"));
            }
            configure(false)?;
            change_entry(path, previous.as_deref(), None)?;
        } else if current {
            configure(true)?;
        } else {
            if approved.is_none() && previous.as_deref().is_some_and(|bytes| !managed(bytes)) {
                return Ok(previous);
            }
            change_entry(path, previous.as_deref(), Some(contents.as_bytes()))?;
            if let Err(error) = configure(true) {
                change_entry(path, Some(contents.as_bytes()), previous.as_deref())?;
                return Err(error);
            }
        }
        Ok(None)
    }

    #[cfg(target_os = "linux")]
    pub fn set(enabled: bool, approved: Option<&[u8]>) -> io::Result<Option<Vec<u8>>> {
        let (path, contents) = current()?;
        let config = path.parent().unwrap().parent().unwrap();
        configure_xdg(&path, &contents, enabled, approved, |enable| {
            super::super::linux::login::configure(config, enable)
        })
    }

    #[cfg(target_os = "macos")]
    pub fn set(enabled: bool) -> io::Result<()> {
        let (path, contents) = current()?;
        if enabled {
            write_changed(&path, contents.as_bytes())?;
        } else if matches(&path, &contents)? {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn custom_login_entry_requires_approval_of_the_exact_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login.desktop");
        let new = desktop_entry("/new/tockpaste");
        let custom = format!("{}Hidden=true\n", desktop_entry("/old/tockpaste"));
        fs::write(&path, &custom).unwrap();
        let pending = configure_xdg(&path, &new, true, None, |_| panic!("unexpected hook"))
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), pending);
        assert!(configure_xdg(&path, &new, false, None, |_| panic!("unexpected hook")).is_err());
        fs::write(&path, "edited").unwrap();
        assert!(
            configure_xdg(&path, &new, true, Some(&pending), |_| panic!(
                "unexpected hook"
            ))
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
        fs::write(&path, &custom).unwrap();
        assert!(
            configure_xdg(&path, &new, true, Some(&pending), |_| Ok(()))
                .unwrap()
                .is_none()
        );
        assert!(matches(&path, &new).unwrap());
        configure_xdg(&path, &new, false, None, |enabled| {
            assert!(!enabled);
            Ok(())
        })
        .unwrap();
        assert!(!path.exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn failed_labwc_setup_restores_only_the_entry_we_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login.desktop");
        let new = desktop_entry("/new/tockpaste");
        let old = desktop_entry("/old/tockpaste");
        let failed = |_| Err(io::Error::other("hook failed"));
        assert!(configure_xdg(&path, &new, true, None, failed).is_err());
        assert!(!path.exists());
        fs::write(&path, &old).unwrap();
        assert!(configure_xdg(&path, &new, true, None, failed).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        assert!(
            configure_xdg(&path, &new, true, None, |_| Ok(()))
                .unwrap()
                .is_none()
        );
        assert!(matches(&path, &new).unwrap());
        assert!(configure_xdg(&path, &new, true, None, failed).is_err());
        assert!(matches(&path, &new).unwrap());
        fs::write(&path, "custom").unwrap();
        assert!(configure_xdg(&path, &new, true, Some(b"custom"), failed).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "custom");
        assert!(
            configure_xdg(&path, &new, true, Some(b"custom"), |_| {
                fs::write(&path, "changed concurrently")?;
                Err(io::Error::other("hook failed"))
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "changed concurrently");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn legacy_entry_stays_enabled_and_symlinks_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login.desktop");
        let entry = desktop_entry("/home/sample/My Apps/tockpaste");
        fs::write(&path, entry.replacen(MANAGED, "", 1)).unwrap();
        assert!(matches(&path, &entry).unwrap());
        let link = dir.path().join("link.desktop");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(configure_xdg(&link, &entry, true, None, |_| panic!("unexpected hook")).is_err());
        assert!(link.is_symlink());
    }

    #[test]
    fn login_entry_starts_only_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login");
        let (_, text) = entry(
            &directories::BaseDirs::new().unwrap(),
            "/My Apps/100% & co/tockpaste",
        );
        #[cfg(target_os = "linux")]
        assert!(text.contains("Exec=\"/My Apps/100%% & co/tockpaste\" --background\n"));
        #[cfg(target_os = "macos")]
        assert!(text.contains("100% &amp; co/tockpaste</string><string>--background"));
        assert!(!matches(&path, &text).unwrap());
        fs::write(&path, text.as_bytes()).unwrap();
        assert!(matches(&path, &text).unwrap());
        fs::remove_file(&path).unwrap();
        assert!(!matches(&path, &text).unwrap());
    }
}

pub use registration::{enabled, set};
