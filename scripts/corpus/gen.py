#!/usr/bin/env python3
"""Makes the pictures no public corpus has, into <corpus>/generated: very
large ones (decoded to more pixels than a GPU texture holds), very thin
ones, a 1x1, and a PNG and a JPEG that claim a size far larger than their
data. Each is made the same way every time, so a run can be repeated.

    python3 scripts/corpus/gen.py [--corpus DIR]
"""

import argparse
import struct
import zlib
from pathlib import Path

from PIL import Image


def png_claiming(path, w, h):
    """A PNG whose header says w x h with one short row of data."""
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    data = zlib.compress(b"\x00" + b"\x80" * 3 * min(w, 64))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", data) + chunk(b"IEND", b""))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--corpus", default=str(Path.home() / "rosier-bench" / "corpus"))
    d = Path(ap.parse_args().corpus).expanduser() / "generated"
    d.mkdir(parents=True, exist_ok=True)
    # Large: past 16384 on a side, which a GPU texture holds at most.
    Image.new("RGB", (20000, 12000), (40, 90, 160)).save(d / "huge-20000x12000.png", optimize=False)
    Image.new("RGB", (16384, 16384), (200, 120, 60)).save(d / "huge-16384x16384.jpg", quality=80)
    Image.new("RGB", (30000, 400), (90, 160, 90)).save(d / "panorama-30000x400.jpg", quality=85)
    # Thin and tiny.
    Image.new("RGB", (1, 20000), (255, 0, 0)).save(d / "thin-1x20000.png")
    Image.new("RGB", (20000, 1), (0, 0, 255)).save(d / "thin-20000x1.png")
    Image.new("RGBA", (1, 1), (0, 0, 0, 0)).save(d / "pixel-1x1.png")
    Image.new("L", (4000, 3000), 128).save(d / "gray-4000x3000.webp", quality=80)
    Image.new("RGB", (6000, 4000), (10, 10, 10)).save(d / "big-6000x4000.tif", compression="tiff_lzw")
    # Headers that claim more than the data holds (a decompression bomb's
    # shape): 65535 x 65535 and 100000 x 100000.
    png_claiming(d / "claims-65535x65535.png", 65535, 65535)
    png_claiming(d / "claims-100000x100000.png", 100000, 100000)
    for p in sorted(d.iterdir()):
        print(f"{p.stat().st_size:>12}  {p.name}")


if __name__ == "__main__":
    main()
