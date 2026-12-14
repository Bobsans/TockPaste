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
    use super::super::linux::desktop::{APP_ID, escape_exec, write_changed};

    #[cfg(target_os = "linux")]
    fn entry(base: &directories::BaseDirs, exe: &str) -> (PathBuf, String) {
        let path = base
            .config_dir()
            .join("autostart")
            .join(format!("{APP_ID}.desktop"));
        let command = escape_exec(exe);
        (
            path,
            format!(
                "[Desktop Entry]\nType=Application\nName=TockPaste\nExec=\"{command}\" --background\nTerminal=false\nStartupNotify=false\n"
            ),
        )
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

    pub fn set(enabled: bool) -> io::Result<()> {
        let (path, contents) = current()?;
        #[cfg(target_os = "linux")]
        let config = path.parent().unwrap().parent().unwrap();
        if enabled {
            write_changed(&path, contents.as_bytes())?;
            #[cfg(target_os = "linux")]
            if let Err(error) = super::super::linux::login::configure(config, true) {
                let _ = fs::remove_file(path);
                return Err(error);
            }
        } else if matches(&path, &contents)? {
            #[cfg(target_os = "linux")]
            super::super::linux::login::configure(config, false)?;
            fs::remove_file(path)?;
        }
        Ok(())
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
        write_changed(&path, text.as_bytes()).unwrap();
        assert!(matches(&path, &text).unwrap());
        fs::remove_file(&path).unwrap();
        assert!(!matches(&path, &text).unwrap());
    }
}

pub use registration::{enabled, set};
