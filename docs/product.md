# TockPaste user guide

## Copy a code quickly

1. Press `Ctrl+Alt+Y` by default (Control + Option + Y on macOS). Existing profiles keep their saved combination. On Wayland, use the shortcut confirmed by the desktop. On any platform, click the magnifying glass in the title bar. If the global shortcut is unavailable, you can also use **Find and copy a code** in Settings.
2. The quick panel opens with the search field focused. If you need to unlock the vault, enter the master password in the panel first. Focus moves to search after you unlock.
3. Search by service, record title, or account. The first match is selected automatically. Use the arrow keys to select another record or `Esc` to close the panel. Check the account label to distinguish records with the same title.
4. Press `Enter` or click a record to copy its code. If fewer than three seconds remain, the selected row shows **Waiting for code** and a countdown. Press `Esc` to cancel. Otherwise, the panel copies the new code and closes.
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

The panel follows the theme and palette you choose in Settings. It highlights the active row and supports keyboard navigation. On Windows, the app respects the system setting for disabling animations.

Both lists show the seconds remaining and a countdown ring next to each record. A desktop notification reports success or a copy error. On Windows, it appears at the bottom of the monitor with the pointer. Its background follows your transparency setting while the text and icon stay opaque. Clicks pass through to the window underneath.

The main window shows search, sorting, and records on the left. Choose **Manual** to reorder records with the dotted handle on the right of a row, or **Alphabetical** to sort by name. Pressing a row keeps it highlighted until you release the mouse button.

