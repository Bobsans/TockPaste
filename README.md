<p align="center">
  <img src="crates/tockpaste-app/assets/tockpaste.png" alt="" width="96" height="96">
</p>

<h1 align="center">TockPaste</h1>

<p align="center">
  <strong>Sign in without reaching for your phone</strong><br>
  A free TOTP authenticator for Windows, Linux, and macOS.<br>
  Works offline. No sign-up or cloud sync.
</p>

<p align="center">
  <a href="https://github.com/Bobsans/TockPaste/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Bobsans/TockPaste?label=release&amp;color=bd570f"></a>
  <a href="https://github.com/Bobsans/TockPaste/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/Bobsans/TockPaste/total?color=237867"></a>
  <a href="https://github.com/Bobsans/TockPaste/actions/workflows/ci.yml"><img alt="Build status" src="https://github.com/Bobsans/TockPaste/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-47638c"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/Bobsans/TockPaste/releases">Download TockPaste</a></strong> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#import-from-google-authenticator">Import from Google Authenticator</a> ·
  <a href="CHANGELOG.md">What’s new</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark.png">
    <img src="docs/screenshots/light.png" width="900" alt="TockPaste with sample accounts, countdowns on the left, and the selected GitHub record and Copy code button on the right">
  </picture>
</p>

## Copy a code in a few keystrokes

The default shortcut for new profiles is <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Y</kbd> (Control + Option + Y on macOS). Existing profiles keep their saved shortcut. Type a few letters of the service name and press <kbd>Enter</kbd>. The quick panel closes and copies the code to your clipboard. Paste it into the site with <kbd>Ctrl</kbd> + <kbd>V</kbd> or <kbd>⌘</kbd> + <kbd>V</kbd> on macOS.

On any platform, click the magnifying glass in the title bar to open the quick panel. You can also select a record in the main window and click **Copy code**.

