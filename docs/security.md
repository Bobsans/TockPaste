# Vault and security

## What the vault protects

A single file holds TOTP secrets, service and account names, code generation parameters, and access settings. You can move the file between Windows, macOS, and Linux and open it with the same master password. The format defines a version, a representation for numbers, and UTF-8 encoding for text and passwords. TockPaste derives the key from the password and the parameters stored in the file. To recover the vault, you need both the file and the password.

By default, `vault.tockpaste` lives in the current user’s application data directory. On Windows, this is `%LOCALAPPDATA%\TockPaste`. Anyone who obtains a copy can try password guesses offline. For this reason, setup recommends a long passphrase and explains what you need for recovery.

The file format protects a stolen copy of the vault and detects corruption. While you unlock the vault, TockPaste trusts the operating system and applications running under your account. Malware with access to the keyboard, process memory, or destination field can intercept the password, a secret, or a generated code.

## Vault format v1

- **Key derivation.** Argon2id derives a 256-bit key from the master password and a random 128-bit salt. Version 1 fixes the parameters at 64 MiB of memory, three passes, and four lanes. See [RFC 9106, section 4](https://www.rfc-editor.org/rfc/rfc9106.html#section-4).
- **Encryption.** AES-256-GCM encrypts the contents with a 128-bit authentication tag. Each save uses a fresh random 96-bit nonce. The plaintext header contains the `TOCKPAST` signature, a version byte, the salt, and the nonce. AES-GCM authenticates the header as additional data. Random values come from the operating system’s cryptographic random number generator. See [Argon2id](https://docs.rs/argon2/latest/argon2/) and [AES-GCM](https://docs.rs/aes-gcm/latest/aes_gcm/).
- **Opening a file.** TockPaste checks the file size, signature, and format version before deriving the key. It verifies the authentication tag before parsing the contents. A wrong password or damaged file produces an error and leaves the original file intact.
- **Saving.** TockPaste writes an encrypted temporary file in the destination directory and flushes it before taking the write locks. It uses a profile lock in the app data directory. To coordinate across profiles, it also locks the destination file on Unix or creates an exclusive temporary `.write-lock` file next to the vault on Windows. Windows removes that file when the handle closes. While holding both locks, TockPaste compares the current encrypted contents with the snapshot from the last open or successful save. It replaces the vault only if they match. A conflict requires reopening the vault. First saves and backups refuse to overwrite existing files.
- **Power loss.** On Unix the app also synchronizes the parent directory after publishing the file. If this last operation fails, the new file is already visible. The app keeps the new state, including any changed password, and warns that persistence is uncertain. Save a separate backup.
- **Shared folders.** Use one writer at a time. Older versions, other programs and remote sync clients may ignore the lock or replace the file after the final check. Locking and crash recovery depend on the filesystem. Back up the vault before switching computers.
- **Password changes and backups.** Changing the master password generates a fresh salt and re-encrypts the entire vault. Existing backups still require the password in effect when you created them. Once TockPaste verifies the password, the backup you opened becomes the active vault.

## Passwords, secrets, and codes in use

### Windows Hello

Enable Windows Hello separately for each file after verifying its master password. TockPaste requests Windows Hello confirmation before reading the key. AES-256-GCM encrypts a local copy of the vault key. Windows DPAPI protects the random key used for that encryption under the current user’s account.

TockPaste enforces the confirmation step. Other processes running as the same Windows user can also access DPAPI. The setup is specific to the file path, computer, and Windows account. If you move the file or switch devices, open it with the master password and set up Windows Hello again if you want to use it.

For a legacy WebAuthn PRF binding, TockPaste prompts for the master password immediately. **Set up Windows Hello again** replaces the old binding after master password verification and system confirmation.

During setup, a worker prepares the binding in a temporary file. The main event loop publishes it only while the setup dialog is active and the verified vault snapshot still matches. Locking the vault before publication cancels setup. Locking it afterwards keeps the completed binding.

When changing the password, you can choose to keep Windows Hello. TockPaste prepares a new binding and activates it after saving the file with the new salt and key. Canceling confirmation keeps the previous password and binding. If you clear the option to keep Windows Hello, use the new master password to unlock the vault.

Password derivation runs in a worker. The main event loop checks the current vault against the verified snapshot before committing the change. Locking first discards the pending result, including any staged Hello binding. A completed change survives locking, along with a status message that contains no keys or passwords.

### Unlock sessions

- **At startup and for every request.** The main window keeps the editing key and records until you lock the vault or quit. Each code request uses a separate temporary session. Copying a code or closing the panel releases that temporary session. Switching to session-wide access requires the master password again. TockPaste checks the vault path and encrypted snapshot before applying the change.
- **Only at startup.** The vault stays unlocked until you lock it or quit. TockPaste keeps the master password and key in memory only as long as the chosen mode requires, minimizes copies of sensitive data, and clears mutable buffers under its control. Locking the vault or choosing **Quit** cancels pending requests.

Code digits are hidden by default. TockPaste saves the [visibility preference](product.md#code-visibility) in the local app profile. It applies across vaults on that device. The eye button’s current state stays in memory. Revealing a code leaves the clipboard unchanged.

Per-request access disables **Always show**. Enabling this protection or opening a protected vault in the main window resets **Always show** to **Show on click**. A successful reveal releases the temporary session and authorizes only the selected record's current TOTP time step. Copying that code or revealing the next one requires another unlock.

Logs, settings outside the vault, notifications, and diagnostics exclude passwords, secrets, import links, and codes. Code generation, search, and QR decoding run locally.

### Clipboard

TockPaste copies the code to the clipboard for you to paste manually. On Windows, it requests exclusion from clipboard history and cloud sync. A timer clears the clipboard only if it still contains the copied code. If TockPaste cannot track clipboard changes, it tells you the code will remain until something replaces it. A clipboard manager may save a code before TockPaste clears it.

On Linux and macOS, the copy notification warns that TockPaste does not automatically clear the code. Replace the clipboard contents yourself when finished.

Windows integration uses [clipboard history exclusion formats](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) and the [clipboard sequence number](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber). TockPaste records the sequence after closing the clipboard. At cleanup it checks both the sequence and the owner window while the clipboard is open.

If opening or clearing the clipboard fails, TockPaste retries while running. On normal exit it retries for up to 250 ms before destroying the owner window. If another application keeps the clipboard busy, Windows cannot confirm the sequence, or the process is forcibly terminated, the code may remain on the clipboard.

## TOTP and import

A typical record uses HMAC-SHA-1, six digits, and a 30-second period. Import preserves explicit settings for SHA-1, SHA-256, or SHA-512, six or eight digits, and periods from 5 to 300 seconds inclusive. Leading zeros are preserved. TockPaste reports parsing errors and unsupported parameters before saving the record. See [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238.html) and the [Key URI format](https://github.com/google/google-authenticator/wiki/Key-Uri-Format).
