#!/usr/bin/env python3
"""Draws MPFree Installer's icon and writes it in each system's format.

    python3 rust/mpfree-creator/packaging/icon.py

writes, next to this script:

- mpfree-installer.png  (512 x 512): the window's icon (main.rs), the Linux
  AppImage's and the .deb's
- mpfree-installer.ico  (16 to 256): the Windows .exe's (build.rs)
- mpfree-installer.icns (16 to 1024): the macOS app's

The mark is MPFree's own: four pads on a dark tile, in the pad player's
default colours (mpfree-ui's Theme::dark, the window's `look`), the last pad
green. Python's standard library only; the same files every run.
"""

import math
import struct
import sys
import zlib
from pathlib import Path

BG = (0x15, 0x19, 0x22)
OUTLINE = (0x2B, 0x32, 0x45)
ACCENT = (0x6E, 0xA8, 0xFE)
ACCENT_DIM = (0x3A, 0x5C, 0x9C)
GOOD = (0x3D, 0xDC, 0x97)


def rounded_box(px, py, cx, cy, half, r):
    """Signed distance from (px, py) to a rounded square."""
    qx = abs(px - cx) - (half - r)
    qy = abs(py - cy) - (half - r)
    outside = math.hypot(max(qx, 0.0), max(qy, 0.0))
    inside = min(max(qx, qy), 0.0)
    return outside + inside - r


def over(dst, colour, a):
    """Paints `colour` at coverage `a` over the RGBA pixel `dst`."""
    if a <= 0.0:
        return dst
    r, g, b, da = dst
    out_a = a + da * (1.0 - a)
    if out_a <= 0.0:
        return (0.0, 0.0, 0.0, 0.0)
    mix = lambda c, d: (c * a + d * da * (1.0 - a)) / out_a
    return (mix(colour[0], r), mix(colour[1], g), mix(colour[2], b), out_a)


def draw(size):
    """The icon at `size` x `size`, as RGBA rows."""
    s = size / 1024.0
    # The tile: Apple's grid (824 of 1024, corner 185) reads well on every system.
    tile_half, tile_r = 412 * s, 185 * s
    border = max(1.0, 10 * s)
    pad_half, pad_r, gap = 150 * s, 44 * s, 36 * s
    c = size / 2.0
    off = pad_half + gap / 2.0
    pads = [
        (c - off, c - off, ACCENT),
        (c + off, c - off, ACCENT_DIM),
        (c - off, c + off, ACCENT_DIM),
        (c + off, c + off, GOOD),
    ]
    rows = []
    for y in range(size):
        row = bytearray()
        py = y + 0.5
        for x in range(size):
            px = x + 0.5
            p = (0.0, 0.0, 0.0, 0.0)
            d = rounded_box(px, py, c, c, tile_half, tile_r)
            p = over(p, OUTLINE, min(1.0, max(0.0, 0.5 - d)))
            d = rounded_box(px, py, c, c, tile_half - border, tile_r - border)
            p = over(p, BG, min(1.0, max(0.0, 0.5 - d)))
            for cx, cy, colour in pads:
                if abs(px - cx) <= pad_half + 1 and abs(py - cy) <= pad_half + 1:
                    d = rounded_box(px, py, cx, cy, pad_half, pad_r)
                    p = over(p, colour, min(1.0, max(0.0, 0.5 - d)))
            row += bytes(
                (round(p[0]), round(p[1]), round(p[2]), round(p[3] * 255))
            )
        rows.append(bytes(row))
    return rows


def png(rows, size):
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF))
    raw = b"".join(b"\0" + r for r in rows)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def ico(images):
    """A .ico of PNG images (Windows Vista and newer): [(size, png bytes)]."""
    head = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries, data = b"", b""
    for size, p in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(p), offset)
        offset += len(p)
        data += p
    return head + entries + data


def icns(images):
    """A .icns of PNG images: [(type, png bytes)]."""
    body = b"".join(kind + struct.pack(">I", len(p) + 8) + p for kind, p in images)
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def main():
    out = Path(__file__).resolve().parent
    sizes = {}
    for size in (16, 24, 32, 48, 64, 128, 256, 512, 1024):
        sizes[size] = png(draw(size), size)
        print(f"drew {size} x {size}", file=sys.stderr)
    (out / "mpfree-installer.png").write_bytes(sizes[512])
    (out / "mpfree-installer.ico").write_bytes(
        ico([(n, sizes[n]) for n in (16, 24, 32, 48, 64, 128, 256)]))
    (out / "mpfree-installer.icns").write_bytes(icns([
        (b"icp4", sizes[16]), (b"icp5", sizes[32]), (b"icp6", sizes[64]),
        (b"ic07", sizes[128]), (b"ic08", sizes[256]), (b"ic09", sizes[512]),
        (b"ic10", sizes[1024]),
    ]))
    for name in ("mpfree-installer.png", "mpfree-installer.ico", "mpfree-installer.icns"):
        print(f"{name}: {(out / name).stat().st_size} bytes")


if __name__ == "__main__":
    main()