To read a code without copying it, open **Settings → Security → [Code visibility](docs/product.md#code-visibility)**. Codes are hidden by default. Choose **Show on click** for an eye button or **Always show** for a live code. If you require a password for every code, each reveal needs a separate unlock and lasts only until that code expires.

- **Personal or work account?** Search by service, record title, or account. The account under each title helps you tell multiple logins for the same site apart.
- **Code about to expire?** The ring next to each record shows the time left. With less than three seconds remaining, TockPaste waits for the next code and copies it.
- **Offline?** TockPaste generates codes, searches records, and reads QR codes locally.
- **Shared computer?** Enable **Require a password for every code**. Turning it off requires your master password. Lock the vault before stepping away to protect the open editing session. On Windows, you can also unlock with Windows Hello and open the panel while TockPaste runs in the tray.

### Start at login

Turn on **Settings → Quick access → Start in the background at login** to launch TockPaste when you sign in. The vault stays locked. Open TockPaste or use the quick panel shortcut when you need a code. Only then will TockPaste ask for your password or Windows Hello. If you move the executable, turn the option on again from its new location.

### Updates

The portable app checks [GitHub Releases](https://github.com/Bobsans/TockPaste/releases) for a newer stable version when the interface starts and every 24 hours while running. Follow the link in the main window to review the release and download it yourself. Dismissing the notice keeps the link in **Settings → About**.

Turn off **Settings → About → Check GitHub for updates automatically** to prevent background requests. You can still use **Settings → About → Check for updates**. Microsoft Store installations rely on the Store for updates and skip GitHub checks entirely.

### Linux shortcuts and system tray

On Wayland, confirm the shortcut in the system dialog. If the [GlobalShortcuts portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html) does not assign a shortcut, GNOME and Budgie users can choose **Settings → Quick access → Set shortcut**. Recording a combination creates a custom shortcut for the current executable in that desktop. If you move the app, record the shortcut again. Other desktops can bind `/full/path/to/tockpaste --quick` manually.

Extract the entire Linux archive and keep `tockpaste-libs` next to the executable. TockPaste registers a per-user desktop launcher so the dock shows the app name and icon. On X11 and XWayland, only the main window appears in the dock. The quick panel does not add a dock icon.

The tray icon requires StatusNotifierItem or AppIndicator support. On a minimal Cinnamon installation on Ubuntu, enable the XApp Status Applet and install `xapp-sn-watcher` if the icon is missing.

If you turn the icon off, TockPaste can still run in the background. Closing the main window hides it on X11 and XWayland or minimizes it on native Wayland. Use your shortcut for the quick panel or launch TockPaste again to restore the main window. To exit and lock the vault, choose **Quit** from the vault menu or the tray menu.

## Getting started

1. Click **Create vault**, choose where to save the `.tockpaste` file, and set a master password. If you already have a vault, click **Open vault**.
2. Click **+ Add**. On the **QR code** tab, drop PNG or JPEG images, click to browse, or turn on the camera. You can also paste an `otpauth://totp/…` link or enter the secret manually.
3. Check the service and account, save the record, and copy a code. If you’re setting up two-factor authentication, paste the code into the site to confirm setup.

TockPaste prepares record changes in the background. While a save is pending, choose **Cancel** or press <kbd>Esc</kbd> to discard the change. [Learn how to retry a failed save](docs/product.md#quick-panel-and-main-window)

### Import from Google Authenticator

In Google Authenticator, choose **Transfer accounts → Export accounts** and select the accounts to move. In TockPaste, click **+ Add** and scan the QR code on your phone. If the export spans multiple QR codes, scan them all, review the list, and confirm the import.

Check that you can sign in before deleting any records from your phone. **Keep export QR codes private.** They contain the secrets needed to generate codes.

## Vault and backups

TockPaste stores your records in an encrypted file on your computer. It derives the key from your master password using Argon2id and encrypts the vault with AES-256-GCM. [Learn how TockPaste protects your vault and clipboard](docs/security.md)

- **Back up your vault.** Click the vault name and choose **Save backup**. Store the backup separately from the original file.
- **Open a backup on another computer.** Transfer the backup and open it with the master password you used when you saved it. Windows Hello stays on the original device. The file you open becomes your active vault, so work from a duplicate when restoring a backup.

## Appearance

<p>
  <img src="crates/tockpaste-app/assets/tockpaste.png" alt="Sand" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-orbit.png" alt="Orbit" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-layers.png" alt="Layers" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-spark.png" alt="Spark" width="44">
  <img src="crates/tockpaste-app/assets/tockpaste-graphite.png" alt="Graphite" width="44">
</p>

In **Settings → Interface**, choose the light, dark, or system theme. Pick a palette independently of the theme. Sand, Orbit, Layers, Spark, and Graphite each update the colors and hourglass icon immediately. On Windows systems that support Acrylic, you can also adjust window transparency.

## Languages

Choose **Settings → Interface → Language** to change the interface immediately. TockPaste saves your choice. **Auto** uses the first supported language in your system’s preference list and falls back to English.

TockPaste includes 15 languages — Belarusian, Brazilian Portuguese, English, French, German, Italian, Japanese, Kazakh, Korean, Polish, Russian, Simplified Chinese, Spanish, Turkish, and Ukrainian.

<details>
<summary>Add your own translation</summary>

1. Copy the [English catalog](crates/tockpaste-app/locales/en.json) into the `locales` directory next to `preferences.json`. On Windows, use `%LOCALAPPDATA%\TockPaste\locales`.
2. Name the file after the lowercase language code, such as `nl.json` or `pt-pt.json`. Built-in translations take precedence over files with the same code.
3. Set `name` to the language name and translate the values in `messages`. Keep placeholders such as `{count}` intact.
4. Restart TockPaste to see the language in the list. Missing strings appear in English.

</details>

## Help and feedback

[User guide](docs/product.md) · [What’s new](CHANGELOG.md) · [Report a bug or suggest a feature](https://github.com/Bobsans/TockPaste/issues)

Never attach your vault, QR codes, setup links, or master password to a bug report.

[Developer guide](docs/development.md) · [Architecture](docs/architecture.md) · [Roadmap](docs/roadmap.md) · [MIT license](LICENSE)
