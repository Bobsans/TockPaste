# Cross-platform architecture

## Rust workspace

The [workspace](../Cargo.toml) contains three packages that share a version. The default members are `tockpaste-core` and `tockpaste-app`. Run `cargo test --locked --workspace` to include the release builder. The core runs its tests without a window system.

| Package | Responsibilities |
| --- | --- |
| `tockpaste-core` | Record validation, Base32, OTP URI and Google export parsing, search, TOTP calculation at a supplied time, encryption and vault storage |
| `tockpaste-app` | Desktop UI, settings, unlock sessions, QR decoding, code selection, timing and clipboard operations. The platform modules integrate with Windows, Linux and macOS |
| `tockpaste-build` | Private host tool in [tools](../tools/build-release.rs). The `cargo build-release` alias invokes it to build the target executable, remap paths and check the resulting binary |

[Record](../crates/tockpaste-core/src/record.rs) calculates the code and seconds remaining for a given timestamp. The [main view](../crates/tockpaste-app/src/views.rs) uses the same timestamp for the visible digits and the countdown. Both record lists show the remaining time without generating codes for every row.

The [quick panel](../crates/tockpaste-app/src/app/quick.rs) handles separate unlocks for copying and revealing codes. It checks that the requested record still matches the selection and exists in the freshly unlocked vault. A protected reveal stores the record index and current TOTP time step in memory. A copy request with fewer than three seconds left waits for the next period. Platform code handles copying and, on Windows, conditional clipboard cleanup.

The Windows module registers the global shortcut, manages the tray icon, reports session locks, and handles the clipboard. The app follows the host system’s conventions for its data directory. The core reads the same vault format on every platform and saves through a temporary file in the destination directory. Platform-specific dependencies live in the appropriate `target` sections of `Cargo.toml`.

Record edits, imports, deletions and reordering share a read-only snapshot with a worker. It builds the proposed order from references, encrypts the data, releases the snapshot and key, then writes and flushes an encrypted temporary file. The main event loop checks the snapshot identity and key version, takes the write locks and compares the current file before replacing it. The list and selection change only after publication. A failed save keeps the draft available for retry. Cancellation or locking drops the result channel, so a late worker cannot publish its file.

## Interface and dependencies

The native interface uses `egui` with `eframe` and `accesskit` for accessibility. Windows uses `wgpu` with Direct3D 12 and a DirectComposition surface per window. Linux and macOS use `glow`. On Windows, the event loop waits for input or repaint requests while idle. Countdowns request a repaint at the next second boundary. Shortcut events, tray actions, and completed background tasks request their own repaints. See the [eframe documentation](https://docs.rs/eframe/latest/eframe/) and [Cargo features](https://docs.rs/crate/eframe/latest/features).

- **Core.** The cryptography and TOTP dependencies are `argon2`, `aes-gcm`, `getrandom`, `zeroize`, and `totp-rs`. The app reads QR codes from files and cameras.
- **Windows.** Win32 APIs handle global shortcuts, session events, the tray icon, and the clipboard. The [tray integration](../crates/tockpaste-app/src/platform/windows_tray.rs) and the interface use the same filtered hourglass artwork. The app creates separate window and taskbar icons for the current DPI. A native redraw can open the themed tray menu while the main window stays hidden. High contrast mode uses the native menu. See [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw).
- **Linux.** `ksni` registers the tray icon and menu over D-Bus. If the tray service disappears, the app restores the hidden window. On X11, `x11rb` registers the shortcut with `GrabKey`. In a Wayland session, `ashpd` requests a shortcut through GlobalShortcuts even if the windows use XWayland. When the portal does not grant a binding, GNOME and Budgie users can record one through their desktop's custom keybindings. The `tockpaste --quick` command uses the D-Bus session bus to open the quick panel.
- **macOS.** AppKit provides the menu bar item and Dock visibility. The `global-hotkey` crate registers the shortcut. Both sources dispatch commands to the main window.
- **Linux launch requests.** The running instance owns the session bus name `io.github.Bobsans.TockPaste`. A normal launch calls `ShowMainWindow`, while `--quick` calls `ShowQuickPanel`. If there is no running instance, `--quick` uses the quick panel’s own unlock flow. With the icon explicitly disabled, the launcher or an active native shortcut lets the main window close without ending the session.
- **Storage.** The core uses synchronous file operations. The app derives the key on a worker thread to keep the interface responsive.

See the [developer guide](development.md) for build targets, dependency management, generated assets, desktop tests, and the release process.

## Platform support

| Platform | Current features | Planned work |
| --- | --- | --- |
| Windows 11 | System tray, global shortcut, clipboard, and Windows Hello unlock | Evaluate automatic entry through Win32 after verifying the original input field |
| macOS | Global shortcut, menu bar icon, search, and copying | Verify shortcut conflicts and Dock behavior on Apple Silicon |
| Linux with X11 | Clipboard, configurable global shortcut, system tray, and window hiding with an active tray icon | Test focus and tray behavior across desktops |
| Linux with Wayland | Clipboard, system shortcut where the GlobalShortcuts portal is available, and system tray. Closing to the tray hides the window under XWayland or minimizes it on native Wayland | Test shortcut configuration and window restoration across desktops |

Users paste codes manually on every platform. Before implementing automatic entry, we need to verify focus restoration, field identity, and permission to send events. See [macOS event posting permission](https://developer.apple.com/documentation/coregraphics/cgrequestposteventaccess()), [GlobalShortcuts on Linux](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html), and [RemoteDesktop on Linux](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html).
