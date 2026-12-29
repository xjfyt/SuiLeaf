"""Render the bundled SuiLeaf vector paths as ICO or ICNS with Python 3.9+.

This intentionally accepts only the project's closed, solid M/L/C/Z paths.
Unsupported SVG additions fail packaging rather than silently losing artwork.
"""
from __future__ import annotations

import functools
import math
from pathlib import Path
import re
import struct
import xml.etree.ElementTree as ET
import zlib


_SVG = "{http://www.w3.org/2000/svg}"
_ICO = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
_ICNS = (
    (b"icp4", 16), (b"ic11", 32), (b"icp5", 32), (b"ic12", 64),
    (b"ic07", 128), (b"ic13", 256), (b"ic08", 256), (b"ic14", 512),
    (b"ic09", 512), (b"ic10", 1024),
)
_SAMPLES = 4


def _polygon(path: str) -> list[complex]:
    words = iter(path.split())

    def point() -> complex:
        x, y = float(next(words)), float(next(words))
        if not (0 <= x <= 128 and 0 <= y <= 128):
            raise ValueError("图标路径超出画布")
        return complex(x, y)

    try:
        if next(words) != "M":
            raise ValueError("图标路径缺少起点")
        points = [point()]
        for command in words:
            if command == "L":
                points.append(point())
            elif command == "C":
                a, b, c, d = points[-1], point(), point(), point()
                for i in range(1, 65):
                    t = i / 64
                    u = 1 - t
                    points.append(u**3 * a + 3*u*u*t*b + 3*u*t*t*c + t**3 * d)
            elif command == "Z" and len(points) >= 3 and not list(words):
                return points + [points[0]]
            else:
                raise ValueError("图标仅支持单段闭合的绝对 M L C Z 路径")
    except StopIteration as exc:
        raise ValueError("图标路径缺少坐标") from exc
    raise ValueError("图标路径未闭合")


def _layers(svg: Path) -> list:
    root = ET.parse(svg).getroot()
    if root.tag != _SVG + "svg" or root.attrib != {"viewBox": "0 0 128 128"}:
        raise ValueError("图标必须使用 128 × 128 画布")
    if not 1 <= len(root) <= 255:
        raise ValueError("图标路径数量超出范围")
    layers = []
    for node in root:
        if node.tag != _SVG + "path" or len(node) or set(node.attrib) != {"fill", "d"}:
            raise ValueError("图标仅支持纯色填充路径")
        fill = node.attrib["fill"]
        if not re.fullmatch(r"#[0-9A-Fa-f]{6}", fill):
            raise ValueError("图标填充色应为十六进制 RGB")
        layers.append((bytes.fromhex(fill[1:]), _polygon(node.attrib["d"])))
    return layers


def _paint(pixels: list[bytearray], polygon: list[complex], index: int) -> None:
    # Scan through the centres of subpixels. Include lower endpoints only.
    intersections: dict[int, list[int]] = {}
    scaled = [p * (len(pixels) / 128) for p in polygon]
    for a, b in zip(scaled, scaled[1:]):
        if a.imag > b.imag:
            a, b = b, a
        for y in range(math.ceil(a.imag - .5), math.ceil(b.imag - .5)):
            x = a.real + (y + .5 - a.imag) * (b.real - a.real) / (b.imag - a.imag)
            intersections.setdefault(y, []).append(math.ceil(x - .5))
    for y, cuts in intersections.items():
        cuts.sort()
        if len(cuts) % 2:
            raise ValueError("图标扫描线与路径交点数量异常")
        for start, end in zip(cuts[::2], cuts[1::2]):
            pixels[y][start:end] = bytes([index]) * (end - start)


def _raster(layers: list, size: int) -> bytes:
    side = _SAMPLES * size
    pixels = [bytearray(side) for _ in range(side)]
    for i, (_, polygon) in enumerate(layers, 1):
        _paint(pixels, polygon, i)

    @functools.lru_cache(maxsize=4096)
    def color(samples: bytes) -> bytes:
        # Average opaque colours only. PNG stores straight alpha.
        colors = [layers[i - 1][0] for i in samples if i]
        if not colors:
            return bytes(4)
        rgb = bytes(round(sum(c) / len(colors)) for c in zip(*colors))
        return rgb + bytes([round(255 * len(colors) / len(samples))])

    rows = bytearray()
    for y in range(0, side, _SAMPLES):
        rows.append(0)  # PNG filter type 0
        band = pixels[y:y + _SAMPLES]
        for x in range(0, side, _SAMPLES):
            rows.extend(color(b"".join(row[x:x + _SAMPLES] for row in band)))
    return bytes(rows)


def _png(layers: list, size: int) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    encoded = zlib.compress(_raster(layers, size), level=9)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", encoded) + chunk(b"IEND", b"")


def _icns(layers: list) -> bytes:
    images = {s: _png(layers, s) for s in sorted({s for _, s in _ICNS})}
    chunks = bytearray()
    for tag, size in _ICNS:
        image = images[size]
        chunks.extend(struct.pack(">4sI", tag, 8 + len(image)) + image)
    return struct.pack(">4sI", b"icns", 8 + len(chunks)) + chunks


def _ico(layers: list) -> bytes:
    header = bytearray(struct.pack("<HHH", 0, 1, len(_ICO)))
    images = bytearray()
    for size in _ICO:
        image = _png(layers, size)
        offset = 6 + 16 * len(_ICO) + len(images)
        side = size % 256  # ICO encodes 256 as zero.
        header.extend(struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(image), offset))
        images.extend(image)
    return bytes(header + images)


def make_icon(svg: Path, destination: Path) -> None:
    """Create one new icon in an existing staging directory, never overwrite."""
    encoder = {".ico": _ico, ".icns": _icns}.get(destination.suffix.lower())
    if not encoder:
        raise ValueError("图标输出扩展名应为 .ico 或 .icns")
    data = encoder(_layers(svg))
    with destination.open("xb") as output:
        output.write(data)
