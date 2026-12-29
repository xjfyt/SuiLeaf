"""Container integrity, small-size appearance and shared mobile artwork."""
import json
from pathlib import Path
import plistlib
import runpy
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import xml.etree.ElementTree as ET
import zlib

from desktop_icons import make_icon


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "packaging/assets/suileaf.svg"


class DesktopIcons(unittest.TestCase):
    def check_png(self, blob, size, *, opaque=False):
        self.assertEqual(blob[:8], b"\x89PNG\r\n\x1a\n")
        at = 8
        chunks = {}
        while at < len(blob):
            length, tag = struct.unpack_from(">I4s", blob, at)
            end = at + 8 + length
            data = blob[at+8:end]
            self.assertEqual(zlib.crc32(tag + data), struct.unpack_from(">I", blob, end)[0])
            chunks[tag] = data
            at = end + 4
        self.assertEqual(at, len(blob))
        self.assertEqual(list(chunks), [b"IHDR", b"IDAT", b"IEND"])
        self.assertEqual(struct.unpack(">IIBBBBB", chunks[b"IHDR"]),
                         (size, size, 8, 2 if opaque else 6, 0, 0, 0))
        raw = zlib.decompress(chunks[b"IDAT"])
        self.assertEqual(len(raw), size * (1 + size * (3 if opaque else 4)))
        if size == 16 and not opaque:
            self.assertEqual(raw[1:5], bytes(4))
            pixels = [
                raw[start:start+4]
                for y in range(16)
                for start in range(y * 65 + 1, (y + 1) * 65, 4)
            ]
            # The sky gradient, both lines and the pen tip survive Dock/taskbar scaling.
            for x, y, rgb in [(8, 1, "03b5ff"), (8, 14, "1a50ff"),
                              (5, 4, "ecf6ff"), (4, 11, "ffffff"), (7, 8, "fafdff")]:
                self.assertEqual(pixels[y * 16 + x], bytes.fromhex(rgb + "ff"))
            self.assertGreater(pixels[12 * 16 + 10][0], 180)
            self.assertTrue(any(0 < pixel[-1] < 255 for pixel in pixels))
        return raw

    def test_ios_opaque_fallback_matches_current_artwork(self):
        ios = ROOT / "mobile/ios"
        with patch.object(sys, "path", sys.path.copy()):
            expected = runpy.run_path(str(ios / "package-icon.py"))["ios_icon"]()
        actual = (ios / "SuiLeaf/Assets.xcassets/AppIcon.appiconset/AppIcon.png").read_bytes()
        # Compare scanlines so different zlib versions can emit different streams.
        self.assertTrue(self.check_png(actual, 1024, opaque=True) ==
                        self.check_png(expected, 1024, opaque=True),
                        "请运行 python3 -B mobile/ios/package-icon.py 更新备用图标")

    def test_android_vector_matches_shared_svg(self):
        ns = "{http://schemas.android.com/apk/res/android}"
        app = ROOT / "mobile/android/app/src/main/res/drawable/ic_suileaf.xml"
        vector = ET.parse(app).getroot()
        self.assertEqual((vector.get(ns + "viewportWidth"), vector.get(ns + "viewportHeight")),
                         ("128", "128"))
        source = ET.parse(SOURCE).getroot()
        gradients = {node.get("id"): tuple(stop.get("stop-color") for stop in node)
                     for node in source[0]}
        self.assertEqual(len(vector), len(source) - 1)
        for path, original in zip(vector, source[1:]):
            self.assertEqual(path.get(ns + "pathData"), original.get("d"))
            fill = original.get("fill")
            if fill.startswith("#"):
                self.assertEqual(path.get(ns + "fillColor"), fill)
                continue
            attr = path[0]
            self.assertEqual(attr.tag, "{http://schemas.android.com/aapt}attr")
            self.assertEqual(attr.get("name"), "android:fillColor")
            first, last = gradients[fill[5:-1]]
            self.assertEqual(attr[0].attrib, {
                ns + "type": "linear", ns + "startX": "0", ns + "startY": "0",
                ns + "endX": "0", ns + "endY": "128", ns + "startColor": first,
                ns + "endColor": last,
            })

    def test_apple_layered_glyph_matches_vector(self):
        root = SOURCE.parent / "SuiLeaf.icon"
        groups = json.loads((root / "icon.json").read_text(encoding="utf-8"))["groups"]
        self.assertEqual(len(groups), 3)
        layers = [group["layers"][0] for group in groups]
        self.assertTrue(all(layer["glass"] for layer in layers))
        paths = [ET.parse(root / "Assets" / layer["image-name"]).getroot()[0].get("d")
                 for layer in layers]
        _, _, top, bottom, tip, shaft = ET.parse(SOURCE).getroot()
        self.assertEqual(paths, [shaft.get("d"), tip.get("d"),
                                 top.get("d") + " " + bottom.get("d")])

    def test_desktop_application_names(self):
        props = plistlib.loads((ROOT / "packaging/macos/Info.plist").read_bytes())
        self.assertEqual(props["CFBundleDisplayName"], "SuiLeaf")
        entry = ROOT / "packaging/linux/io.github.xjfyt.suileaf.desktop"
        self.assertEqual([line for line in entry.read_text(encoding="utf-8").splitlines()
                          if line.startswith("Name")], ["Name=SuiLeaf"])

    def test_reject_unknown_and_unsupported_gradients(self):
        source = SOURCE.read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "invalid.svg"
            for before, after in [('y2="128"', 'y2="64"'), ('#Sky)', '#Missing)'),
                                  ('id="Sky"', 'id="Lines"'), ('offset="1"', 'offset=".9"'),
                                  ('#00C1FF', '#00C1FF40')]:
                with self.subTest(replacement=after):
                    path.write_text(source.replace(before, after, 1), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        make_icon(path, path.with_suffix(".ico"))
                    self.assertFalse(path.with_suffix(".ico").exists())

    def test_windows_icon_offsets_and_small_appearance(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "SuiLeaf.ico"
            make_icon(SOURCE, path)
            blob = path.read_bytes()
        reserved, kind, count = struct.unpack_from("<HHH", blob)
        self.assertEqual((reserved, kind), (0, 1))
        sizes = []
        expected = 6 + 16 * count
        for index in range(count):
            w, h, _, _, planes, bits, length, offset = struct.unpack_from(
                "<BBBBHHII", blob, 6 + 16 * index
            )
            self.assertEqual((h, planes, bits, offset), (w, 1, 32, expected))
            self.check_png(blob[offset:offset+length], w or 256)
            expected += length
            sizes.append(w or 256)
        self.assertEqual(expected, len(blob))
        self.assertEqual(sizes, [16, 20, 24, 32, 40, 48, 64, 96, 128, 256])

    def test_macos_standard_and_retina(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "SuiLeaf.icns"
            make_icon(SOURCE, path)
            blob = path.read_bytes()
        self.assertEqual(struct.unpack_from(">4sI", blob), (b"icns", len(blob)))
        sizes = {b"icp4": 16, b"icp5": 32, b"ic07": 128, b"ic08": 256, b"ic09": 512,
                 b"ic11": 32, b"ic12": 64, b"ic13": 256, b"ic14": 512, b"ic10": 1024}
        pos = 8
        while pos < len(blob):
            kind, length = struct.unpack_from(">4sI", blob, pos)
            self.assertGreater(length, 8)
            self.check_png(blob[pos+8:pos+length], sizes.pop(kind))
            pos += length
        self.assertEqual(pos, len(blob))
        self.assertEqual(sizes, {})

    def test_no_silent_replacement_or_unsupported_svg(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            out = folder / "old.ico"
            out.write_bytes(b"original")
            with self.assertRaises(FileExistsError):
                make_icon(SOURCE, out)
            self.assertEqual(out.read_bytes(), b"original")
            unsupported = folder / "extended.svg"
            unsupported.write_text(
                '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">'
                '<path fill="#112233" d="M 0 0 H 20 V 20 Z"/></svg>', encoding="utf-8"
            )
            new = folder / "new.ico"
            with self.assertRaises(ValueError):
                make_icon(unsupported, new)
            self.assertFalse(new.exists())


if __name__ == "__main__":
    unittest.main()
