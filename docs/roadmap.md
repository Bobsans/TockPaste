# Roadmap

## Current status

Windows 11 x64 releases include a global shortcut, system tray support, a local vault, and Windows Hello. Linux supports a global shortcut and tray integration where the desktop provides the required services. On all platforms, confirming a selection copies a fresh TOTP code to the clipboard. The user pastes the code manually. See the [changelog](../CHANGELOG.md) and [cross-platform architecture](architecture.md).

## Proposed automatic entry experiment on Windows

Before implementing automatic entry, test with dummy digits in Notepad and a browser. Verify that the quick panel opens over ordinary applications, accepts search input, and reliably returns focus to the exact field that was active before the panel opened.

1. When the shortcut registered through [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) fires, identify the destination window and active field before opening the panel.
2. Evaluate [GetGUIThreadInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo) for native fields and UI Automation for browsers, where several fields can share one Win32 window.
3. After the panel closes, verify the active window and field again. Send test digits through [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput) only after confirming the destination and waiting for the user to release all modifiers.
4. Offer manual copying if Windows denies [SetForegroundWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow), the target process’s integrity level blocks input, or the field cannot be identified reliably. The return value of `SendInput` reports how many events entered the system input stream.

## First release milestones

| Milestone | Outcome |
| --- | --- |
| 1. Windows panel | Shared Rust window prototype, tray icon, global shortcut, search focus, navigation, and code copying |
| 2. Records and TOTP | GUI-independent core, record creation, editing and deletion, Base32, URI and QR import, and fresh code generation |
| 3. Vault | Shared file format, both master password modes, locking, password changes, backup export and restore |
| 4. Windows build | Shortcut configuration, light and dark themes, Windows x64 tests in CI, and a ZIP archive on GitHub Releases |

## Possible next steps

HOTP, cloud sync, and a browser extension remain possible directions.

On macOS, verify shortcut registration and menu bar behavior on Apple Silicon. On Linux, test the tray, quick panel, and window restoration across desktops in separate X11 and Wayland sessions. Automatic entry depends on what each environment supports.

## Acceptance criteria

- If autostart is enabled, TockPaste starts in the tray after Windows restarts. The shortcut survives restarts and Settings reports conflicts.
- Confirming a selection copies a fresh code for the correct account. Test manual pasting in Notepad, Edge or Chrome, and a standard desktop form.
- Compare generated codes with RFC 6238 test vectors, including SHA-256, SHA-512, and leading zeros. Cover period boundaries, invalid imports, and clock drift. Compare a test account’s codes with an independent authenticator.
- Test startup, unlock, cancellation and a second request in both modes. With per-request access, each reveal and each copy requires a separate unlock. Verify that the code disappears at rollover and that switching back to session access leaves continuous display off.
- Test a damaged vault, a wrong password, an interrupted save, a password change, and opening a backup under another Windows account. The clipboard timer must preserve anything copied after the code.
- Run core tests on Windows, macOS, and Linux against the same encrypted reference file with synthetic secrets and a password containing Cyrillic characters. Save a working vault on each OS and verify that the other platforms can open it.

For the automatic entry experiment, test split input fields, closing the destination window, switching fields, cancellation, session locking, UAC, and elevated windows. Verify that an unconfirmed destination leads to manual copying. Successful automatic entry must leave the clipboard unchanged.
