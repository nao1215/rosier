"""Makes the p3-*.heic files here: a flat red, 200, 30, 30 in Display P3,
with the profile in the container as iPhone photos have it. "tagged" says P3
in the HEVC stream too, "untagged" does not, and "grid" is two tiles of the
untagged one, put together as iPhones store a photo.

Usage: make_p3.py <Display P3 .icc>  (needs ffmpeg with libx265)
"""
import os, struct, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SIDE = 64


def box(kind, *body):
    body = b"".join(body)
    return struct.pack(">I", len(body) + 8) + kind + body


def full(kind, version, *body):
    return box(kind, struct.pack(">I", version << 24), *body)


def body_of(data, kind):
    at = data.find(kind)
    size = struct.unpack(">I", data[at - 4 : at])[0]
    return data[at + 4 : at - 4 + size]


def encode(tags):
    """The hvcC and the frame of one flat red picture."""
    params = "log-level=none:range=full:qp=4:info=0"
    flags = []
    if tags:
        prim, trc, matrix = tags
        params += f":colorprim={prim}:transfer={trc}:colormatrix={matrix}"
        flags = ["-color_primaries", prim, "-color_trc", trc, "-colorspace", matrix]
    with tempfile.TemporaryDirectory() as d:
        out = os.path.join(d, "t.mp4")
        subprocess.run(
            ["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"color=c=0xC81E1E:s={SIDE}x{SIDE}:r=1,format=gbrp",
             "-vf", "scale=out_color_matrix=bt601:out_range=pc,format=yuv420p", "-frames:v", "1",
             "-c:v", "libx265", "-tag:v", "hvc1", "-x265-params", params, *flags, out],
            check=True)
        data = open(out, "rb").read()
    return body_of(data, b"hvcC"), body_of(data, b"mdat")


def write(name, icc, tags=None, grid=False):
    hvcc, frame = encode(tags)
    # The properties, numbered from 1: decoder, tile size, profile, grid size.
    props = [box(b"hvcC", hvcc), full(b"ispe", 0, struct.pack(">II", SIDE, SIDE)), box(b"colr", b"prof", icc)]
    items = [(1, b"hvc1", frame, [0x81, 2, 3])]
    refs = b""
    if grid:
        props.append(full(b"ispe", 0, struct.pack(">II", SIDE * 2, SIDE)))
        cells = bytes([0, 0, 0, 1]) + struct.pack(">HH", SIDE * 2, SIDE)
        items += [(2, b"hvc1", frame, [0x81, 2, 3]), (3, b"grid", cells, [4, 3])]
        refs = full(b"iref", 0, box(b"dimg", struct.pack(">HHHH", 3, 2, 1, 2)))
    ftyp = box(b"ftyp", b"heic\0\0\0\0mif1heic")

    def meta(start):
        at, places = start, b""
        for id, _, data, _ in items:
            places += struct.pack(">HHHII", id, 0, 1, at, len(data))
            at += len(data)
        infos = b"".join(full(b"infe", 2, struct.pack(">HH", id, 0), kind + b"\0") for id, kind, _, _ in items)
        uses = b"".join(struct.pack(">HB", id, len(p)) + bytes(p) for id, _, _, p in items)
        return full(
            b"meta", 0,
            full(b"hdlr", 0, b"\0\0\0\0pict" + b"\0" * 13),
            full(b"pitm", 0, struct.pack(">H", items[-1][0])),
            full(b"iloc", 0, b"\x44\x00", struct.pack(">H", len(items)), places),
            full(b"iinf", 0, struct.pack(">H", len(items)), infos),
            refs,
            box(b"iprp", box(b"ipco", *props), full(b"ipma", 0, struct.pack(">I", len(items)), uses)),
        )

    start = len(ftyp) + len(meta(0)) + 8
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(ftyp + meta(start) + box(b"mdat", *(data for _, _, data, _ in items)))


if __name__ == "__main__":
    icc = open(sys.argv[1], "rb").read()
    write("p3-tagged.heic", icc, ("smpte432", "iec61966-2-1", "smpte170m"))
    write("p3-untagged.heic", icc)
    write("p3-grid.heic", icc, grid=True)
