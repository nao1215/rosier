"""Makes a comic library like a long-kept manga collection, the same bytes on
every run, for measuring rosier on a library of books.

Usage: comics.py [--series N] [--jobs J] [--pdf N]
  Writes into BENCH_DIR (default: the current directory)/comics/:
    N series folders (default 2,000), each with 1 to 5 volumes. Each volume
    is 30 to 60 pages of 1000 x 1440 greyscale-ish JPEG, packed as
      CBZ (most), CB7 stored or compressed solid, RAR 5, RAR 4 split in two volumes the old way
      (book.rar, book.r00), RAR 5 split in two (book.part1.rar,
      book.part2.rar), or a folder of pictures.
  With --pdf N, writes N PDF books of 40 pages instead, into
  BENCH_DIR/comics-pdf/: each page a JPEG as a scanned comic's PDF holds.
  The covers are all different. Inner pages come from a pool of a few
  hundred, so making the library takes minutes. Every page still decodes
  as a full picture. Volumes that already exist are kept, so a second run
  only fills in what is missing.

Needs numpy, Pillow, 7z (CB7) and rars (cargo install rars-cli).
"""
import argparse, io, os, shutil, subprocess, sys, zipfile
from concurrent.futures import ProcessPoolExecutor
import numpy as np
from PIL import Image

B = os.environ.get("BENCH_DIR", os.getcwd())
ROOT = os.path.join(B, "comics")
W, H = 1000, 1440
POOL = 400


