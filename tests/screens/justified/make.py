#!/usr/bin/env python3
"""Makes the pictures the justified spec lays out, in many shapes.

    python3 tests/screens/justified/make.py

Each is 240 px tall (or wide, for the tall ones) and filled with its own
colour, darker towards the right, inside a white frame: the shots show
where a tile crops a picture and where it keeps all of it. The shapes run
from a 4:1 panorama (cropped to 3:1 in the grid) to a 1:4 strip. Needs
nothing but Python.
"""

import os
import struct
import zlib

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib")

# Name, width, height, colour: listed in name order, as the grid shows them.
PICTURES = [
    ("01-wide", 480, 240, (220, 80, 60)),
    ("02-square", 240, 240, (240, 170, 40)),
    ("03-photo", 320, 240, (90, 170, 80)),
    ("04-portrait", 240, 320, (60, 140, 200)),
    ("05-panorama", 960, 240, (130, 90, 200)),
    ("06-cinema", 427, 240, (200, 70, 140)),
    ("07-strip", 240, 960, (40, 170, 170)),
    ("08-photo", 360, 240, (170, 120, 70)),
    ("09-tall", 240, 480, (110, 110, 220)),
    ("10-square", 240, 240, (220, 120, 100)),
    ("11-wide", 540, 240, (80, 150, 120)),
    ("12-portrait", 240, 300, (190, 160, 60)),
    ("13-photo", 320, 240, (100, 130, 180)),
    ("14-cinema", 427, 240, (180, 90, 90)),
]


def png(w, h, colour):
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            if x < 6 or y < 6 or x >= w - 6 or y >= h - 6:
                rows += b"\xff\xff\xff"
            else:
                k = 1.0 - 0.5 * x / w
                rows += bytes(int(c * k) for c in colour)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + chunk(b"IEND", b"")
    )


def main():
    os.makedirs(HERE, exist_ok=True)
    for name, w, h, colour in PICTURES:
        with open(os.path.join(HERE, name + ".png"), "wb") as f:
            f.write(png(w, h, colour))


if __name__ == "__main__":
    main()
