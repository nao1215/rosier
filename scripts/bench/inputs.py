"""Makes the pictures bench.py opens, the same bytes on every run.

Usage: inputs.py [--count N] [--formats]
  Writes into BENCH_DIR (default: the current directory):
    pictures/        the pictures opened one at a time, alone in their folder
                     (a viewer that reads the whole folder, as rosier does,
                     would otherwise also read folder20k below it):
    photo-12mp.jpg   4000 x 3000, like a phone photo
    photo-50mp.jpg   8688 x 5792, like a 50 MP camera
    photo-12mp.heic  the 12 MP picture as HEIC (needs ImageMagick with libheif)
    photo-12mp.png, .tiff, .webp, .avif
                     the 12 MP picture in other formats (ImageMagick)
    anim-100.gif     100 frames of 800 x 600 cut from it, 40 ms each
    folder20k/       N phone photos (default 20,000, about 70 GB)
    formats300/EXT/  with --formats, 300 pictures of 2000 x 1200 in each of
                     PNG, WebP, TIFF, GIF, BMP, TGA, QOI, HEIC, AVIF and
                     JPEG XL (ImageMagick for HEIC, AVIF and QOI, ffmpeg with
                     libjxl for JPEG XL), for the thumbnails of each format
  Files that already exist are kept, so a second run only fills in what is
  missing.

Each JPEG carries what a phone writes: Make, Model, the time it was taken and
a 160 x 120 thumbnail in EXIF, which viewers may show before decoding the
picture. The content is smooth colour with grain, so it compresses like a
photo (about 3.7 MB at 12 MP) instead of like a flat test card.

Needs numpy and Pillow.
"""
import io, os, struct, subprocess, sys
from concurrent.futures import ProcessPoolExecutor
import numpy as np
from PIL import Image

B = os.environ.get("BENCH_DIR", os.getcwd())


