"""Makes the books readers.py opens, the same bytes on every run.

Usage: books.py [--pages N]
  Writes N pages (default 200) of 1600 x 2300, packed four ways, into
  BENCH_DIR (default: the current directory)/books/:
    book.cbz         stored, as most CBZ files are
    book.cbr         RAR 5, stored
    book.cb7         7z, one solid block, as 7-Zip makes by default
    book.pdf         each page a JPEG, as a scanned comic's PDF holds
  Books that already exist are kept.

Across the middle of every page runs a band of ten cells that says its number
(see `band` and `read_band`), so readers.py can tell from a screenshot which
page a viewer shows, wherever it puts the page and however large.

Needs numpy, Pillow, 7z and rars (cargo install rars-cli).
"""
import argparse, io, os, shutil, subprocess, time, zipfile
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

B = os.environ.get("BENCH_DIR", os.getcwd())
W, H = 1600, 2300
BITS = 8
MADE = 1_600_000_000
# Colours no page has anywhere else: pages are grey.
FIRST, LAST = (230, 0, 200), (0, 200, 230)
BAND = (H * 45 // 100, H * 55 // 100)


def band(a, number):
    """Draws `number` (0 to 255) into page `a`: a cell of FIRST, eight cells
    white for 1 and black for 0, the highest bit first, a cell of LAST."""
    cells = [FIRST, *[(255,) * 3 if number >> k & 1 else (0,) * 3 for k in reversed(range(BITS))], LAST]
    for k, colour in enumerate(cells):
        a[BAND[0] : BAND[1], W * k // len(cells) : W * (k + 1) // len(cells)] = colour


def read_band(shot):
    """The numbers of the pages in `shot` (rows, columns, RGB), left to
    right. A page half gone or blended with another has none, and a thumbnail
    beside a page is left out."""
    a = shot.astype(np.int16)
    near = lambda c: np.abs(a - np.array(c, np.int16)).max(axis=2) < 60
    first, last = near(FIRST), near(LAST)
    # The row most of whose pixels are of the two end colours.
    rows = np.minimum(first.sum(axis=1), last.sum(axis=1))
    if rows.max(initial=0) < 4:
        return []
    good = np.flatnonzero(rows >= rows.max() * 0.8)
    y = good[len(good) // 2]
    runs = lambda on: [(r[0], r[-1] + 1) for r in np.split(np.flatnonzero(on), np.flatnonzero(np.diff(np.flatnonzero(on)) > 1) + 1) if len(r) > 1]
    found = []
    for x0, x1 in runs(first[y]):
        end = next((r for r in runs(last[y]) if r[0] > x1), None)
        if not end:
            continue
        cell = (end[1] - x0) / (BITS + 2)
        number = 0
        for k in range(BITS):
            light = a[y, int(x0 + cell * (k + 1.5))].mean()
            if 70 < light < 185:
                break
            number = number * 2 + (light > 128)
        else:
            found.append((end[1] - x0, int(number)))
    # Not those in a column of thumbnails beside the page.
    widest = max((w for w, _ in found), default=0)
    return [number for w, number in found if w > widest * 0.6]


def page(number):
    """Page `number` as JPEG: panels, tones and ink with the grain of a scan."""
    rng = np.random.default_rng(11_000_000 + number)
    a = np.full((H, W), 245, np.float32)
    y = 60
    while y < H - 200:
        h = min(int(rng.integers(350, 680)), H - 60 - y)
        cols = int(rng.integers(1, 4))
        w = (W - 120) // cols - 16
        for c in range(cols):
            x = 60 + c * (w + 16)
            a[y : y + h, x : x + w] = 20
            a[y + 6 : y + h - 6, x + 6 : x + w - 6] = float(rng.integers(150, 250))
            for _ in range(int(rng.integers(20, 60))):
                yy, xx = int(rng.integers(y, y + h - 8)), int(rng.integers(x, x + w - 60))
                a[yy : yy + int(rng.integers(3, 9)), xx : min(xx + int(rng.integers(30, w)), x + w)] = float(rng.integers(0, 60))
        y += h + 24
    a += rng.normal(0, 6, a.shape)
    rgb = np.repeat(np.clip(a, 0, 255).astype(np.uint8)[..., None], 3, axis=2)
    band(rgb, number)
    out = io.BytesIO()
    Image.fromarray(rgb).save(out, "JPEG", quality=88)
    return out.getvalue()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pages", type=int, default=200)
    n = ap.parse_args().pages
    assert 1 <= n < 1 << BITS
    root = os.path.join(B, "books")
    work = os.path.join(root, ".work")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    names = [f"{k:03}.jpg" for k in range(1, n + 1)]
    with ProcessPoolExecutor(min(8, os.cpu_count())) as ex:
        for name, data in zip(names, ex.map(page, range(1, n + 1))):
            with open(os.path.join(work, name), "wb") as f:
                f.write(data)
            # 7z and RAR keep the time of each file.
            os.utime(os.path.join(work, name), (MADE, MADE))

    def make(name, how):
        out = os.path.join(root, name)
        if not os.path.exists(out):
            how(out + ".tmp")
            os.replace(out + ".tmp", out)
        print(f"{name}: {os.path.getsize(out) / 1e6:.0f} MB")

    def cbz(out):
        with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as z:
            for name in names:
                z.writestr(zipfile.ZipInfo(name), open(os.path.join(work, name), "rb").read())

    def run(*argv):
        return lambda out: subprocess.run([*argv, os.path.abspath(out), *names], cwd=work, check=True, stdout=subprocess.DEVNULL)

    def pdf(out):
        pages = [Image.open(os.path.join(work, name)) for name in names]
        pages[0].save(out, "PDF", save_all=True, append_images=pages[1:], resolution=150,
                      creationDate=time.gmtime(MADE), modDate=time.gmtime(MADE))

    make("book.cbz", cbz)
    make("book.cbr", run("rars", "add", "--store", "--progress", "never"))
    make("book.cb7", run("7z", "a", "-t7z", "-mx5", "-ms=on", "-mmt2", "-bd", "-y"))
    make("book.pdf", pdf)
    shutil.rmtree(work)


if __name__ == "__main__":
    main()
