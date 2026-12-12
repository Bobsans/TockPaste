# Developing TockPaste

## Build and run

Install [Rust 1.89 or later](https://rustup.rs/). On Windows, use the MSVC toolchain. On Linux, camera support requires `libclang` and the V4L2 headers. On Ubuntu, install `libclang-dev` and `linux-libc-dev`.

```sh
git clone https://github.com/Bobsans/TockPaste.git
cd TockPaste
cargo run --locked --release -p tockpaste-app
cargo test --locked --workspace
```

On Windows, `pwsh -File .\tools\build-windows.ps1` builds the x64 executable and copies it to `dist\tockpaste.exe`.

### Test Linux desktop integration

On a minimal Ubuntu installation, install `libxkbcommon-x11-0` for X11 or XWayland. Check the session type with `echo "$XDG_SESSION_TYPE"`. Use a separate test vault for each session.

1. On X11, switch to another application and press `Ctrl+Alt+O`. Change the shortcut in TockPaste, restart the app, and test the new binding with Num Lock both on and off.
2. On Wayland, confirm the system shortcut and test it from a native Wayland application. If the portal is unavailable, assign `/full/path/to/tockpaste --quick` in the desktop’s keyboard settings.
3. With the tray icon active, close the main window. Open the quick panel with the shortcut, then restore the main window from the tray. Check that you can lock an unlocked vault and quit from the tray menu.
4. Disable the tray icon in Settings. Verify that closing the main window ends the process.

## Publish a release

[GitHub Actions](../.github/workflows/ci.yml) runs tests and release builds on Windows x64, Linux x64, and macOS ARM64 for pull requests, pushes to `main`, and new `v<version>` tags. When all three builds for a new tag succeed, the workflow publishes one release with three archives and notes from the [changelog](../CHANGELOG.md). A suffix such as `-rc.1` marks a prerelease.

1. Add user-facing changes to **Unreleased** in `CHANGELOG.md`. At release time, move them under a dated heading such as `## [0.4.0] — 2026-12-12`.
2. Update `workspace.package.version` in `Cargo.toml` and run `cargo check --workspace` to refresh `Cargo.lock`. Link to the [Releases page](https://github.com/Bobsans/TockPaste/releases) from the README. GitHub lists the archives under Assets, so omit download tables from the README and release notes.
3. Run `cargo test --locked --workspace`, commit the changes, and push to `main`.
4. Create and push a matching annotated tag. For version 0.4.0, use the following commands.

```sh
git tag -a v0.4.0 -m "TockPaste v0.4.0"
git push origin v0.4.0
```

Check the published notes and all three archives on the [Releases page](https://github.com/Bobsans/TockPaste/releases).