def page(seed, cover=False):
    """A page with panels, tones and ink, compressing like a scanned page."""
    rng = np.random.default_rng(seed)
    a = np.full((H, W), 245, np.float32)
    # Panels: a few rows split into columns, each with a tone and some ink.
    y = 40
    while y < H - 120:
        h = int(rng.integers(220, 420))
        h = min(h, H - 40 - y)
        cols = int(rng.integers(1, 4))
        x = 40
        for c in range(cols):
            w = (W - 80) // cols - 12
            tone = float(rng.integers(150, 250))
            a[y : y + h, x : x + w] = tone
            # Ink strokes.
            for _ in range(int(rng.integers(8, 30))):
                yy = int(rng.integers(y, y + h - 4))
                xx = int(rng.integers(x, x + w - 40))
                a[yy : yy + int(rng.integers(2, 6)), xx : xx + int(rng.integers(20, w // 2))] = float(rng.integers(0, 60))
            a[y : y + 4, x : x + w] = 20
            a[y + h - 4 : y + h, x : x + w] = 20
            a[y : y + h, x : x + 4] = 20
            a[y : y + h, x + w - 4 : x + w] = 20
            x += w + 12
        y += h + 16
    a += rng.normal(0, 6, a.shape)
    rgb = np.stack([a, a, a], axis=-1)
    if cover:
        # Covers are in colour.
        tint = rng.integers(0, 256, 3).astype(np.float32)
        rgb = rgb * 0.55 + tint * 0.45
    img = Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8))
    out = io.BytesIO()
    img.save(out, "JPEG", quality=85)
    return out.getvalue()


def pool_page(k):
    path = os.path.join(ROOT, ".pool", f"{k:04}.jpg")
    if not os.path.exists(path):
        data = page(1_000_000 + k)
        with open(path + ".tmp", "wb") as f:
            f.write(data)
        os.replace(path + ".tmp", path)
    return path


SERIES_WORDS = ["Blue", "Night", "海辺の", "Iron", "星の", "Garden", "Last", "Café", "龍", "Winter", "Paper", "旅人", "Echo", "Silver"]
SERIES_TAIL = ["Diaries", "Academy", "物語", "Quest", "Road", "日和", "Chronicle", "Kids", "Station", "Hearts"]


def series_name(s):
    rng = np.random.default_rng(7_000_000 + s)
    a, b = rng.choice(SERIES_WORDS), rng.choice(SERIES_TAIL)
    return f"{s:04} {a} {b}"


def kind(s, v):
    """How volume v of series s is packed."""
    r = (s * 7919 + v * 104729) % 100
    if r < 70:
        return "cbz"
    if r < 75:
        return "cb7"
    if r < 80:
        return "cb7-solid"
    if r < 90:
        return "rar"
    if r < 93:
        return "rar4-split"
    if r < 95:
        return "rar5-split"
    return "folder"


def volume(args):
    s, v = args
    rng = np.random.default_rng(9_000_000 + s * 10 + v)
    folder = os.path.join(ROOT, series_name(s))
    os.makedirs(folder, exist_ok=True)
    stem = f"{series_name(s)} v{v:02}"
    k = kind(s, v)
    target = {
        "cbz": stem + ".cbz",
        "cb7": stem + ".cb7",
        "cb7-solid": stem + ".cb7",
        "rar": stem + ".cbr",
        "rar4-split": stem + ".rar",
        "rar5-split": stem + ".part01.rar",
        "folder": stem,
    }[k]
    if os.path.exists(os.path.join(folder, target)):
        return 0
    n = int(rng.integers(30, 61))
    work = os.path.join(ROOT, ".work", f"{s}-{v}")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    names = []
    for p in range(n):
        name = f"{p + 1:03}.jpg"
        dst = os.path.join(work, name)
        if p == 0:
            with open(dst, "wb") as f:
                f.write(page(s * 10 + v, cover=True))
        else:
            os.link(pool_page(int(rng.integers(0, POOL))), dst)
        names.append(name)
    out = os.path.join(folder, target)
    tmp = out + ".tmp"
    if k == "cbz":
        with zipfile.ZipFile(tmp, "w", zipfile.ZIP_STORED) as z:
            for name in names:
                z.write(os.path.join(work, name), name)
        os.replace(tmp, out)
    elif k in ("cb7", "cb7-solid"):
        # Stored, or compressed as one solid block as 7-Zip makes by default.
        level = ["-mx0"] if k == "cb7" else ["-mx5", "-ms=on"]
        subprocess.run(["7z", "a", "-t7z", *level, "-bd", "-y", os.path.abspath(tmp)] + names, cwd=work, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.replace(tmp, out)
    elif k == "rar":
        subprocess.run(["rars", "add", "--store", "--progress", "never", "--threads", "1", os.path.abspath(tmp)] + names, cwd=work, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.replace(tmp, out)
    elif k in ("rar4-split", "rar5-split"):
        fmt = "rar40" if k == "rar4-split" else "rar50"
        # Two volumes: half the pages' size each.
        size = sum(os.path.getsize(os.path.join(work, x)) for x in names) // 2 + 65536
        base = os.path.join(os.path.abspath(work), "out.rar" if k == "rar4-split" else "out.part1.rar")
        subprocess.run(
            ["rars", "add", "--format", fmt, "--store", "--progress", "never", "--threads", "1", "--volume-size", str(size), base] + names,
            cwd=work, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        # rars names the volumes as WinRAR does: keep its names, with the
        # book's stem. The first volume goes last, as the one checked for.
        made = sorted((f for f in os.listdir(work) if f.startswith("out.")), key=lambda f: f == os.path.basename(base))
        for f in made:
            os.replace(os.path.join(work, f), os.path.join(folder, stem + f[len("out"):]))
    else:
        dst = out + ".tmpdir"
        shutil.rmtree(dst, ignore_errors=True)
        shutil.copytree(work, dst, copy_function=os.link)
        os.replace(dst, out)
    shutil.rmtree(work, ignore_errors=True)
    return n


def pdf_volume(v):
    """PDF book v: 40 pages, the cover first, each page a JPEG."""
    out = os.path.join(B, "comics-pdf", f"pdf v{v:03}.pdf")
    if os.path.exists(out):
        return 0
    rng = np.random.default_rng(5_000_000 + v)
    pages = [Image.open(io.BytesIO(page(8_000_000 + v, cover=True)))]
    pages += [Image.open(pool_page(int(rng.integers(0, POOL)))) for _ in range(39)]
    pages[0].save(out + ".tmp", "PDF", save_all=True, append_images=pages[1:], resolution=150)
    os.replace(out + ".tmp", out)
    return len(pages)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--series", type=int, default=2000)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--pdf", type=int, default=0)
    a = ap.parse_args()
    if a.pdf:
        os.makedirs(os.path.join(ROOT, ".pool"), exist_ok=True)
        os.makedirs(os.path.join(B, "comics-pdf"), exist_ok=True)
        with ProcessPoolExecutor(a.jobs) as ex:
            list(ex.map(pool_page, range(POOL), chunksize=8))
            pages = sum(ex.map(pdf_volume, range(1, a.pdf + 1)))
        print(f"{a.pdf} PDF books, {pages} new pages in {os.path.join(B, 'comics-pdf')}", file=sys.stderr)
        return
    for d in (".pool", ".work"):
        os.makedirs(os.path.join(ROOT, d), exist_ok=True)
    with ProcessPoolExecutor(a.jobs) as ex:
        list(ex.map(pool_page, range(POOL), chunksize=8))
        jobs = []
        for s in range(a.series):
            vols = 1 + (s * 31 % 5)
            jobs += [(s, v + 1) for v in range(vols)]
        pages = sum(ex.map(volume, jobs, chunksize=4))
    shutil.rmtree(os.path.join(ROOT, ".work"), ignore_errors=True)
    print(f"{len(jobs)} volumes, {pages} new pages in {ROOT}", file=sys.stderr)


if __name__ == "__main__":
    main()