The selected record’s details appear on the right. By default, dots indicate the length of the code. You can [show the digits](#code-visibility) without copying them. The **Copy code** button shows a countdown if it needs to wait for a fresh code, then briefly shows a checkmark. Click the pencil to edit a record. The **…** menu lets you copy a code, edit a record, or delete it after confirmation.

While a record change is being prepared, the list still shows the saved records. Choose **Cancel** or press **Esc** to discard the pending change. When you reorder records, the cancel button appears in the title bar.

If a save fails, the edit or import dialog keeps your draft. For a temporary problem such as a full disk, resolve it and try again in the same dialog. If TockPaste reports that the vault changed on disk, close the dialog, reopen the vault, and review the latest records before reapplying your change. Closing the dialog discards the draft.

Click the vault name to create a vault, open another vault or encrypted backup, or save a backup of the current vault. Hover over the name to see its full path. The app version and licenses are under **Settings → About**.

## Add or import records

Click **+ Add** and enter a Base32 secret, paste an `otpauth://totp/…` link, or choose the QR code tab. Drop one or more PNG or JPEG files onto the QR area or click it to browse. Turning on the camera shows live video in the same area, preserving the image’s aspect ratio. If multiple cameras are available, choose one next to the button that turns the camera off. Switching tabs or expanding TOTP settings changes only the dialog’s height.

For a single record, review the service, account, and TOTP settings before saving. For a batch export from Google Authenticator, scan all the QR codes, review the records, and confirm the import.

Dropping files onto the live preview or choosing images from the file picker stops the camera. TockPaste processes the images in order in the background. Wait for processing to finish or turn off the camera before confirming the final list. Closing the dialog or switching import tabs discards pending results.

Scanning the same part again is safe. If two QR codes claim the same export part but contain different data, TockPaste blocks the import. Choose **Restart import** and scan one complete export.

## Appearance and licenses

In **Settings → Interface**, choose **Auto** to follow the system theme, or select **Light** or **Dark**. You can independently select Sand (the default), Orbit, Layers, Spark, or Graphite. In dark mode, Graphite combines a nearly black background with silver accents. The colors and hourglass icons in the window and tray update immediately and persist across restarts. On Windows, the running app’s taskbar icon also follows the palette. The executable’s icon stays Sand.

On Windows systems with Acrylic, **Transparency** ranges from 0% to 46% and defaults to 20%. At 0% the background is opaque. The record card and input forms always stay opaque. If Acrylic is unavailable, TockPaste uses a solid background.

**Settings → About → Licenses** lists the licenses for TockPaste, Lucide icons, bundled fonts, and libraries for your platform. Search by component name or license, then select and copy text offline. Service icons use colored initials generated locally.

## Shortcuts and system tray

On Windows, macOS, and Linux with X11, click the shortcut under **Settings → Quick access**, press the new keys, and release them to save. Press `Esc` to cancel. On Wayland, the desktop manages the shortcut. When the portal does not grant a binding on GNOME or Budgie, **Set shortcut** lets you record a custom shortcut in that desktop. It runs the current executable with `--quick`. Repeat setup after moving the executable. On other desktops you can bind `/full/path/to/tockpaste --quick` manually.

**Show icon in system tray** is on by default. Changes apply immediately and persist across restarts.

On Windows, combine typing keys with Ctrl, Alt, or the Windows key. Shift alone is insufficient. If an older shortcut is rejected, choose another combination in Settings.

On Linux, turning on background startup may prompt you to replace a customized XDG autostart entry. Cancel to keep your changes. If you edit the entry while the prompt is open, TockPaste will not replace the changed file. When setup of the labwc hook fails, TockPaste restores the previous entry only if its own write is still unchanged.

- **Windows.** Closing the main window leaves TockPaste running in the background. Right-click its tray icon to open the menu without restoring the window. If you turned off the icon, open the quick panel, click the gear in the lower right and enable **Settings → Quick access → Show icon in system tray**. Settings remain available while the vault is locked. If the shortcut is unavailable, launch TockPaste again to open the main window.
- **Linux.** The icon requires a StatusNotifierItem or AppIndicator tray. On X11 and XWayland, minimizing keeps the dock icon and closing the main window removes it. Native Wayland uses minimization. If you turn off the tray icon, TockPaste stays in the background as long as it can receive a launch request or a shortcut. Launch TockPaste again to restore the main window. If the desktop unexpectedly loses an enabled tray, the hidden window reopens.

  Closing the window keeps the current unlock session. **Lock** protects the vault immediately. To end the process, click the vault name (or **File**) and choose **Quit**. If the app has exited, running `tockpaste --quick` starts directly in the quick panel. A locked vault or per-request access mode still requires an unlock there.
- **macOS.** The icon appears in the menu bar. With the icon enabled, closing the main window leaves the app running without a Dock icon. If the menu is unavailable and the shortcut cannot be registered at login, the background launch exits. Open TockPaste normally to choose another shortcut or enable the menu icon.

The tray menu lets you open the main window, go straight to **Settings**, or **Quit**. **Lock** appears when the vault is unlocked. Linux and macOS also offer **Quick panel**. On Windows, use the up and down arrows to select an action, `Enter` to run it, and `Esc` to close the menu. Windows uses the system menu in high contrast mode.

## Language

Under **Settings → Interface → Language**, choose one of the 15 built-in languages or a translation you installed. **Auto** selects the first supported language in the operating system’s preference list and falls back to English. See [supported languages and custom translations](../README.md#languages).

## Settings recovery

If a value in `preferences.json` is incompatible with this version, TockPaste keeps the fields it can read and shows a warning. Before replacing damaged settings, it saves the original bytes in a separate `preferences-recovery-*.json` file next to the settings file. That copy may contain the last vault path. Keep it private.

If the file cannot be read or exceeds 32 KiB, settings changes only affect the current session. Restore access or repair the file, then restart TockPaste. If the last vault path could not be recovered, choose **Open vault** and select it manually. Settings recovery does not modify your vault.

## Code visibility

Open the vault and go to **Settings → Security → Code visibility**. This setting controls the selected record in the main window. The quick panel and the record list never show code digits.

- **Always hide** shows dots and keeps the copy button available. This is the default.
- **Show on click** adds an eye button. Click it again to hide the code. Switching records, opening settings, hiding the main window or locking the vault also hides it.
- **Always show** displays the current code and updates it when it expires. There is no eye button.

Enabling **Require a password for every code** changes **Always show** to **Show on click** and removes **Always show** from the list. Each reveal then requires a separate unlock. The code disappears when it expires, and copying still requires its own unlock. Turning off the password requirement leaves the current visibility choice in place.

## Master password

With a vault open, go to **Settings → Security** to change the master password or require a separate unlock for each code. On Windows, you can also enable Windows Hello here. Turning off the per-code requirement needs the master password for the current vault, even when Windows Hello is enabled. Canceling the prompt leaves the requirement in place. Use the back arrow in the title bar to return to the records.

| Mode | At startup | When requesting a code |
| --- | --- | --- |
| Only at startup | The master password unlocks the vault for the app session | The panel opens directly to search while the vault is unlocked |
| At startup and for every request | The main window keeps an editing session until you lock the vault or quit | The quick panel requires a separate unlock before searching or copying. Each unlock allows one code |

The default is **Only at startup**. Locking the vault manually or receiving a system session lock event on Windows ends the unlocked session. The next request requires another unlock. While TockPaste runs in the tray with a locked vault, use the shortcut or open the main window to unlock.

If Windows session lock notifications are unavailable, TockPaste shows a warning. Lock the vault manually before leaving the computer. TockPaste retries the subscription while the Windows event window is available.

After changing Windows Hello in Windows Settings, return to TockPaste to refresh its availability. If the check failed, select **Retry**. You can still unlock the vault with its master password.

If you lock the vault while a new password is still being prepared, TockPaste cancels the change. If the change has already been saved, the new password stays in effect. The result remains visible in the main window until you dismiss it.

In **At startup and for every request** mode, opening the main window requires the master password. Even while you can edit records, each code requires a separate unlock.

TOTP uses the system clock. See [Vault and security](security.md) for supported parameters and storage details.
