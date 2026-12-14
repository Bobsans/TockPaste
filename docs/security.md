# Vault and security

## What the vault protects

A single file holds TOTP secrets, service and account names, code generation parameters, and access settings. You can move the file between Windows, macOS, and Linux and open it with the same master password. The format defines a version, a representation for numbers, and UTF-8 encoding for text and passwords. TockPaste derives the key from the password and the parameters stored in the file. To recover the vault, you need both the file and the password.

By default, `vault.tockpaste` lives in the current user’s application data directory. On Windows, this is `%LOCALAPPDATA%\TockPaste`. Anyone who obtains a copy can try password guesses offline. For this reason, setup recommends a long passphrase and explains what you need for recovery.

The file format protects a stolen copy of the vault and detects corruption. While you unlock the vault, TockPaste trusts the operating system and applications running under your account. Malware with access to the keyboard, process memory, or destination field can intercept the password, a secret, or a generated code.

## Vault format v1

- **Key derivation.** Argon2id derives a 256-bit key from the master password and a random 128-bit salt. Version 1 fixes the parameters at 64 MiB of memory, three passes, and four lanes. See [RFC 9106, section 4](https://www.rfc-editor.org/rfc/rfc9106.html#section-4).
- **Encryption.** AES-256-GCM encrypts the contents with a 128-bit authentication tag. Each save uses a fresh random 96-bit nonce. The plaintext header contains the `TOCKPAST` signature, a version byte, the salt, and the nonce. AES-GCM authenticates the header as additional data. Random values come from the operating system’s cryptographic random number generator. See [Argon2id](https://docs.rs/argon2/latest/argon2/) and [AES-GCM](https://docs.rs/aes-gcm/latest/aes_gcm/).
- **Opening a file.** TockPaste checks the file size, signature, and format version before deriving the key. It verifies the authentication tag before parsing the contents. A wrong password or damaged file produces an error and leaves the original file intact.
- **Saving.** TockPaste writes an encrypted temporary file in the destination directory, flushes it to disk, and replaces the original. The first save uses the same approach. Atomic replacement and crash recovery need separate verification on each OS. After a failure, either the previous file or the complete new file should remain readable. Write locks live in the `locks` subdirectory of the app data directory. Before saving, TockPaste checks for external changes to avoid overwriting a newer copy.
- **Password changes and backups.** Changing the master password generates a fresh salt and re-encrypts the entire vault. Existing backups still require the password in effect when you created them. Once TockPaste verifies the password, the backup you opened becomes the active vault.

## Passwords, secrets, and codes in use

### Windows Hello

Enable Windows Hello separately for each file after verifying its master password. TockPaste requests Windows Hello confirmation before reading the key. AES-256-GCM encrypts a local copy of the vault key. Windows DPAPI protects the random key used for that encryption under the current user’s account.

TockPaste enforces the confirmation step. Other processes running as the same Windows user can also access DPAPI. The setup is specific to the file path, computer, and Windows account. If you move the file or switch devices, open it with the master password and set up Windows Hello again if you want to use it.

For a legacy WebAuthn PRF binding, TockPaste prompts for the master password immediately. **Set up Windows Hello again** replaces the old binding after master password verification and system confirmation.

When changing the password, you can choose to keep Windows Hello. TockPaste prepares a new binding and activates it after saving the file with the new salt and key. Canceling confirmation keeps the previous password and binding. If you clear the option to keep Windows Hello, use the new master password to unlock the vault.

### Unlock sessions

- **At startup and for every request.** A code request has its own temporary session. Once you unlock, search runs against temporarily decrypted data. Confirming a selection allows TockPaste to calculate and copy one code for that record. Copying the code or closing the panel releases the key and decrypted contents.
- **Only at startup.** The vault stays unlocked until you lock it or quit. TockPaste keeps the master password and key in memory only as long as the chosen mode requires, minimizes copies of sensitive data, and clears mutable buffers under its control. Locking the vault or choosing **Quit** cancels pending requests.

Logs, settings outside the vault, notifications, and diagnostics exclude passwords, secrets, import links, and codes. Code generation, search, and QR decoding run locally.

### Clipboard

TockPaste copies the code to the clipboard for you to paste manually. On Windows, it requests exclusion from clipboard history and cloud sync. A timer clears the clipboard only if it still contains the copied code. If TockPaste cannot track clipboard changes, it tells you the code will remain until something replaces it. A clipboard manager may save a code before TockPaste clears it.

Windows integration uses [clipboard history exclusion formats](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) and the [clipboard sequence number](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber). TockPaste records the sequence after closing the clipboard. At cleanup it checks both the sequence and the owner window while the clipboard is open.

## TOTP and import

A typical record uses HMAC-SHA-1, six digits, and a 30-second period. Import preserves explicit settings for SHA-1, SHA-256, or SHA-512, six or eight digits, and periods from 5 to 300 seconds inclusive. Leading zeros are preserved. TockPaste reports parsing errors and unsupported parameters before saving the record. See [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238.html) and the [Key URI format](https://github.com/google/google-authenticator/wiki/Key-Uri-Format).
