#!/usr/bin/env python3
"""Makes the samples the rasters spec opens, one of each format.

    python3 tests/screens/rasters/make.py

Each is 160 x 120 and drawn so the shots tell them apart: a colour sweep
(.tga, uncompressed, rows bottom to top), a red disc on a transparent ground
(.ico, a 32-bit BMP inside), a grey ramp (.qoi), coloured squares in 4 x 4
blocks (.dds, DXT1), a grey ramp from black to four times white (.exr,
uncompressed floats), a dim sky under a sun 30 times white (.hdr, RGBE) and
coloured bars (.jp2). The JPEG 2000 file needs Pillow, the rest nothing but
Python.
"""

import math
import os
import struct

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib")
W, H = 160, 120


def write(name, data):
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)


def sweep(x, y):
    return (x * 255 // (W - 1), y * 255 // (H - 1), 160, 255)


def disc(x, y):
    inside = math.hypot(x - W / 2, y - H / 2) < 45
    return (220, 60, 50, 255) if inside else (0, 0, 0, 0)


def tga():
    # Type 2 (true colour), 32 bits, rows bottom to top. Descriptor 8 gives the alpha bits.
    header = struct.pack("<BBBHHBHHHHBB", 0, 0, 2, 0, 0, 0, 0, 0, W, H, 32, 8)
    body = bytearray()
    for y in reversed(range(H)):
        for x in range(W):
            r, g, b, a = sweep(x, y)
            body += bytes((b, g, r, a))
    return header + body


def ico():
    # One 32-bit BMP image. Its header gives twice the height, because the AND
    # mask follows the colours, and its rows run bottom to top in BGRA.
    colours = bytearray()
    for y in reversed(range(H)):
        for x in range(W):
            r, g, b, a = disc(x, y)
            colours += bytes((b, g, r, a))
    mask_row = ((W + 31) // 32) * 4
    mask = bytes(mask_row * H)
    bmp = struct.pack("<IiiHHIIiiII", 40, W, H * 2, 1, 32, 0, len(colours) + len(mask), 0, 0, 0, 0)
    image = bmp + colours + mask
    directory = struct.pack("<HHH", 0, 1, 1)
    entry = struct.pack("<BBBBHHII", W, H, 0, 0, 1, 32, len(image), 6 + 16)
    return directory + entry + image


def qoi():
    # Every pixel as QOI_OP_RGB (0xfe), the simplest valid stream.
    out = bytearray(b"qoif" + struct.pack(">IIBB", W, H, 3, 0))
    for y in range(H):
        for x in range(W):
            v = x * 255 // (W - 1)
            out += bytes((0xFE, v, v, v))
    out += bytes((0, 0, 0, 0, 0, 0, 0, 1))
    return out


def rgb565(r, g, b):
    return ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)


def dds():
    # DXT1 with one colour a block, making squares of 20 in four colours.
    palette = [(40, 90, 220), (240, 200, 40), (60, 170, 90), (230, 230, 230)]
    blocks = bytearray()
    for by in range(H // 4):
        for bx in range(W // 4):
            c = rgb565(*palette[((bx * 4) // 20 + (by * 4) // 20) % 4])
            blocks += struct.pack("<HHI", c, c, 0)
    header = b"DDS " + struct.pack("<7I", 124, 0x1007 | 0x80000, H, W, len(blocks), 0, 0)
    header += bytes(44)
    header += struct.pack("<II", 32, 4) + b"DXT1" + bytes(20)
    header += struct.pack("<I", 0x1000) + bytes(16)
    return header + blocks


def exr():
    # Scanline OpenEXR, uncompressed, with B, G and R as 32-bit floats. A ramp
    # from 0 to 4 across, so a quarter of it is white or below.
    def attr(name, kind, value):
        return name.encode() + b"\0" + kind.encode() + b"\0" + struct.pack("<i", len(value)) + value

    chlist = b"".join(c + b"\0" + struct.pack("<iBBBBii", 2, 0, 0, 0, 0, 1, 1) for c in (b"B", b"G", b"R")) + b"\0"
    box = struct.pack("<iiii", 0, 0, W - 1, H - 1)
    header = struct.pack("<ii", 20000630, 2)
    header += attr("channels", "chlist", chlist)
    header += attr("compression", "compression", bytes([0]))
    header += attr("dataWindow", "box2i", box)
    header += attr("displayWindow", "box2i", box)
    header += attr("lineOrder", "lineOrder", bytes([0]))
    header += attr("pixelAspectRatio", "float", struct.pack("<f", 1.0))
    header += attr("screenWindowCenter", "v2f", struct.pack("<ff", 0.0, 0.0))
    header += attr("screenWindowWidth", "float", struct.pack("<f", 1.0))
    header += b"\0"
    row = b"".join(struct.pack("<f", 4.0 * x / (W - 1)) for x in range(W)) * 3
    block_size = 8 + len(row)
    start = len(header) + 8 * H
    offsets = b"".join(struct.pack("<Q", start + y * block_size) for y in range(H))
    blocks = b"".join(struct.pack("<ii", y, len(row)) + row for y in range(H))
    return header + offsets + blocks


def rgbe(r, g, b):
    top = max(r, g, b)
    if top < 1e-32:
        return bytes(4)
    m, e = math.frexp(top)
    scale = m * 256.0 / top
    return bytes((int(r * scale), int(g * scale), int(b * scale), e + 128))


def hdr():
    # Flat RGBE scanlines (no run-length coding). A sky from 0.05 to 0.6, and
    # a sun 30 times white.
    out = bytearray(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n" + f"-Y {H} +X {W}\n".encode())
    for y in range(H):
        for x in range(W):
            if math.hypot(x - 110, y - 40) < 12:
                out += rgbe(30.0, 28.0, 22.0)
            else:
                v = 0.05 + 0.55 * y / (H - 1)
                out += rgbe(v * 0.6, v * 0.8, v)
    return bytes(out)


def jp2():
    from PIL import Image

    img = Image.new("RGB", (W, H))
    bars = [(220, 60, 50), (240, 200, 40), (60, 170, 90), (40, 90, 220)]
    img.putdata([bars[x * 4 // W] for y in range(H) for x in range(W)])
    path = os.path.join(HERE, "g-bars.jp2")
    img.save(path, "JPEG2000", irreversible=False)


def main():
    os.makedirs(HERE, exist_ok=True)
    write("a-sweep.tga", tga())
    write("b-disc.ico", ico())
    write("c-ramp.qoi", qoi())
    write("d-squares.dds", dds())
    write("e-ramp.exr", exr())
    write("f-sun.hdr", hdr())
    jp2()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
