# TockPaste for Microsoft Store

This directory contains the public listing for **TockPaste**, a free TOTP authenticator for Windows 11 x64. The app is listed under **Security → Personal security** and **Utilities & tools**.

- [Privacy policy](https://bobsans.github.io/TockPaste/privacy/)
- [Product website](https://github.com/Bobsans/TockPaste)
- [Support](https://github.com/Bobsans/TockPaste/issues)
- [License](https://github.com/Bobsans/TockPaste/blob/main/LICENSE)

## Prepare the listing

Run the [screenshot renderer](../../../tools/windows/store_screenshots.rs) on Windows with OpenGL. Python 3.11 or later is only needed for the second command, which prepares the listing archive from the images.

```powershell
cargo test --locked --target x86_64-pc-windows-msvc -p tockpaste-app --features store-tools render_store_screenshots -- --ignored --nocapture
python tools/prepare-store.py
```

Open `dist/microsoft-store/index.html` to review the 15 listings. Each language has a plain text file and five PNG images in display order. Screenshots use the app's own renderer and synthetic records. Quick search and import use the embedded dialog layout. The capture does not open a camera, take screenshots of the desktop or read an existing vault.

To render a single locale, set `TOCKPASTE_STORE_LOCALE` to a catalog code such as `ru`. To test the renderer without replacing the prepared listing images, set `TOCKPASTE_STORE_OUTPUT` to a separate absolute directory for the capture command only.

The ZIP includes the public preview, listing text, screenshots, this guide and the 300 × 300 tile. Keep submission notes, credentials and Partner Center exports outside this directory. The generator works without them.

The generator checks PNG dimensions, chunk order and checksums, the compressed image stream, scanline lengths, filter bytes and the final IEND chunk. Regenerate a rejected image before packaging. Run the validation tests from the workspace root with `python -B -m unittest discover -s tools -p "test_*.py"`.

## Optional folder import

Export a fresh CSV from **Store listings** in Partner Center. The template supplies Microsoft's Field, ID and Type columns. Keep the original export outside `dist/TockPaste-import` and separate from its generated `listings.csv`, including hard links. The following command generates a separate import folder for the first submission.

```powershell
python tools/prepare-store.py --template path/to/export.csv
```

Review the generated CSV before selecting **Import listings → Import folder** and choosing `dist/TockPaste-import`. Keep that folder name and its relative paths unchanged. The script does not upload anything. If the template lacks a recognized optional field, enter it manually using the text files. Check language assignments, captions, title and images in Partner Center before submitting.

Use [Microsoft's listing import guide](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/import-and-export-store-listings) and [image requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/screenshots-and-images) for the current format. The review ZIP is for local use only. Upload the unsigned Store MSIX separately in **Packages**.
