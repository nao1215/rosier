#!/usr/bin/env python3
"""Deterministic photo-like media; Pillow is the only non-stdlib dependency."""
import hashlib
import io
import json
import os
from pathlib import Path
import random
import shutil
import tempfile
import zipfile

from PIL import Image

VERSION = "v1"
FIXTURES = Path(__file__).resolve().parents[3] / "tests/fixtures"


def photo(size, seed):
    """Colored gradients plus seeded noise at three spatial frequencies."""
    rng = random.Random(seed)
    gradient = Image.linear_gradient("L").resize(size)
    bands = [gradient, gradient.transpose(Image.Transpose.FLIP_TOP_BOTTOM),
             gradient.rotate(90).resize(size)]
    base = Image.merge("RGB", bands)
    for scale, alpha in ((64, .45), (8, .2), (1, .12)):
        dims = (max(1, size[0] // scale), max(1, size[1] // scale))
        noise = Image.frombytes("RGB", dims, rng.randbytes(dims[0] * dims[1] * 3))
        if scale > 1:
            noise = noise.resize(size, Image.Resampling.BILINEAR)
        base = Image.blend(base, noise, alpha)
    return base


def fingerprint():
    h = hashlib.sha256(Path(__file__).read_bytes())
    for p in sorted(FIXTURES.iterdir()):
        if p.suffix in (".mp4", ".mkv", ".webm"):
            h.update(p.name.encode()); h.update(p.read_bytes())
    return h.hexdigest()


def valid(root, digest):
    try:
        manifest = json.loads((root / "manifest.json").read_text())
        return manifest["digest"] == digest and all(
            (root / name).is_file() and (root / name).stat().st_size == size
            for name, size in manifest["files"].items())
    except (OSError, ValueError, KeyError):
        return False


def generate(root):
    small = root / "small"
    for kind, count, dims, suffix in (
        ("jpeg12", 36, (4000, 3000), "jpg"),
        ("jpeg24", 4, (6000, 4000), "jpg"),
        ("png", 4, (4000, 3000), "png"),
        ("tiff", 4, (4000, 3000), "tiff"),
        ("webp", 4, (4000, 3000), "webp"),
    ):
        folder = small / kind; folder.mkdir(parents=True)
        for i in range(count):
            image = photo(dims, 1215 + i)
            options = {"quality": 92} if suffix in ("jpg", "webp") else {}
            image.save(folder / f"{i:03d}.{suffix}", **options)
    misc = small / "misc"; misc.mkdir()
    frames = [photo((640, 480), i) for i in range(4)]
    frames[0].save(misc / "animated.gif", save_all=True, append_images=frames[1:], duration=100, loop=0)
    (misc / "drawing.svg").write_text('<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800"><defs><linearGradient id="g"><stop stop-color="#237"/><stop offset="1" stop-color="#ed9"/></linearGradient></defs><rect width="1200" height="800" fill="url(#g)"/><circle cx="600" cy="400" r="240" fill="#fbc"/></svg>')
    for kind, source in (("gif", misc / "animated.gif"), ("svg", misc / "drawing.svg")):
        folder = small / kind; folder.mkdir()
        for i in range(4): os.link(source, folder / f"{i:03d}{source.suffix}")
    with zipfile.ZipFile(misc / "comic.cbz", "w") as archive:
        for i in range(20):
            buf = io.BytesIO(); photo((1200, 1700), 9000 + i).save(buf, "JPEG", quality=90)
            info = zipfile.ZipInfo(f"{i:03d}.jpg", date_time=(2020, 1, 1, 0, 0, 0))
            archive.writestr(info, buf.getvalue())
    videos = small / "video"; videos.mkdir()
    for p in sorted(FIXTURES.iterdir()):
        if p.suffix in (".mp4", ".mkv", ".webm"):
            shutil.copyfile(p, videos / p.name)
    # The others last a second or so. Named to come last.
    shutil.copyfile(FIXTURES.parent / "screens/replaced/long.webm", videos / "zz-long.webm")
    large = root / "large"; large.mkdir()
    pictures = sorted((small / "jpeg12").iterdir())[:8]
    for i in range(20_000):
        # A few videos ensure kind filtering changes the result set without
        # making initial metadata probing dominate every grid measurement.
        source = videos / "clip.webm" if i % 1000 == 999 else pictures[i % len(pictures)]
        os.link(source, large / f"{i:05d}{source.suffix}")
    # For the justified grid: 200,000 pictures in 16 shapes, from a 3:1
    # panorama to a 1:3 strip, as hard links in folders of 1,000. Each is a
    # real JPEG, so reading its header costs what a photo's does.
    shapes = root / "shapes"
    sources = []
    for k, (w, h) in enumerate([(900, 300), (800, 400), (640, 360), (600, 400), (600, 450), (500, 500),
                                (450, 600), (400, 600), (360, 640), (300, 900), (720, 480), (480, 720),
                                (700, 300), (300, 700), (640, 480), (480, 640)]):
        source = shapes / f"source-{k:02d}.jpg"
        source.parent.mkdir(exist_ok=True)
        photo((w, h), 20_000 + k).save(source, "JPEG", quality=80)
        sources.append(source)
    for i in range(200_000):
        folder = shapes / f"dir{i // 1000:03d}"
        if i % 1000 == 0: folder.mkdir()
        os.link(sources[(i * 7) % len(sources)], folder / f"{i:06d}.jpg")
    for source in sources: source.unlink()
    # Stable dates make date/size sort reproducible, including hard links.
    for p in small.rglob("*"):
        if p.is_file(): os.utime(p, (1_600_000_000, 1_600_000_000))


def make_library():
    cache = Path(os.environ.get("ROSIER_OPBENCH_CACHE", Path.home() / ".cache/rosier-opbench")).expanduser()
    cache.mkdir(parents=True, exist_ok=True)
    root = cache / VERSION
    digest = fingerprint()
    # Serialize concurrent invocations; the manifest is published last.
    import fcntl
    with (cache / ".lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if valid(root, digest): return root
        staging = Path(tempfile.mkdtemp(prefix=f".{VERSION}-", dir=cache))
        try:
            generate(staging)
            files = {str(p.relative_to(staging)): p.stat().st_size for p in sorted(staging.rglob("*")) if p.is_file()}
            (staging / "manifest.json").write_text(json.dumps({"version": VERSION, "digest": digest, "files": files}, indent=2))
            if root.exists(): shutil.rmtree(root)
            staging.rename(root)
        finally:
            if staging.exists(): shutil.rmtree(staging)
    return root


if __name__ == "__main__":
    print(make_library())
