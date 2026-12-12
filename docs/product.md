# TockPaste user guide

## Copy a code quickly

1. On Windows or Linux with X11, press `Ctrl+Alt+O`. On Wayland, use the shortcut you confirmed in the system dialog. On any platform, click the magnifying glass in the title bar. If the global shortcut is unavailable, you can also use **Find and copy a code** in Settings.
2. The quick panel opens with the search field focused. If you need to unlock the vault, enter the master password in the panel first. Focus moves to search after you unlock.
3. Search by service, record title, or account. The first match is selected automatically. Use the arrow keys to select another record or `Esc` to close the panel. Check the account label to distinguish records with the same title.
4. Press `Enter` or click a record to copy its code. The footer shows the keyboard shortcut. If the code expires in less than three seconds, the panel shows a progress indicator and waits for a new code. The panel closes after copying.
5. Paste the code into the destination field yourself, for example with `Ctrl+V` on Windows.

## Quick panel and main window

On Windows, the quick panel opens on the monitor with the pointer. It should fit on screen at different display scales, including setups with different DPI settings on each monitor.

```text
┌─────────────────────────────────────┐
│ Search by service or account        │
├─────────────────────────────────────┤
│ › GitHub        Personal            │
│   GitHub        Work                │
│   Microsoft     Personal            │
├─────────────────────────────────────┤
│ ↑ ↓ Select     Enter Copy code    ⚙ │
└─────────────────────────────────────┘
```

The panel follows the system’s light and dark themes, highlights the active row, and uses generous spacing and a short opening animation. It supports high contrast, keyboard navigation, and the system setting for disabling animations.

Both lists show the seconds remaining and a countdown ring next to each record. TockPaste calculates the selected record’s code when you copy it. On Windows, a confirmation appears at the bottom of the monitor with the pointer. Its background follows your transparency setting while the text and checkmark stay opaque. Clicks pass through to the window underneath.

The main window shows search, sorting, and records on the left. The selected record’s details appear on the right. Dots indicate the length of the code. After copying, the button briefly shows a checkmark. Click the pencil to edit a record. The **…** menu lets you copy a code, edit a record, or delete it after confirmation.

Click the vault name to create a vault, open another vault or encrypted backup, save a backup of the current vault, or view app information. Hover over the vault name to see its full path.

## Add or import records

Click **+ Add** and enter a Base32 secret, paste an `otpauth://totp/…` link, open a PNG or JPEG containing a QR code, or scan a QR code with the camera. Switching tabs or expanding TOTP settings changes only the dialog’s height. The camera preview preserves the image’s aspect ratio.

For a single record, review the service, account, and TOTP settings before saving. For a batch export from Google Authenticator, scan all the QR codes, review the records, and confirm the import.

## Appearance and licenses

In **Settings → Application**, choose **System**, **Light**, or **Dark**. You can independently select Sand (the default), Orbit, Layers, Spark, or Graphite. In dark mode, Graphite combines a nearly black background with silver accents. The colors and hourglass icons in the window and tray update immediately and persist across restarts. The executable’s icon stays Sand.

On Windows systems with Acrylic, **Transparency** ranges from 0% to 46% and defaults to 20%. At 0% the background is opaque. The record card and input forms always stay opaque. If Acrylic is unavailable, TockPaste uses a solid background.

**About → Licenses** lists the licenses for TockPaste, Lucide icons, bundled fonts, and libraries for your platform. Search by component name or license, then select and copy text offline. Service icons use colored initials generated locally.

## Shortcuts and system tray

On Windows and Linux with X11, click the shortcut under **Settings → Application → Quick access**, press the new keys, and release them to save. Press `Esc` to cancel. On Wayland, the desktop manages the shortcut. If the GlobalShortcuts portal is unavailable, assign `/full/path/to/tockpaste --quick` as a custom keyboard shortcut in the desktop settings.

**Show icon in system tray** is on by default on Windows and Linux. Changes apply immediately and persist across restarts.

- **Windows.** Closing the main window leaves TockPaste running in the background. To restore a hidden icon, open the quick panel and click the gear in the lower right. Settings remain available while the vault is locked. If the shortcut is unavailable, launch TockPaste again to open the main window.
- **Linux.** The desktop needs a StatusNotifierItem or AppIndicator tray. With an active icon, closing the window hides it on X11 and XWayland or minimizes it on native Wayland. If the tray service disappears, the hidden window reopens. If the icon is disabled or unavailable, closing the main window exits the app.

The tray menu lets you open the main window, view **About**, or **Quit**. **Lock** appears when the vault is unlocked. Linux also offers **Quick panel**. On Windows, use the up and down arrows to select an action, `Enter` to run it, and `Esc` to close the menu. Windows uses the system menu in high contrast mode.

## Language

Under **Settings → Application → Language**, choose one of the 15 built-in languages or a translation you installed. **Auto** selects the first supported language in the operating system’s preference list and falls back to English. See [supported languages and custom translations](../README.md#languages).

## Master password

With a vault open, go to **Settings → Security** to change the master password or require a separate unlock for each code. On Windows, you can also enable Windows Hello here. Changes save immediately. Select **Done** to return to the records.

| Mode | At startup | When requesting a code |
| --- | --- | --- |
| Only at startup | The master password unlocks the vault for the app session | The panel opens directly to search while the vault is unlocked |
| At startup and for every request | TockPaste verifies the master password, then releases the key and decrypted contents | Unlock before searching. Each unlock allows you to copy one code for the selected record |

The default is **Only at startup**. Locking the vault manually or receiving a system session lock event on Windows ends the unlocked session. The next request requires another unlock. While TockPaste runs in the tray with a locked vault, use the shortcut or open the main window to unlock.

In **At startup and for every request** mode, opening the main window requires the master password. Even while you can edit records, each code requires a separate unlock.

TOTP uses the system clock. See [Vault and security](security.md) for supported parameters and storage details.
