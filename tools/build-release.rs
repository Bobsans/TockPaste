//! Build and check the distributable binary. Only its path goes to stdout.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn output(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn path_map(root: &Path, target_dir: &Path) -> Result<Vec<(String, &'static str)>> {
    let home = env::home_dir().ok_or("Cannot locate the home directory")?;
    let cargo = env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from);
    let rustup = env::var_os("RUSTUP_HOME").map_or_else(|| home.join(".rustup"), PathBuf::from);
    let sysroot = output(Command::new("rustc").args(["--print", "sysroot"]))?;
    let mut paths = Vec::new();
    for (path, alias) in [
        (home.as_path(), "/home/build"),
        (&cargo, "/cargo"),
        (&rustup, "/rustup"),
        (Path::new(sysroot.trim()), "/rust"),
        (root, "/src/tockpaste"),
        (target_dir, "/build"),
    ] {
        let path = std::path::absolute(path)?;
        for prefix in std::iter::once(path.clone()).chain(path.canonicalize().ok()) {
            if prefix.parent().is_some() {
                paths.push((
                    prefix.to_str().ok_or("Non-UTF-8 build path")?.to_owned(),
                    alias,
                ));
            }
        }
    }
    // rustc uses the last matching prefix. Put the most specific mappings last.
    paths.sort_by_key(|(prefix, _)| prefix.len());
    paths.dedup();
    Ok(paths)
}

fn rustflags(encoded: Option<String>, plain: &str, paths: &[(String, &str)]) -> String {
    // Cargo separates encoded flags with ASCII US so paths can contain spaces.
    let mut flags =
        encoded.unwrap_or_else(|| plain.split_whitespace().collect::<Vec<_>>().join("\x1f"));
    for (prefix, alias) in paths {
        if !flags.is_empty() {
            flags.push('\x1f');
        }
        flags.push_str(&format!("--remap-path-prefix={prefix}={alias}"));
    }
    flags
}

fn contains_path(data: &[u8], prefix: &str) -> bool {
    let prefix = prefix.to_ascii_lowercase();
    for spelling in [&prefix, &prefix.replace('\\', "/")] {
        let Some(&first) = spelling.as_bytes().first() else {
            return false;
        };
        for pos in memchr::memchr2_iter(first, first.to_ascii_uppercase(), data) {
            if !data[pos..]
                .get(..spelling.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(spelling.as_bytes()))
            {
                continue;
            }
            // The Linux accessibility bus has an object named "root".
            if spelling == "/root" && data[..pos].ends_with(b"/org/a11y/atspi/accessible") {
                continue;
            }
            return true;
        }
        // A byte in the ASCII uppercase range may be part of a non-ASCII
        // UTF-16 unit. Fold only complete ASCII units, at either byte alignment.
        let wide: Vec<_> = spelling.encode_utf16().collect();
        let low = wide[0] as u8;
        for pos in memchr::memchr2_iter(low, low.to_ascii_uppercase(), data) {
            let Some(candidate) = data[pos..].get(..wide.len() * 2) else {
                continue;
            };
            if candidate
                .as_chunks::<2>()
                .0
                .iter()
                .zip(&wide)
                .all(|(pair, &expected)| {
                    let unit = u16::from_le_bytes(*pair);
                    unit == expected
                        || (unit <= 0x7f && u16::from(pair[0].to_ascii_lowercase()) == expected)
                })
            {
                return true;
            }
        }
        if !prefix.contains('\\') {
            break;
        }
    }
    false
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [flag, target] = args.as_slice() else {
        return Err("Usage: cargo build-release --target <target-triple>".into());
    };
    if flag != "--target" || !target.contains('-') || target.contains(['/', '\\']) {
        return Err("Expected --target followed by a Rust target triple".into());
    }

    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let json = output(Command::new(&cargo).args([
        "metadata",
        "--locked",
        "--no-deps",
        "--format-version",
        "1",
    ]))?;
    let metadata: serde_json::Value = serde_json::from_str(&json)?;
    let root = Path::new(
        metadata["workspace_root"]
            .as_str()
            .ok_or("Missing workspace root")?,
    );
    let target_dir = Path::new(
        metadata["target_directory"]
            .as_str()
            .ok_or("Missing target directory")?,
    );
    let paths = path_map(root, target_dir)?;
    let flags = rustflags(
        env::var("CARGO_ENCODED_RUSTFLAGS").ok(),
        &env::var("RUSTFLAGS").unwrap_or_default(),
        &paths,
    );
    let status = Command::new(cargo)
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "tockpaste-app",
            "--bin",
            "tockpaste",
            "--target",
            target,
        ])
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .status()?;
    if !status.success() {
        return Err("Failed to build TockPaste".into());
    }
    let name = if target.contains("windows") {
        "tockpaste.exe"
    } else {
        "tockpaste"
    };
    let executable = target_dir.join(target).join("release").join(name);
    let data = fs::read(&executable)?;
    for (prefix, _) in paths {
        if contains_path(&data, &prefix) {
            return Err(io::Error::other(format!(
                "Local path found in release executable: {prefix}"
            ))
            .into());
        }
    }
    println!("{}", executable.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_keep_spaces_and_prefer_encoded_input() {
        let paths = [(r"C:\My Projects".to_owned(), "/src")];
        let remap = r"--remap-path-prefix=C:\My Projects=/src";
        assert_eq!(
            rustflags(None, "-C opt-level=3", &paths),
            format!("-C\x1fopt-level=3\x1f{remap}")
        );
        assert_eq!(
            rustflags(Some("-Ldir with spaces".into()), "-g", &paths),
            format!("-Ldir with spaces\x1f{remap}")
        );
        assert_eq!(rustflags(None, "", &paths), remap);
    }

    #[test]
    fn detects_local_paths_in_both_encodings_and_separator_styles() {
        let path = r"C:\Users\Some User";
        assert!(contains_path(b"file=c:/users/some user/file", path));
        let wide: Vec<_> = path
            .to_ascii_lowercase()
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(contains_path(&wide, path));
        assert!(!contains_path(b"/cargo/registry/src", path));
    }

    #[test]
    fn scans_mixed_case_and_unaligned_unicode_without_folding_non_ascii_units() {
        let prefix = r"C:\Users\Тест\Работа";
        for path in [r"c:\UsErS\Тест\Работа", "C:/USERS/Тест/Работа"] {
            assert!(contains_path(path.as_bytes(), prefix));
            for offset in 0..=1 {
                let mut data = vec![0xff; offset];
                data.extend(path.encode_utf16().flat_map(u16::to_le_bytes));
                assert!(contains_path(&data, prefix));
                data.pop();
                assert!(!contains_path(&data, prefix));
            }
        }
        // U+0441 and U+0461 would collide under byte-wise ASCII folding.
        let other: Vec<_> = prefix
            .replace('\u{0441}', "\u{0461}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(!contains_path(&other, prefix));
    }

    #[test]
    fn linux_accessibility_object_does_not_mask_a_real_home_path() {
        let mut data = b"/org/a11y/atspi/accessible/root".to_vec();
        assert!(!contains_path(&data, "/root"));
        data.extend_from_slice(b"/root/.cargo/registry");
        assert!(contains_path(&data, "/root"));
    }
}
