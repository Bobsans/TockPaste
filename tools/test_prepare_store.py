"""Regression checks for the local Store material generator."""
import contextlib
import csv
import io
import runpy
import struct
import tempfile
import unittest
from unittest.mock import patch
import zlib
from pathlib import Path

store = runpy.run_path(str(Path(__file__).with_name("prepare-store.py")))


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


class StoreImages(unittest.TestCase):
    def test_screenshot_and_tile(self):
        tile = store["WINDOWS"] / "Assets/Square150x150Logo.scale-200.png"
        store["check_png"](tile, (300, 300))
        width, height = 1920, 1280
        header = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        pixels = bytes((width * 4 + 1) * height)
        compressed = zlib.compress(pixels)
        end = chunk(b"IEND", b"")
        image = header + chunk(b"IDAT", compressed[:15]) + chunk(b"IDAT", compressed[15:]) + end
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "sample.png"
            path.write_bytes(image)
            store["check_png"](path, (width, height))
            with self.assertRaises(ValueError):
                store["check_png"](path, (300, 300))
            for reason, invalid in {
                "header only": image[:24],
                "truncated IDAT": image[:len(image) // 2],
                "invalid CRC": image[:45] + bytes([image[45] ^ 1]) + image[46:],
                "missing end": image[:-12],
                "bad end CRC": image[:-1] + bytes([image[-1] ^ 1]),
                "trailing bytes": image + b"x",
                "incomplete stream": header + chunk(b"IDAT", compressed[:-1]) + end,
                "extra stream": header + chunk(b"IDAT", compressed * 2) + end,
                "short scanline": header + chunk(b"IDAT", zlib.compress(pixels[:-1])) + end,
                "oversized stream": header + chunk(b"IDAT", zlib.compress(pixels + b"x")) + end,
                "bad filter": header + chunk(b"IDAT", zlib.compress(b"\x05" + pixels[1:])) + end,
            }.items():
                with self.subTest(reason=reason), self.assertRaises(ValueError):
                    path.write_bytes(invalid)
                    store["check_png"](path, (width, height))


class StoreImport(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.output = self.root / "microsoft-store"
        self.destination = self.root / "TockPaste-import" / "listings.csv"
        self.destination.parent.mkdir()
        self.template = self.root / "export.csv"
        self.locales = {"en": dict(description="Example", short="Test", features=[], captions=["Test"] * 5)}
        override = patch.dict(store["make_import"].__globals__, OUTPUT=self.output)
        override.start()
        self.addCleanup(override.stop)
        with self.template.open("w", encoding="utf-8-sig", newline="") as stream:
            writer = csv.writer(stream)
            writer.writerow(["Field", "ID", "Type", "default"])
            for key in ["Description", *(f"DesktopScreenshot{n}" for n in range(1, 6))]:
                writer.writerow([key, "id", "text", ""])
        self.original = self.template.read_bytes()

    def test_refuses_destination_and_path_alias_before_any_output(self):
        self.destination.write_bytes(self.original)
        for path in [self.destination, self.destination.parent / ".." / self.destination.parent.name / "listings.csv"]:
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "outside the import folder"):
                store["make_import"](path, self.locales)
            self.assertEqual(self.destination.read_bytes(), self.original)
            self.assertEqual(list(self.destination.parent.iterdir()), [self.destination])

    def test_refuses_hard_link_to_template(self):
        self.destination.hardlink_to(self.template)
        with self.assertRaisesRegex(ValueError, "outside the import folder"):
            store["make_import"](self.template, self.locales)
        self.assertEqual(self.template.read_bytes(), self.original)

    def test_separate_export_survives_repeated_generation(self):
        images = self.output / "listings" / "en"
        images.mkdir(parents=True)
        (self.output / store["LOGO"]).write_bytes(b"fixture")
        for name in store["SCENES"]:
            (images / f"{name}.png").write_bytes(b"fixture")
        for _ in range(2):
            with contextlib.redirect_stdout(io.StringIO()):
                store["make_import"](self.template, self.locales)
            self.assertEqual(self.template.read_bytes(), self.original)
            self.assertIn("Example", self.destination.read_text(encoding="utf-8-sig"))


if __name__ == "__main__":
    unittest.main()
