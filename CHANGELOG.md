# Changelog

## [Unreleased]

## [1.1.0] — 2026-12-18

### Added

- Choose **Always hide**, **Show on click**, or **Always show** under **Settings → Security → Code visibility**. Codes stay hidden by default. If you require a password for every code, the eye button reveals only the current code after a separate unlock. Continuous display is unavailable in this mode.
- Drop one or more PNG or JPEG files onto the **QR code** tab. You can also click the same area to browse or turn on the camera for a live preview.

### Changed

- TockPaste prepares record changes in the background. You can cancel a pending edit, import, deletion or reorder before it is saved.
- Record highlights now stay visible while you press the mouse button. The selection indicator animates when you change records, and the countdown rings stay aligned as the numbers change.
- Drop-down arrows stay at the right edge of each field. Title bar actions use the same borderless highlight as the window controls.

### Fixed

- Filtering a scrolled quick panel brings the selected result back into view.
- When you switch cameras and return to the same device, the preview ignores old frames and errors. On macOS, camera capture now keeps its connection to the preview alive throughout the session.
- Import rejects setup links with invalid UTF-8 in the issuer or other query parameters.
- Windows copy notifications respect the system animation setting. Locking a vault cancels pending Windows Hello setup before the binding is saved.
- On Windows, the tray menu opens even when the main window is hidden or the app started in the background.
- Small hourglass icons have smoother edges in the app, on the Windows taskbar and in the Windows notification area.

## [1.0.0] — 2026-12-14

This is the first stable release of TockPaste for Windows, Linux, and macOS. Existing vaults open with your current master password. No conversion or reimport is needed.

### Settings and updates

- Settings now has four sections — Quick access, Interface, Security, and About. Find version information and licenses in **Settings → About**.
- The portable app checks GitHub Releases for updates in the background. You can turn off automatic checks or check manually in **Settings → About**. You choose when to download an update. Microsoft Store installations use Store updates exclusively.
- TockPaste keeps readable settings if one value is incompatible, backs up damaged preferences before replacing them, and warns you if it cannot save changes.

### Vaults and QR import

- TockPaste no longer copies every secret in the vault when you edit, reorder, or import entries. If a save fails, you can retry without losing your edits.
- TockPaste rejects invalid TOTP records when opening a vault and recognizes more blurred QR images.
- On Linux and macOS, TockPaste now asks the filesystem to confirm the vault directory update after saving and warns you if confirmation fails.

### Desktop fixes

- Fixed a Windows issue that could leave an expired code on the clipboard. TockPaste preserves any newer text you copy.
- Fixed a gray flash at startup and flickering or blank windows when the quick panel is open in Windows Sandbox. The portable Windows executable now shows its version in **Properties → Details**.
- Added support for older Budgie installations that use the GNOME settings daemon.

Building from source now requires Rust 1.92 or newer. The desktop interface uses eframe 0.34, including its font renderer for the native Windows tray menu.

## [0.6.0] — 2026-12-13

TockPaste can now start in the background when you sign in to Windows, Linux, or macOS. Turn on **Settings → Application → Start in the background at login**. The option is off by default.

- Your vault stays locked at login. TockPaste waits until you open the vault or the quick panel before asking for your master password or Windows Hello.
- Use your usual shortcut to open the quick panel directly. You can also open Settings from the tray or menu bar without unlocking the vault.
- On Wayland, TockPaste defers requests for a new global shortcut until you choose to set one in Settings.

If you move TockPaste to another folder, turn on the option again from the new location.

## [0.5.0] — 2026-12-13

TockPaste now supports a global shortcut and a menu bar icon on macOS. New profiles use **Ctrl+Alt+Y** on Windows and Linux or **Control+Option+Y** on macOS to open the quick panel. Existing profiles keep their saved shortcuts.

### Quick access

- Open **Settings** directly from the Windows or Linux tray menu or the new macOS menu bar icon.
- On macOS, use the menu bar to open the quick panel, lock the vault, or quit. With the icon enabled, closing the main window removes TockPaste from the Dock and keeps it running.
- On Linux, running `tockpaste --quick` opens the quick panel directly. If the vault is locked, the panel asks for the master password.
- On Linux, turning off the tray icon keeps the session alive after you close the main window as long as TockPaste can receive launch requests or a shortcut. Launch TockPaste again to restore the main window. Choose **Quit** from the vault menu to exit.

### Linux desktop integration

- Plasma can now identify TockPaste when requesting a global shortcut. Cinnamon Wayland and labwc sessions can set a shortcut in TockPaste when the desktop has no shortcut portal.
- TockPaste can copy codes in Wayland-only sessions without an X11 clipboard.
- On GNOME and Budgie, record a shortcut in TockPaste when the desktop portal cannot assign one. The app now registers its launcher and icon for the dock.
- Linux windows have rounded corners and shadows. The tray icon has smoother edges, and the quick panel draws its navigation arrows independently of the installed fonts.
- The Linux archive includes the keyboard libraries for XWayland. With an active tray icon, closing the main window on X11 or XWayland removes it from the dock. Opening the quick panel keeps it out of the dock.
- **Open TockPaste** and **Settings** restore the main window from the tray, including on native Wayland.

### Fixes and performance

- Importing only duplicates no longer copies the entire record list into memory a second time.
- Fixed unnecessary scrolling in record forms after a password validation error. Linux copy notifications now account for space reserved by desktop panels.
- Fixed generic taskbar icons in Budgie, extra task buttons during copying on MATE and Xfce, and black window margins on desktops without compositing.
- Fixed a delay before the dock icon appeared after opening Settings from the Ubuntu tray.
- On Linux, TockPaste now falls back to native Wayland if the X11 keyboard library is missing. On X11-only desktops, the startup message identifies the missing package.
- Fixed a freeze when opening the quick panel on Wayland while the main window was covered.

## [0.4.0] — 2026-12-12

TockPaste now supports global shortcuts and the system tray on Linux. Open the quick panel from another app, find an account, and press **Enter** to copy its code. Paste the code into the site yourself.

### Linux desktop integration

- **X11.** Press **Ctrl+Alt+O** to open the quick panel. Record a different shortcut in **Settings → Application → Quick access**. If the new shortcut is already taken, the previous one stays active.
- **Wayland.** Confirm the shortcut in the system dialog. If your desktop lacks the GlobalShortcuts portal, assign a custom shortcut to `/full/path/to/tockpaste --quick` in your desktop settings.
- **System tray.** On desktops with StatusNotifierItem or AppIndicator support, use the tray menu to open TockPaste or the quick panel, lock an unlocked vault, view app information, or quit.
- **Background operation.** With an active tray icon, closing the main window hides it on X11 and XWayland or minimizes it on native Wayland. If the tray service disappears, TockPaste restores the hidden window. If the icon is disabled or the tray is unavailable, closing the window exits the app.

### Documentation

The README, screenshots, guides, changelog, and release notes are now in English. The app still offers all 15 interface languages.

## [0.3.1] — 2026-12-12

This was the first release to include Linux and macOS downloads alongside Windows. It introduced account cards, five color palettes, and ten additional languages. Vaults from 0.2.0 open without conversion.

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
