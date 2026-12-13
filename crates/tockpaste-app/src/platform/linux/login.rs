//! Standalone labwc does not process XDG autostart entries on its own.
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

// Share the desktop entry with other sessions. The shell never interprets Exec.
const HOOK: &str = r#"
# TockPaste (standalone labwc)
case ":$XDG_CURRENT_DESKTOP:" in
    *:labwc:*) gio launch "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/io.github.Bobsans.TockPaste.desktop" & ;;
esac
"#;

pub(crate) fn configure(config: &Path, enabled: bool) -> io::Result<()> {
    let path = config.join("labwc/autostart");
    if enabled {
        let installed = Path::new("/usr/share/wayland-sessions/labwc.desktop").is_file()
            || std::env::var("XDG_CURRENT_DESKTOP")
                .is_ok_and(|s| s.split(':').any(|v| v == "labwc"));
        if !installed {
            return Ok(());
        }
        // Creating a user script would mask a system-wide one.
        let dirs = std::env::var_os("XDG_CONFIG_DIRS")
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "/etc/xdg".into());
        if !path.exists()
            && std::env::split_paths(&dirs).any(|dir| dir.join("labwc/autostart").exists())
        {
            return Ok(());
        }
    }
    update(&path, enabled)
}

fn update(path: &Path, enabled: bool) -> io::Result<()> {
    if path.is_symlink() {
        return Ok(());
    }
    let previous = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let original = previous.as_deref().unwrap_or_default();
    if original.contains(HOOK) == enabled {
        return Ok(());
    }
    if enabled
        && original.lines().any(|line| {
            let line = line.trim();
            !line.starts_with('#')
                && (line.contains("xdg-autostart") || line.contains("dex --autostart"))
        })
    {
        return Ok(());
    }
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    if enabled {
        tmp.write_all(original.as_bytes())?;
        tmp.write_all(HOOK.as_bytes())?;
    } else {
        tmp.write_all(original.replacen(HOOK, "", 1).as_bytes())?;
    }
    if let Some(text) = previous {
        tmp.as_file()
            .set_permissions(fs::metadata(path)?.permissions())?;
        if fs::read_to_string(path)? != text {
            return Err(io::Error::other("labwc autostart changed"));
        }
        if !enabled && text == HOOK {
            fs::remove_file(path)?;
        } else {
            tmp.persist(path)?;
        }
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

#[test]
fn labwc_preserves_user_commands_across_login_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("autostart");
    update(&path, true).unwrap();
    update(&path, false).unwrap();
    assert!(!path.exists());
    let original = "#!/bin/sh\nwaybar &";
    fs::write(&path, original).unwrap();
    update(&path, true).unwrap();
    update(&path, true).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{original}{HOOK}")
    );
    update(&path, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    fs::write(&path, "dex --autostart &\n").unwrap();
    update(&path, true).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "dex --autostart &\n");
}
