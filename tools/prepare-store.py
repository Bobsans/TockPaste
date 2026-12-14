"""Validate and package local Microsoft Store materials without uploading them."""

import argparse
import csv
import json
import re
import shutil
import struct
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = ROOT / "packaging/windows"
SOURCE = WINDOWS / "store"
OUTPUT = ROOT / "dist/microsoft-store"
SCENES = ("01-vault", "02-quick", "03-import", "04-settings", "05-search")
LOGO = "StoreLogo300x300.png"


def check_png(path, size):
    with path.open("rb") as stream:
        header = stream.read(24)
    if (header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR"
            or struct.unpack(">II", header[16:24]) != size
            or path.stat().st_size > 50_000_000):
        raise ValueError(f"Invalid PNG or unexpected dimensions at {path}")


def materials():
    locales = json.loads((SOURCE / "listings.json").read_text(encoding="utf-8"))
    catalogs = ROOT / "crates/tockpaste-app/locales"
    manifest = ET.parse(WINDOWS / "AppxManifest.xml")
    languages = {r.attrib["Language"].lower() for r in manifest.findall(".//{*}Resource")}
    if languages != {store_code(code) for code in locales} or set(locales) != {
        path.stem for path in catalogs.glob("*.json")
    }:
        raise ValueError("Store, manifest and app languages must agree")
    for code, item in locales.items():
        item["name"] = json.loads((catalogs / f"{code}.json").read_text(encoding="utf-8"))["name"]
        features = item["features"]
        captions = item["captions"]
        if not (0 < len(item["description"]) <= 10000 and 0 < len(item["short"]) < 270
                and 0 < len(features) <= 20 and len(captions) == len(SCENES)
                and all(0 < len(v.strip()) <= 200 for v in features + captions)):
            raise ValueError(f"Invalid Store field length or count in {code}")
        folder = OUTPUT / "listings" / code
        lines = ["TockPaste", f"{item['name']} ({store_code(code)})", "", "Short description",
                 item["short"], "", "Description", item["description"], "", "Features", *features,
                 "", "Desktop screenshots"]
        for scene, caption in zip(SCENES, captions, strict=True):
            check_png(folder / f"{scene}.png", (1920, 1280))
            lines.extend([f"{scene}.png", caption, ""])
        (folder / "listing.txt").write_text("\n".join(lines), encoding="utf-8")
    return locales


def store_code(code):
    return "en-us" if code == "en" else code


def make_import(template, locales):
    """Populate only matching rows of a real, blank Partner Center export."""
    with template.open(encoding="utf-8-sig", newline="") as stream:
        header, *rows = csv.reader(stream)
    # Partner Center appends a translation to the Type label in localized exports.
    if (len(header) < 4 or [v.lower() for v in header[:2]] != ["field", "id"]
            or not re.fullmatch(r"type(?: \([^)]+\))?", header[2], re.IGNORECASE)
            or header[3].lower() != "default"):
        raise ValueError("Expected an unmodified Partner Center CSV export")
    # A validated MSIX pre-populates these two rows even for an empty first submission.
    initial = {"Title": "TockPaste", "OverrideLogosForWin10": "False"}
    for row in rows:
        if any(value.strip() and value != initial.get(row[0]) for value in row[3:]):
            raise ValueError("Use an empty first-submission template to avoid replacing existing content")
    folder = OUTPUT.parent / "TockPaste-import"
    codes = {store_code(code): code for code in locales}
    columns = header[4:] or list(codes)
    if len(columns) != len(codes) or set(columns) != set(codes):
        raise ValueError("Exported languages do not match the app")
    values = {}
    for code, item in locales.items():
        fields = {"Title": "TockPaste", "CopyrightTrademarkInformation": "Copyright (c) 2026 Bobsans",
                  "Description": item["description"], "ShortDescription": item["short"],
                  "StoreLogo300x300": f"{folder.name}/{LOGO}"}
        for n, feature in enumerate(item["features"], 1):
            fields[f"Feature{n}"] = feature
        for n, term in enumerate(["TOTP", "2FA", "OTP", "MFA"], 1):
            fields[f"SearchTerm{n}"] = term
        for n, scene in enumerate(SCENES, 1):
            fields[f"DesktopScreenshot{n}"] = f"{folder.name}/{code}/{scene}.png"
            fields[f"DesktopScreenshot{n}Caption"] = item["captions"][n - 1]
        values[code] = fields
    result = [header[:4] + columns]
    used = set()
    for row in rows:
        if len(row) < 3:
            continue
        key = re.sub(r"[\s_-]", "", row[0])
        key = re.sub(r"DesktopScreenshotCaption(\d+)$", r"DesktopScreenshot\1Caption", key)
        if key in values["en"]:
            used.add(key)
            result.append(row[:3] + [""] + [values[codes[col]][key] for col in columns])
        elif key == "OverrideLogosForWin10":
            result.append(row[:3] + [""] + ["False"] * len(columns))
        elif "trailer" in key.lower():
            result.append(row[:3] + [""] * (len(columns) + 1))
    missing = set(values["en"]) - used
    if "Description" in missing or any(re.fullmatch(r"DesktopScreenshot\d+", k) for k in missing):
        raise ValueError(f"Missing required fields in template: {sorted(missing)}")
    if missing:
        print("Fill these optional fields manually:", ", ".join(sorted(missing)))
    folder.mkdir(exist_ok=True)
    if any(f.name != "listings.csv" for f in folder.rglob("*.csv")):
        raise ValueError("Keep the original export outside the import folder")
    shutil.copyfile(OUTPUT / LOGO, folder / LOGO)
    for code in locales:
        (folder / code).mkdir(exist_ok=True)
        for scene in SCENES:
            shutil.copyfile(OUTPUT / "listings" / code / f"{scene}.png", folder / code / f"{scene}.png")
    with (folder / "listings.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        csv.writer(stream).writerows(result)
    print("Review before importing:", folder)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--template", type=Path, help="Blank Partner Center CSV export")
    args = parser.parse_args()
    locales = materials()
    shutil.copyfile(SOURCE / "README.md", OUTPUT / "README.md")
    shutil.copyfile(WINDOWS / "Assets/Square150x150Logo.scale-200.png", OUTPUT / LOGO)
    check_png(OUTPUT / LOGO, (300, 300))
    data = {"locales": locales, "scenes": SCENES}
    preview = (SOURCE / "preview.html").read_text(encoding="utf-8")
    payload = json.dumps(data, ensure_ascii=False).replace("<", "\\u003c")
    (OUTPUT / "index.html").write_text(preview.replace("__STORE_DATA__", payload), encoding="utf-8")
    archive = OUTPUT.parent / "TockPaste-Microsoft-Store.zip"
    with ZipFile(archive, "w", ZIP_DEFLATED) as bundle:
        # Only bundle public assets, even if an old output folder contains other files.
        for name in ("README.md", LOGO, "index.html"):
            bundle.write(OUTPUT / name, name)
        for code in locales:
            for name in ["listing.txt", *(f"{scene}.png" for scene in SCENES)]:
                path = Path("listings") / code / name
                bundle.write(OUTPUT / path, path.as_posix())
    print(f"{len(locales)} listings, {len(locales) * len(SCENES)} screenshots in {archive}")
    if args.template:
        make_import(args.template, locales)


if __name__ == "__main__":
    main()
