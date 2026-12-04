#!/usr/bin/env python3
"""Draw the pot-rust icon (same shapes as src/tray.rs `icon_rgba`) as a PNG.

Usage: python3 scripts/gen-icon.py assets/pot-rs.png
"""
import math
import struct
import sys
import zlib


def mix(a, b, t):
    t = min(max(t, 0.0), 1.0)
    return round(a + (b - a) * t)


def rounded_cover(x, y, size, radius):
    cx = min(max(x, radius), size - radius)
    cy = min(max(y, radius), size - radius)
    d = math.hypot(x - cx, y - cy)
    return min(max(radius + 0.5 - d, 0.0), 1.0)


def dist_to_segment(px, py, a, b):
    ax, ay = a
    bx, by = b
    vx, vy = bx - ax, by - ay
    wx, wy = px - ax, py - ay
    len2 = vx * vx + vy * vy
    t = min(max((wx * vx + wy * vy) / len2, 0.0), 1.0) if len2 > 0 else 0.0
    return math.hypot(wx - vx * t, wy - vy * t)


def icon(size):
    s = float(size)
    radius = s * 0.22
    teal = (0x49, 0xCE, 0xE9)
    white = (0xFF, 0xFF, 0xFF)
    segs = [
        ((s * 0.28, s * 0.36), (s * 0.68, s * 0.36)),
        ((s * 0.68, s * 0.36), (s * 0.56, s * 0.25)),
        ((s * 0.68, s * 0.36), (s * 0.56, s * 0.47)),
        ((s * 0.32, s * 0.64), (s * 0.72, s * 0.64)),
        ((s * 0.32, s * 0.64), (s * 0.44, s * 0.53)),
        ((s * 0.32, s * 0.64), (s * 0.44, s * 0.75)),
    ]
    half = s * 0.045
    rows = []
    for y in range(size):
        row = bytearray([0])  # filter type
        for x in range(size):
            px, py = x + 0.5, y + 0.5
            cover = rounded_cover(px, py, s, radius)
            if cover <= 0.0:
                row += bytes((0, 0, 0, 0))
                continue
            ink = 0.0
            for a, b in segs:
                d = dist_to_segment(px, py, a, b)
                ink = max(ink, min(max(half + 0.6 - d, 0.0), 1.0))
            row += bytes(
                (
                    mix(teal[0], white[0], ink),
                    mix(teal[1], white[1], ink),
                    mix(teal[2], white[2], ink),
                    round(cover * 255.0),
                )
            )
        rows.append(bytes(row))
    return b"".join(rows)


def write_png(path, size, raw):
    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", ihdr))
        f.write(chunk(b"IDAT", zlib.compress(raw, 9)))
        f.write(chunk(b"IEND", b""))


if __name__ == "__main__":
    target = sys.argv[1] if len(sys.argv) > 1 else "pot-rs.png"
    size = int(sys.argv[2]) if len(sys.argv) > 2 else 512
    write_png(target, size, icon(size))
    print(target)
