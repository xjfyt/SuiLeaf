"""Package the repository vector as an opaque iOS icon. No third-party rasterizer."""
from pathlib import Path
import struct
import sys
import zlib

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from desktop_icons import _layers, _raster  # noqa: E402


def chunk(tag: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))


def ios_icon(size: int = 1024) -> bytes:
    layers = _layers(ROOT / "packaging/assets/suileaf.svg")
    # iOS supplies the icon mask. Keep the first layer's solid color to the edge.
    edge = [0j, 128 + 0j, 128 + 128j, 128j, 0j]
    rgba = _raster([(layers[0][0], edge)] + layers, size)
    pitch = 1 + 4 * size
    rgb = bytearray()
    for y in range(size):
        rgb.append(0)
        scan = bytearray(rgba[1 + y * pitch:(y + 1) * pitch])
        del scan[3::4]
        rgb.extend(scan)
    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rgb, 9)) + chunk(b"IEND", b"")


if __name__ == "__main__":
    target = Path(__file__).parent / "SuiLeaf/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
    target.write_bytes(ios_icon())
