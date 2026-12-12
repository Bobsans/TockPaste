# Changelog

## [Unreleased]

## [0.4.0] — 2026-12-12

TockPaste now supports global shortcuts and the system tray on Linux. Open the quick panel from another app, find an account, and press **Enter** to copy its code. Paste the code into the site yourself.

### Download

| Platform | Archive | After extracting |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.4.0/tockpaste-v0.4.0-windows-x64.zip) | Run `tockpaste.exe` |
| Linux x64 | [TAR.GZ](https://github.com/Bobsans/TockPaste/releases/download/v0.4.0/tockpaste-v0.4.0-linux-x64.tar.gz) | Run `./tockpaste` from the application directory |
| macOS on Apple Silicon | [ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.4.0/tockpaste-v0.4.0-macos-arm64.zip) | Open `TockPaste.app` |

### Linux desktop integration

- **X11.** Press **Ctrl+Alt+O** to open the quick panel. Record a different shortcut in **Settings → Application → Quick access**. If the new shortcut is already taken, the previous one stays active.
- **Wayland.** Confirm the shortcut in the system dialog. If your desktop lacks the GlobalShortcuts portal, assign a custom shortcut to `/full/path/to/tockpaste --quick` in your desktop settings.
- **System tray.** On desktops with StatusNotifierItem or AppIndicator support, use the tray menu to open TockPaste or the quick panel, lock an unlocked vault, view app information, or quit.
- **Background operation.** With an active tray icon, closing the main window hides it on X11 and XWayland or minimizes it on native Wayland. If the tray service disappears, TockPaste restores the hidden window. If the icon is disabled or the tray is unavailable, closing the window exits the app.

### Documentation

The README, screenshots, guides, changelog, and release notes are now in English. The app still offers all 15 interface languages.

## [0.3.1] — 2026-12-12

This was the first release to include Linux and macOS downloads alongside Windows. It introduced account cards, five color palettes, and ten additional languages. Vaults from 0.2.0 open without conversion.

### Download

| Platform | Archive | After extracting |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.3.1/tockpaste-v0.3.1-windows-x64.zip) | Run `tockpaste.exe` |
| Linux x64 | [TAR.GZ](https://github.com/Bobsans/TockPaste/releases/download/v0.3.1/tockpaste-v0.3.1-linux-x64.tar.gz) | Run `./tockpaste` from the application directory |
| macOS on Apple Silicon | [ZIP](https://github.com/Bobsans/TockPaste/releases/download/v0.3.1/tockpaste-v0.3.1-macos-arm64.zip) | Open `TockPaste.app` |

In this version, only Windows supports the global shortcut, system tray, and Windows Hello. On all three platforms, click the magnifying glass in the title bar to open the quick panel.

### Added

- Choose Sand, Orbit, Layers, Spark, or Graphite in Settings. Each palette changes the hourglass icon and works with both light and dark themes.
- On Windows, you can hide the tray icon and keep using the global shortcut. You can also adjust window transparency on systems that support Acrylic.
- The interface now supports 15 languages. The ten new translations are Belarusian, Brazilian Portuguese, French, Italian, Japanese, Korean, Simplified Chinese, Spanish, Turkish, and Ukrainian.
- In **About → Licenses**, search by component name or license and read the full text offline.

### Changed

- Search and the account list moved to the left. The selected record and its actions appear on the right. The card masks the code and the copy button shows a checkmark after copying.
- The add record dialog keeps its width when you switch import methods or expand advanced TOTP settings.
- On Windows, the copy confirmation appears at the bottom of the screen on the monitor with the pointer. The updated tray menu supports the arrow keys, Enter, and Esc.

## [0.2.0] — 2026-12-12

### Added

- Each record in the main window and quick panel shows the seconds until the next code. A ring shows how much of the current period remains.
- Added German, Kazakh, and Polish translations. **Auto** selects the first supported language in the system’s language preferences.

### Changed

- The vault filename menu now groups the actions for opening a vault, creating one, and saving a backup. The copy, edit, and delete buttons now have icons and tooltips.
- On Windows, the copy confirmation appears near the pointer and passes clicks to the window underneath. The tray icon respects Windows display scaling.
- On Windows, the app waits for system events while in the background. Record lists reuse search results, and the camera preview respects window scaling.

### Fixed

- When you navigate a long list with the keyboard, the quick panel keeps the selected record in view.

## [0.1.0] — 2026-12-11

- Initial release for Windows 11 x64 with a global shortcut, record search, TOTP code copying, and system tray support.
- Store records in a local encrypted vault with a master password, optional Windows Hello unlock, and backup export.
- Add records manually, paste a setup link, or scan a QR code from a file or camera. Import multiple accounts from Google Authenticator.
- Choose English or Russian, or add your own translation.

[Full changelog](https://github.com/Bobsans/TockPaste/commits/v0.1.0)
