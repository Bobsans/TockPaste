# Cross-platform architecture

## Rust workspace

The workspace contains two packages. The core runs its tests without a window system. The application provides the shared interface and integrates with the host operating system.

| Package | Responsibilities |
| --- | --- |
| `tockpaste-core` | Record model, Base32 and `otpauth://` import, search, TOTP, encryption, vault file I/O, and rules for issuing codes. Tests can pass a fixed time to the code generator |
| `tockpaste-app` | Settings, quick panel, and clipboard operations. The `platform::windows` and `platform::linux` modules handle desktop integration. Linux and macOS share a clipboard implementation |

The Windows module registers the global shortcut, manages the tray icon, reports session locks, and handles the clipboard. The app follows the host system’s conventions for its data directory. The core reads the same vault format on every platform and saves through a temporary file in the destination directory. Platform-specific dependencies live in the appropriate `target` sections of `Cargo.toml`.

## Interface and dependencies

The native interface uses `egui` with `eframe`, the `glow` renderer, and `accesskit` for accessibility. On Windows, the event loop waits for input or repaint requests while idle. Countdowns request a repaint at the next second boundary. Shortcut events, tray actions, and completed background tasks request their own repaints. See the [eframe documentation](https://docs.rs/eframe/latest/eframe/) and [Cargo features](https://docs.rs/crate/eframe/latest/features).

- **Core.** The cryptography and TOTP dependencies are `argon2`, `aes-gcm`, `getrandom`, `zeroize`, and `totp-rs`. The app reads QR codes from files and cameras.
- **Windows.** Win32 APIs handle global shortcuts, session events, the tray icon, and the clipboard. See [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw).
- **Linux.** `ksni` registers the tray icon and menu over D-Bus. If the tray service disappears, the app restores the hidden window. On X11, `x11rb` registers the shortcut with `GrabKey`. In a Wayland session, `ashpd` requests a shortcut through GlobalShortcuts even if the windows use XWayland. The `tockpaste --quick` command uses the D-Bus session bus to open the quick panel.
- **Storage.** The core uses synchronous file operations. The app derives the key on a worker thread to keep the interface responsive.
- **Builds.** We commit `Cargo.lock` and enable the required dependency features explicitly. When evaluating a GUI, we measure binary size, panel startup time, and memory use. Inspect direct and transitive dependencies with `cargo tree -e normal,build` and trace feature activation with `cargo tree -e features`. Record system requirements for each build and test startup on a clean installation of the target OS.

## Platform support

| Platform | Current features | Planned work |
| --- | --- | --- |
| Windows 11 | System tray, global shortcut, clipboard, and Windows Hello unlock | Evaluate automatic entry through Win32 after verifying the original input field |
| macOS | Search and copy from the main window | Add a menu bar icon. Automatic entry depends on event permissions and field verification |
| Linux with X11 | Clipboard, configurable global shortcut, system tray, and window hiding with an active tray icon | Test focus and tray behavior across desktops |
| Linux with Wayland | Clipboard, system shortcut where the GlobalShortcuts portal is available, and system tray. Closing to the tray hides the window under XWayland or minimizes it on native Wayland | Test shortcut configuration and window restoration across desktops |

Users paste codes manually on every platform. Before implementing automatic entry, we need to verify focus restoration, field identity, and permission to send events. See [macOS event posting permission](https://developer.apple.com/documentation/coregraphics/cgrequestposteventaccess()), [GlobalShortcuts on Linux](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html), and [RemoteDesktop on Linux](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html).
