use crate::palette::Palette;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub const APP_ID: &str = "io.github.Bobsans.TockPaste";
const HEADER: &str = "[Desktop Entry]\nX-TockPaste-Managed=true\n";

// GNOME resolves the Wayland app_id against a matching desktop file, even
// when the user runs the standalone binary directly from an archive.
pub fn install_launcher(palette: Palette) {
    if let Some(base) = directories::BaseDirs::new()
        && let Ok(exe) = std::env::current_exe()
        && let Err(error) = install(base.data_dir(), &exe, palette)
    {
        eprintln!("Could not update the TockPaste desktop entry: {error}");
    }
}

fn install(data: &Path, exe: &Path, palette: Palette) -> io::Result<()> {
    let entry = data.join("applications").join(format!("{APP_ID}.desktop"));
    match fs::read_to_string(&entry) {
        Ok(existing) if !existing.starts_with(HEADER) => return Ok(()),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let dir = data.join("TockPaste");
    let icon = dir.join("desktop.png");
    let Some(executable) = exe.to_str() else {
        return Ok(());
    };
    let Some(icon_path) = icon.to_str() else {
        return Ok(());
    };
    if executable.contains(['\n', '\r']) || icon_path.contains(['\n', '\r']) {
        return Ok(());
    }
    let command = escape_exec(executable);
    let icon_path = icon_path.replace('\\', "\\\\");
    let contents = format!(
        "{HEADER}Type=Application\nName=TockPaste\nExec=\"{command}\"\nIcon={icon_path}\nStartupWMClass={APP_ID}\nStartupNotify=false\nTerminal=false\nCategories=Utility;Security;\n"
    );
    write_changed(&icon, palette.icon_png())?;
    write_changed(&entry, contents.as_bytes())
}

pub(crate) fn escape_exec(executable: &str) -> String {
    executable
        .replace('\\', "\\\\\\\\")
        .replace('"', "\\\\\"")
        .replace('`', "\\\\`")
        .replace('$', "\\\\$")
        .replace('%', "%%")
}

pub(crate) fn write_changed(path: &Path, data: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|bytes| bytes == data) {
        return Ok(());
    }
    let dir = path.parent().expect("desktop files are in a directory");
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_matches_the_app_id_and_preserves_a_custom_entry() {
        let data = tempfile::tempdir().unwrap();
        let exe = Path::new("/home/test/My Apps/100%/tockpaste");
        install(data.path(), exe, Palette::Sand).unwrap();
        let entry = data.path().join(format!("applications/{APP_ID}.desktop"));
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains("Exec=\"/home/test/My Apps/100%%/tockpaste\""));
        assert!(text.contains("Name=TockPaste\n"));
        assert_eq!(
            fs::read(data.path().join("TockPaste/desktop.png")).unwrap(),
            Palette::Sand.icon_png()
        );
        fs::write(&entry, "custom").unwrap();
        install(data.path(), exe, Palette::Orbit).unwrap();
        assert_eq!(fs::read_to_string(entry).unwrap(), "custom");
    }
}
