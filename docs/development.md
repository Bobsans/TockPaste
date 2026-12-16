# TockPaste developer guide

Start here to build TockPaste, make a change, test it on a desktop, or publish a release. Run commands from the workspace root unless a step says otherwise.

[Setup](#setup) · [Code map](#code-map) · [Development workflow](#development-workflow) · [Assets and translations](#assets-and-translations) · [Testing](#testing) · [Release process](#release-process)

## Setup

Install [Rust](https://rustup.rs/) with Cargo and rustfmt. The [workspace manifest](../Cargo.toml) declares Rust 1.92 as the minimum and uses edition 2024. The [CI workflow](../.github/workflows/ci.yml) defines the build targets and packaging steps.

- **Windows x64** uses `x86_64-pc-windows-msvc`. Install the MSVC C++ build tools and Windows SDK. The build script embeds the application icons from the Windows resource file. The app uses Direct3D 12 and DirectComposition. The Store screenshot tool still uses OpenGL.
- **Linux x64** uses `x86_64-unknown-linux-gnu`. Install a C toolchain, `libclang`, and V4L2 headers for camera support. HTTPS update checks use the system OpenSSL library. On Ubuntu, use `sudo apt install build-essential libclang-dev linux-libc-dev libssl-dev pkg-config`. For X11 or XWayland windows, install `libxkbcommon-x11-0`. See [Linux desktop testing](#linux-desktop-testing) for the native Wayland case.
- **macOS on Apple Silicon** uses `aarch64-apple-darwin`. Install the Xcode command line tools. The [build script](../crates/tockpaste-app/build.rs) embeds [Info.plist](../crates/tockpaste-app/Info.plist) in the executable. CI builds the application bundle separately.

```sh
git clone https://github.com/Bobsans/TockPaste.git
cd TockPaste
cargo check --locked --workspace
cargo run --locked -p tockpaste-app --bin tockpaste
```

For a distributable build, run `cargo build-release` from the workspace with a target triple from the CI matrix. The [Cargo alias](../.cargo/config.toml) runs a separate [Rust build tool](../tools/build-release.rs) on the host. It maps local workspace, build, home and Rust toolchain directories to neutral paths and checks the resulting executable for the original prefixes in UTF-8 and UTF-16LE. It stops before packaging if a prefix remains. A direct `cargo build --release` skips these steps.

```sh
cargo build-release --target aarch64-apple-darwin
```

The executable is in `target/<target-triple>/release/` unless you change Cargo’s target directory. The builder forwards `CARGO_ENCODED_RUSTFLAGS` or `RUSTFLAGS` to Cargo along with the path mappings.

On Windows, `pwsh -File .\tools\build-windows.ps1` runs the [Windows build script](../tools/build-windows.ps1) and copies the executable to `dist\tockpaste.exe`. Close a running copy before replacing it.

### Package Windows x64 for Microsoft Store

Use PowerShell 7.3 or later and the Windows SDK on Windows x64. The [packaging script](../tools/package-msix.ps1) builds the release executable and checks its Windows version information, the PNG dimensions, the resource index and the MSIX manifest.

```powershell
pwsh -File ./tools/package-msix.ps1
```

For version `1.0.0` the output is `dist/TockPaste_1.0.0.0_x64.msix`. The Store reserves the last component. Use a stable Cargo version with a nonzero major number and each component at most 65535. Keep the [manifest template](../packaging/windows/AppxManifest.xml) in sync with the TockPaste product identity in Partner Center (Store ID `9NBNCSXB85VF`). It targets Windows 11 x64 and declares the Visual C++ desktop runtime dependency. Regenerate the checked-in Store icons from the SVG with `pwsh -File ./tools/render-icons.ps1 -StoreOnly` after changing the default icon.

The MSIX is unsigned for submission to Partner Center. For local installation, sign a separate test copy using a trusted development certificate matching the manifest publisher. Test on a clean machine with the declared framework installed. Check startup at login, Windows Hello, camera access, the tray, shortcuts, clipboard handling and vault retention across upgrades and uninstall before submission.

Windows CI checks MSIX packaging for stable versions on pull requests, pushes to main and tag builds. Only a new stable tag matching the package version (for example `v1.0.0`) uploads the **microsoft-store-x64** Actions artifact. Anyone with repository read access can download that artifact. Submission to Partner Center is manual. Only the portable Windows ZIP goes into GitHub Releases alongside the Linux and macOS archives.

The [Store listing generator](../packaging/windows/store/README.md) bundles the public descriptions, screenshots, tile and preview. Keep reviewer notes, test links, certificates and original Partner Center exports in the ignored `store-private/` directory. Back up that directory separately. Neither the build nor the listing generator requires access to it.

The package uses a disabled-by-default `windows.startupTask` extension with `--background`. The portable executable keeps the per-user Run key. Check that the packaged toggle follows the Windows task state and that a second launch restores the background instance. Check the taskbar in both themes. The packager reads the default ICO's PNG frames to produce target-size icons without tile backgrounds.

### Test a signed copy in Windows Sandbox

Use a disposable Sandbox with clipboard sharing turned off. Trust the test certificate only in the guest's **Local Machine → Trusted People** store. Install the x64 Visual C++ desktop framework and the signed test package. Close TockPaste before running the native tests so its shortcut is available.

Build the test executable with `cargo test --locked --target x86_64-pc-windows-msvc -p tockpaste-app --bin tockpaste --features store-tools --no-run`. Copy the reported executable to `C:\QA\checks.exe` inside the guest, along with the x64 Visual C++ runtime DLL if needed by the standalone test runner. Run the following in the guest:

```powershell
$pkg = Get-AppxPackage Bobsans.TockPaste
Invoke-CommandInDesktopPackage -PackageFamilyName $pkg.PackageFamilyName -AppId TockPaste -PreventBreakaway `
    -Command 'C:\QA\checks.exe' -Args '--ignored --nocapture --test-threads=1 msix_tests'
```

The [native checks](../tools/windows/msix_tests.rs) require the Sandbox user and the installed package identity. They use the guest clipboard, toggle the startup task and tray, rebind the shortcut, and create two synthetic vault files in Documents. Record both hashes before installing a higher test revision. Compare them after updating, uninstalling and reinstalling, and rerun the tests at each installed version. Verify Windows Hello and physical camera input separately on a device with those features.

### Package Linux x64

On Ubuntu x64 install `patchelf` and `libxkbcommon-x11-0`, then build the release executable and run the [Linux packaging script](../tools/package-linux.sh).

```sh
cargo build-release --target x86_64-unknown-linux-gnu
bash tools/package-linux.sh target/x86_64-unknown-linux-gnu/release/tockpaste target/tockpaste-linux-x64.tar.gz
```

The script stages a copy of the binary and the X11 keyboard libraries with their copyright notices. Keep `libxkbcommon` and `libxkbcommon-x11` from the same package build. Mixing versions can crash the X11 keyboard initialization. Test the extracted archive on a desktop without the X11 keyboard package and keep `tockpaste-libs` alongside the executable.

## Code map

The application and vault live in `crates/`. The release builder lives in `tools/`. The [screenshot renderer](../tools/windows/store_screenshots.rs) and [MSIX checks](../tools/windows/msix_tests.rs) are opt-in Windows test modules in `tools/windows/`. They use private application internals only when compiling tests with `--features store-tools`. They are excluded from regular tests and shipping binaries.

- [tockpaste-core](../crates/tockpaste-core/src) contains the platform-independent logic. Start in `record.rs` for record validation, search, TOTP, and URI import, `migration.rs` for Google Authenticator exports, or `storage.rs` for encryption, file locking, backups, and password changes.
- [tockpaste-app](../crates/tockpaste-app/src) owns the desktop interface. `main.rs` configures eframe, `app.rs` coordinates application state and window events, and `views.rs` and `views/` render the UI. Window behavior lives in `window.rs` and `window/`.
- [Application logic](../crates/tockpaste-app/src/app) groups background vault operations and Windows Hello in `jobs.rs`, record editing and import merging in `records.rs`, and quick panel sessions, code reveals, copying, and toast notifications in `quick.rs`.
- [Platform integration](../crates/tockpaste-app/src/platform) connects desktop events to the app. Windows has separate event loop, shortcut, and tray modules. On Linux, `x11.rs` handles keyboard grabs, `portal.rs` handles Wayland shortcuts, `tray.rs` serves the menu, and `quick.rs` handles `--quick` over D-Bus.
- The [QR tab](../crates/tockpaste-app/src/views/qr.rs) handles file drops, browsing, camera controls and import review. [Camera capture](../crates/tockpaste-app/src/camera.rs) and [QR import](../crates/tockpaste-app/src/qr_import.rs) feed decoded records into the core. [Windows Hello](../crates/tockpaste-app/src/system_unlock.rs) handles device-specific unlock.
- [Preferences](../crates/tockpaste-app/src/preferences.rs), [localization](../crates/tockpaste-app/src/locale.rs), and [palettes](../crates/tockpaste-app/src/palette.rs) control app settings and appearance.

Read the [architecture](architecture.md) for platform boundaries, the [user guide](product.md) for expected behavior, [vault and security](security.md) for the file format and threat model, and the [roadmap](roadmap.md) for planned work and acceptance criteria.

## Development workflow

1. Check `git status --short` before editing. Keep unrelated changes out of the commit.
2. Keep vault and TOTP logic independent of the window system. Put platform-specific dependencies in the matching `target` section of the [app manifest](../crates/tockpaste-app/Cargo.toml). Keep expensive work off the UI thread and request a repaint when a background event arrives.
3. Add a regression test for the behavior you change. Use fixed timestamps for TOTP and synthetic inputs for vaults and imports. Test both successful operations and cancellation or failure.
4. Update the relevant guide and add user-visible changes under **Unreleased** in the [changelog](../CHANGELOG.md). Write code, comments, documentation, and release notes in English. Keep translated UI strings in the locale catalogs.
5. Run the [checks](#automated-checks) and exercise affected desktop features. Record the OS, session type, test results, and anything you could not verify.

### Dependencies and licenses

Keep `Cargo.lock` under version control. After changing a manifest, run `cargo check --workspace` and review the lockfile diff. Use `--locked` for routine builds and tests. Inspect the dependency tree and enabled features before adding a new dependency.

Run the same dependency check as CI before release:

```sh
cargo install cargo-deny --version 0.20.2 --locked
python3 -B tools/check-dependencies.py
```

Vulnerability advisories, unsoundness notices, yanked versions and new maintenance notices block the release. The [dependency check](../tools/check-dependencies.py) prints each existing maintenance notice and matches the exact advisory ID, crate and version. The three remaining notices concern Linux D-Bus packages (`zbus_names`, `zvariant` and `zvariant_derive`). Use `cargo tree --target x86_64-unknown-linux-gnu -i zbus` to check the portal, tray and AT-SPI consumers together. A direct upgrade alone would leave zbus 5 in the graph. Recheck shortcuts, file dialogs, tray activation and accessibility when migrating. Use `--offline` only for local checks against an existing advisory database.

On macOS, `cargo tree --locked --target aarch64-apple-darwin -i block@0.1.6` traces the future-incompatibility warning for an uninhabited static to the camera bindings and their Cocoa and Metal dependencies. Recheck the entire tree when changing the camera backend. The newer `block2` package can coexist with `block` and does not replace these dependency edges.

Enable only the features the app uses. For changes to the GUI stack, compare release binary size, quick panel startup time, and memory use. Record new system requirements and check startup on a clean installation of the target OS.

```sh
cargo tree -p tockpaste-app -e normal,build
cargo tree -p tockpaste-app -e features
python tools/collect-licenses.py
cargo test --locked -p tockpaste-app embedded_catalog_matches_runtime_dependencies
```

The [license generator](../tools/collect-licenses.py) reads Cargo metadata for all three targets and writes the [embedded catalog](../crates/tockpaste-app/src/views/licenses/catalog.rs). Regenerate it when runtime dependencies change. Review new license terms and bundled notices if the generator reports an unknown license. Make any necessary changes in the generator and rerun it. Commit the generated catalog with the dependency change.

## Assets and translations

Local Cargo builds and Rust tests do not require Python. CI uses Python for dependency policy and Store preparation tests. The maintenance scripts also regenerate the checked-in license catalog and font subsets or prepare the public Store listing from existing screenshots.

- **Text.** Use the [English catalog](../crates/tockpaste-app/locales/en.json) as the reference. Keep keys and named placeholders consistent across [built-in locales](../crates/tockpaste-app/locales). Check long labels, language switching, and fallback to English. See [custom translations](../README.md#languages) for external catalogs.
- **Fonts.** When the Chinese, Japanese, or Korean text needs new glyphs, follow the source font instructions in [subset-fonts.py](../tools/subset-fonts.py). Place the three Noto Sans source fonts under `target/`, install Python’s `fonttools` package, and run `python tools/subset-fonts.py`. Check font coverage with `cargo test --locked -p tockpaste-app bundled_fonts_cover_every_builtin_translation`.
- **Icons.** Edit the [source SVG](../crates/tockpaste-app/assets/tockpaste.svg) or the palette definitions in [render-icons.ps1](../tools/render-icons.ps1). With Inkscape installed, run `pwsh -File ./tools/render-icons.ps1`. Use `-Inkscape` for a custom executable path or `-Scheme tockpaste-orbit` to rebuild one variant. The executable embeds the ICO files. The app and its Windows taskbar and tray icons use scaled PNGs. If the corner radius or rim changes, update the thumbnail geometry in [palette.rs](../crates/tockpaste-app/src/palette.rs). Check all palettes against light and dark backgrounds at multiple display scales.
- **Screenshots.** Capture [light](screenshots/light.png) and [dark](screenshots/dark.png) views of the same sample vault in English. Keep account data fictional and codes masked. Check both images in the [README](../README.md).

## Testing

### Automated checks

```sh
cargo fmt --all -- --check
cargo check --locked --workspace
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
git diff --check
```

For a faster loop, use `cargo test --locked -p tockpaste-core` for vault and TOTP changes, or `cargo test --locked -p tockpaste-app quick_tests` for quick panel behavior. Run the full workspace before a release. Some platform tests compile only on the matching OS.

### Measuring record saves

Use a release build and a temporary vault with 20,000 synthetic records. Alternate a synchronous `Vault::edit_record` control with an edit through `TockPaste::save_record`, changing a single title each time. After five warm-up pairs, measure 100 pairs with `Instant`. Count dispatch and the time spent inside each `finish_job` call toward UI work. Measure wall time separately until the draft closes. Report the median and p95 of both, verify the saved title after reopening and check that cancelling an edit leaves the file unchanged. A 60 Hz frame interval is 16.67 ms. Use a presentation trace to check actual dropped frames.

### Desktop checks

Use a disposable vault with synthetic records. Keep real vaults, passwords, setup links, QR exports, and generated codes out of screenshots, logs, test fixtures, and issue reports. On Linux you can isolate preferences and the default vault for a single run.

```sh
XDG_DATA_HOME="$(mktemp -d)" cargo run --locked -p tockpaste-app
```

- **Vault.** Create, lock, reopen, change the master password, and restore a backup from a duplicate. Check wrong passwords, cancellation, external file changes, and both unlock modes. Verify that a vault saved on one platform opens on the others.
- **Codes.** Check six and eight digits, leading zeros and copying near a rollover. Test all three visibility modes. Enable per-code unlocking with **Always show** selected. Verify that the setting changes to **Show on click**, a canceled unlock leaves the digits hidden and a successful reveal expires at rollover without changing the clipboard.
- **Import.** Try manual entry, setup links and multipart Google Authenticator exports. Browse for images and drop multiple PNG or JPEG files onto the QR tab. Check that dropping files onto live video stops the camera and processes images in order. Test invalid parameters and duplicates.
- **Interface.** Check both themes, palette updates, the minimum window size and keyboard navigation. Check the right edge of drop-downs with short and long labels. Hold the mouse button on a record, then release it and try reordering with the handle. Confirm that countdown rings stay in place at 10 → 9 and 100 → 99 seconds.
- **Windows Sandbox.** Check that the first visible frame contains the UI. Open the quick panel with Ctrl+Alt+Y and place the two windows side by side. Move the pointer back and forth over controls in each window, then stop for several seconds. Both windows should retain their content throughout. Repeat after hiding and restoring the main window from the tray.
- **Windows.** Test shortcut capture, conflicts, tray visibility, second launch, Windows Hello with master password fallback, and session locking. Right-click the tray icon after hiding the main window and after a background launch. The menu should take focus while the main window stays hidden. Copy different text before the cleanup timer fires and verify that it survives. Run the interactive tray test from a desktop session with `cargo test --locked -p tockpaste-app native_tray_visibility_roundtrip -- --ignored`.
- **macOS.** Open the packaged app on Apple Silicon. Check Control + Option + Y, shortcut reassignment, menu bar actions, Dock visibility, file dialogs, clipboard behavior, the camera permission prompt, and cancellation.

Opt-in tests use real devices or an interactive desktop. Run each separately in an appropriate test session:

```sh
cargo test --locked -p tockpaste-app physical_camera_frame -- --ignored --nocapture
cargo test --locked -p tockpaste-app interactive_hello_unlock -- --ignored --nocapture
cargo test --locked -p tockpaste-app interactive_session_lock -- --ignored --nocapture
```

The camera test reads one frame in memory from index 0. Set `TOCKPASTE_CAMERA_INDEX` to test another device. The two Windows tests use temporary vaults. Confirm the system verification prompt for the first one. For the second, lock the workstation manually within three minutes. The test only observes the Windows notification.

The Linux tests `budgie_session_integration` and `isolated_labwc_shortcut_and_login_roundtrip` modify desktop settings. Use a disposable session with a temporary XDG profile, its own D-Bus session and `GSETTINGS_BACKEND=keyfile`.

### Linux desktop testing

Check the session with `echo "$XDG_SESSION_TYPE"`. In a Wayland session both `DISPLAY` and `WAYLAND_DISPLAY` may be present. The window backend and the system shortcut provider are separate choices.

1. **X11.** Switch to another app and press `Ctrl+Alt+Y` with a fresh profile. Rebind the shortcut, restart, and try it with Num Lock and Caps Lock enabled. Attempt to register an occupied shortcut and confirm that the previous binding still works.
2. **Wayland.** Test with and without `libxkbcommon-x11-0`. The app should use native Wayland when XWayland lacks the keyboard library. On an X11-only system, a missing library should produce an actionable startup error. Check `ldconfig -p | grep xkbcommon` when diagnosing a launch failure.
3. **Global shortcuts.** Confirm the binding offered by the desktop and test it from another native Wayland app. If GNOME or Budgie does not grant a binding, record a shortcut in TockPaste and verify that it survives a restart. Check that unrelated custom bindings remain intact. Test `/full/path/to/tockpaste --quick` separately. It should open the running app’s panel.
4. **Tray.** Use a desktop with StatusNotifierItem or AppIndicator support. Close the main window, open the quick panel from the tray, dismiss it with Esc, then restore the main window. Check **Lock** with an unlocked test vault and **Quit** with the window in the background.
5. **Window lifecycle.** Test with the main window covered or minimized. Open **Settings** and **Open TockPaste** from the tray and check that the dock icon appears with the main window. On X11 and XWayland, closing to the tray removes the icon. Opening the quick panel alone should leave it hidden. Native Wayland uses minimization.

6. **Hidden tray icon.** Turn the icon off, unlock a test vault in session mode, and close the main window. Check that the process stays alive and the shortcut opens directly to search. Start TockPaste normally again and verify that it restores the same window. Choose **Quit** in the vault menu, then run `tockpaste --quick` and check that only the quick panel prompts for an unlock. Repeat with per-request access enabled.

WSL with Xvfb and a private D-Bus session is useful for repeatable X11 and menu tests. Check the real tray, compositor permissions, and focus behavior on a desktop or in a VM. A simulated portal can verify signal handling but cannot confirm that a desktop grants the shortcut.

#### Desktop-specific checks

- In Plasma, start the unpacked executable directly. The portal should identify TockPaste by name and offer Ctrl+Alt+Y. Approve it, restart the app and test with the main window closed.
- In GNOME, Cinnamon or Budgie, check the desktop shortcut after moving the executable. If the previous target is missing, click **Set shortcut** to reconnect the existing combination. The app must leave other shortcuts intact.
- MATE's notification area needs StatusNotifierItem support. Check `gsettings get org.mate.panel enable-sni-support` if no watcher appears. Bare Openbox and labwc sessions need a separate panel to provide a tray and task list.
- On X11 without a compositor, check for a solid window border. After an invalid password attempt, unlock and open the advanced record form. The last row should fit without scrolling at the default size.

On labwc, an external panel may list utility windows even with the X11 skip-taskbar hint. To exclude TockPaste's secondary windows, add this rule inside the existing `<windowRules>` element of the active `rc.xml` and run `labwc --reconfigure`.

```xml
<windowRule identifier="io.github.Bobsans.TockPaste" title="TockPaste · *" skipTaskbar="yes" skipWindowSwitcher="yes"/>
```

In standalone labwc or Xfce Wayland with labwc, **Set shortcut** writes a binding inside `<keyboard>` and asks labwc to reload it. Check the installed executable path and try an unused combination. The default configuration directories are `~/.config/labwc/` and `~/.config/xfce4/labwc/` respectively. Budgie uses its own shortcut bridge. A binding for Ctrl+Alt+Y looks like this.

```xml
<keybind key="C-A-y">
  <action name="Execute" command="&quot;/absolute/path/to/tockpaste&quot; --quick"/>
</keybind>
```

When updating `ksni`, test **Close → tray → Settings** on Ubuntu. Check both the window and the dock icon. AppIndicator can leave a launch animation running when a tray implementation accepts an activation token but the toolkit never consumes it. Verify the app name and icon in the dock as well. The Wayland app ID, X11 window class, and desktop file must identify the same application.

## Release process

### Documentation and download links

- Keep the README, developer and user guides, changelog, screenshots, and all GitHub release descriptions in English.
- **Do not add download tables to the README, CHANGELOG, or GitHub release notes.** The README’s download link should point to [GitHub Releases](https://github.com/Bobsans/TockPaste/releases). GitHub already lists the platform archives under **Assets**. Avoid direct links to versioned archives in these documents.
- Describe changes from the user’s perspective. Mention platform requirements, fallback behavior, and relevant limitations. Keep historical entries accurate for the versions they describe.
- The release workflow extracts the body of the matching version section from [CHANGELOG.md](../CHANGELOG.md). Editing the file after publication does not update GitHub automatically. For a correction, update the corresponding release description as well. Leave its tag and archives intact.

### Prepare and publish

1. Review the working tree and the latest published version. Move the relevant **Unreleased** entries into a dated section such as `## [0.4.0] — 2026-12-12`. Keep **Unreleased** at the top. The workflow expects a nonempty section and a version without a leading `v` in the heading.
2. Set `workspace.package.version` in [Cargo.toml](../Cargo.toml). Run `cargo check --workspace` to refresh all workspace package versions in `Cargo.lock`, including the private release builder. Check the package list with `cargo metadata --locked --no-deps --format-version 1`. Verify that the version, changelog heading, and intended tag agree.
3. Run the automated checks and applicable desktop checks. Review the diff, stage only the intended files, commit, and push the release commit to `main`.
4. Create an annotated tag on that commit and push it. Replace `X.Y.Z` with the new version. A suffix such as `-rc.1` marks a prerelease.

```sh
git tag -a vX.Y.Z -m "TockPaste vX.Y.Z"
git push origin vX.Y.Z
```

### Verify publication

[GitHub Actions](../.github/workflows/ci.yml) tests and builds all three targets for pull requests, pushes to `main`, and `v*` tags. Only a newly created version tag triggers public release archives and GitHub publication. Check the run for the tag as well as the one for `main`.

- Wait for all platform jobs and **Publish GitHub release** to succeed. If a job fails, inspect the failing step and its logs before retrying.
- Open the [release](https://github.com/Bobsans/TockPaste/releases). Verify its title, tag, release status, and description against the corresponding changelog section.
- Verify that all three archives download, match their published SHA-256 digests, and contain the expected files. The Windows ZIP contains `tockpaste.exe` and `LICENSE`. The Linux tarball contains executable `tockpaste`, `tockpaste-libs/`, and `LICENSE`. The macOS ZIP contains `TockPaste.app` with its executable, `Info.plist`, code signature, and `Contents/Resources/LICENSE`.
- Check the README’s Releases link and confirm that the working tree is clean.