def picture(seed, w, h):
    rng = np.random.default_rng(seed)
    base = Image.fromarray(rng.integers(0, 256, (6, 8, 3), np.uint8)).resize((w, h), Image.BICUBIC)
    a = np.asarray(base, np.int16)
    a += rng.integers(-12, 13, (h, w, 1), np.int16)
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def exif(seed, thumb):
    """EXIF (little-endian TIFF): IFD0 with Make, Model and a pointer to the
    Exif IFD (DateTimeOriginal), IFD1 with the JPEG thumbnail."""
    # Ten seconds apart. Photos a second apart are one burst, which the library
    # shows as one tile.
    day, sec = divmod(seed * 10, 86400)
    taken = b"2025:%02d:%02d %02d:%02d:%02d\0" % (1 + day // 28 % 12, 1 + day % 28, sec // 3600, sec // 60 % 60, sec % 60)
    make, model = b"Bench\0", b"Phone 12MP\0"
    # Layout: header 8, IFD0 (3 entries) at 8, Exif IFD (1 entry) after it,
    # IFD1 (3 entries) after that, then the strings and the thumbnail.
    ifd0 = 8
    exif_ifd = ifd0 + 2 + 3 * 12 + 4
    ifd1 = exif_ifd + 2 + 1 * 12 + 4
    data = ifd1 + 2 + 3 * 12 + 4
    make_at, model_at = data, data + len(make)
    taken_at = model_at + len(model)
    thumb_at = taken_at + len(taken)
    e = lambda tag, typ, n, v: struct.pack("<HHII", tag, typ, n, v)
    t = b"II*\0" + struct.pack("<I", ifd0)
    t += struct.pack("<H", 3) + e(0x010F, 2, len(make), make_at) + e(0x0110, 2, len(model), model_at) + e(0x8769, 4, 1, exif_ifd) + struct.pack("<I", ifd1)
    t += struct.pack("<H", 1) + e(0x9003, 2, len(taken), taken_at) + struct.pack("<I", 0)
    t += struct.pack("<H", 3) + e(0x0103, 3, 1, 6) + e(0x0201, 4, 1, thumb_at) + e(0x0202, 4, 1, len(thumb)) + struct.pack("<I", 0)
    t += make + model + taken + thumb
    body = b"Exif\0\0" + t
    return b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body


def jpeg(path, seed, w, h):
    if os.path.exists(path):
        return
    p = picture(seed, w, h)
    small = io.BytesIO()
    p.resize((160, 120), Image.BILINEAR).save(small, "JPEG", quality=80)
    out = io.BytesIO()
    p.save(out, "JPEG", quality=90)
    jpg = out.getvalue()
    tmp = path + ".part"
    with open(tmp, "wb") as f:
        f.write(jpg[:2] + exif(seed, small.getvalue()) + jpg[2:])
    os.replace(tmp, path)


FORMATS = ["png", "webp", "tiff", "gif", "bmp", "tga", "qoi", "heic", "avif", "jxl"]


def formats_one(i):
    """Picture `i` of formats300 in every format, from one PNG."""
    base = f"{B}/formats300/png/{i:03d}.png"
    if not os.path.exists(base):
        picture(5000 + i, 2000, 1200).save(base + ".part", "PNG")
        os.replace(base + ".part", base)
    for ext in FORMATS[1:]:
        path = f"{B}/formats300/{ext}/{i:03d}.{ext}"
        if os.path.exists(path):
            continue
        tmp = f"{B}/formats300/{ext}/{i:03d}.part.{ext}"
        if ext in ("heic", "avif", "qoi"):
            subprocess.run(["magick", base, "-quality", "80", tmp], check=True)
        elif ext == "jxl":
            subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", base, "-c:v", "libjxl", "-distance", "1", tmp], check=True)
        else:
            im = Image.open(base)
            im = im.convert("P", palette=Image.ADAPTIVE) if ext == "gif" else im
            im.save(tmp, {"tiff": "TIFF", "webp": "WEBP", "gif": "GIF", "bmp": "BMP", "tga": "TGA"}[ext], **({"quality": 90} if ext == "webp" else {}))
        os.replace(tmp, path)


def folder_one(i):
    jpeg(f"{B}/folder20k/IMG_{i:05d}.jpg", 1000 + i, 4000, 3000)


def main():
    count = int(sys.argv[sys.argv.index("--count") + 1]) if "--count" in sys.argv else 20000
    if "--formats" in sys.argv:
        for ext in FORMATS:
            os.makedirs(f"{B}/formats300/{ext}", exist_ok=True)
        with ProcessPoolExecutor() as pool:
            list(pool.map(formats_one, range(300), chunksize=8))
        return
    os.makedirs(f"{B}/folder20k", exist_ok=True)
    P = f"{B}/pictures"
    os.makedirs(P, exist_ok=True)
    jpeg(f"{P}/photo-12mp.jpg", 1, 4000, 3000)
    jpeg(f"{P}/photo-50mp.jpg", 2, 8688, 5792)
    src = f"{P}/photo-12mp.jpg"
    for name, args in [
        ("photo-12mp.heic", ["-quality", "80"]),
        ("photo-12mp.png", ["-define", "png:exclude-chunks=date,time"]),
        ("photo-12mp.tiff", []),
        ("photo-12mp.webp", ["-quality", "90"]),
        ("photo-12mp.avif", ["-quality", "80"]),
    ]:
        if not os.path.exists(f"{P}/{name}"):
            subprocess.run(["magick", src, *args, f"{P}/{name}"], check=True)
    anim = f"{P}/anim-100.gif"
    if not os.path.exists(anim):
        # A camera pan over the picture, every frame with its own palette.
        p = Image.open(src).resize((2000, 1500))
        fr = [p.crop((i * 12, i * 9, i * 12 + 800, i * 9 + 600)).convert("P", palette=Image.ADAPTIVE) for i in range(100)]
        fr[0].save(anim, save_all=True, append_images=fr[1:], duration=40, loop=0)
    with ProcessPoolExecutor() as pool:
        for n, _ in enumerate(pool.map(folder_one, range(count), chunksize=64), 1):
            if n % 2000 == 0:
                print(f"{n}/{count}", flush=True)


if __name__ == "__main__":
    main()
