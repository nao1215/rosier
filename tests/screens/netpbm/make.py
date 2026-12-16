#!/usr/bin/env python3
"""Makes the Netpbm samples the netpbm spec opens, one of each kind.

    python3 tests/screens/netpbm/make.py

Each is 160 x 120 and drawn so the shots tell them apart: a colour sweep
(.ppm), a 16-bit grey ramp (.pgm), a black and white checkerboard (.pbm),
a blue disc on a transparent ground (.pam, RGBA) and a floating-point
colour ramp (.pfm). Needs nothing but Python.
"""

import math
import os
import struct

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib")
W, H = 160, 120


def write(name, data):
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)


def main():
    os.makedirs(HERE, exist_ok=True)
    rgb = bytearray()
    for y in range(H):
        for x in range(W):
            rgb += bytes((x * 255 // (W - 1), y * 255 // (H - 1), 160))
    write("a-sweep.ppm", b"P6\n%d %d\n255\n" % (W, H) + rgb)

    grey = bytearray()
    for y in range(H):
        for x in range(W):
            grey += struct.pack(">H", x * 65535 // (W - 1))
    write("b-ramp.pgm", b"P5\n%d %d\n65535\n" % (W, H) + grey)

    # P4 packs 8 pixels a byte, 1 being black; squares of 20.
    rows = bytearray()
    for y in range(H):
        bits = [((x // 20) + (y // 20)) % 2 for x in range(W)]
        for i in range(0, W, 8):
            rows.append(sum(b << (7 - k) for k, b in enumerate(bits[i:i + 8])))
    write("c-checks.pbm", b"P4\n%d %d\n" % (W, H) + rows)

    rgba = bytearray()
    for y in range(H):
        for x in range(W):
            inside = math.hypot(x - W / 2, y - H / 2) < 45
            rgba += bytes((40, 90, 220, 255)) if inside else bytes((0, 0, 0, 0))
    header = b"P7\nWIDTH %d\nHEIGHT %d\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n" % (W, H)
    write("d-disc.pam", header + rgba)

    # PFM rows run bottom to top; a negative scale means little endian.
    floats = bytearray()
    for y in reversed(range(H)):
        for x in range(W):
            t = x / (W - 1)
            floats += struct.pack("<3f", t, 0.5 * (1 - t), y / (H - 1))
    write("e-ramp.pfm", b"PF\n%d %d\n-1.0\n" % (W, H) + floats)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
