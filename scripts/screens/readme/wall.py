"""Makes the library of the video wall (docs/images/video-wall.webp).

Usage: wall.py <sources dir> <out dir>

Fetches the videos listed under "Video wall" in docs/images/CREDITS.md from
Wikimedia Commons, about 1 GB, and cuts each to several shapes, 113 clips in
all. No two have the same shape, and those of one video are far apart. Videos
already there are kept. Commons limits how much one asks of it, so the first run
takes an hour, most of it waiting. Needs ffmpeg.
"""
import os, random, re, subprocess, sys, time, urllib.error, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
AGENT = {"User-Agent": "readme-sample-collector/1.0"}
# For each video, how its title begins, the name of its clips, where in the
# picture its subject is (0 to 1) and the shapes to cut (width over height).
CLIPS = [
    ("001 Black-headed", "Weaver", 0.47, 0.45, [0.8, 1.5, 1.9]),
    ("002 Northern", "Aurora", 0.8, 0.45, [2.35, 0.62, 1.25]),
    ("002 Red-chested", "Cuckoo", 0.62, 0.45, [1.0, 1.6]),
    ("003 Baby Hippo", "Hippo", 0.5, 0.6, [1.33, 0.75, 2.0]),
    ("004 Pied", "Kingfisher", 0.52, 0.45, [0.74, 1.48]),
    ("005 Baby Olive", "Baboon", 0.5, 0.5, [1.45, 0.7]),
    ("005 Seals", "Seals", 0.5, 0.5, [2.4, 1.1, 1.78]),
    ("007 Silverback", "Gorilla", 0.45, 0.45, [0.72, 1.4, 1.0]),
    ("007 Volcano", "Volcano", 0.5, 0.45, [1.7, 2.2, 0.85]),
    ("010 Baby African", "Elephant", 0.5, 0.6, [1.3, 1.65]),
    ("011 Dark-capped", "Bulbul", 0.45, 0.5, [1.2, 0.68]),
    ("032 Humpback", "Humpback", 0.45, 0.6, [2.1, 1.5]),
    ("040 Eqi", "Glacier", 0.5, 0.6, [0.6, 1.9]),
    ("041 European", "Bee-eaters", 0.42, 0.52, [1.15, 0.78, 1.85]),
    ("042 European", "Dragonfly", 0.6, 0.55, [1.55, 2.3]),
    ("043 Greater", "Flamingo", 0.55, 0.55, [0.9, 1.35, 0.65]),
    ("045 Greater", "Flamingos", 0.5, 0.5, [2.6, 1.05, 1.7]),
    ("053 Pod", "Dolphins", 0.52, 0.5, [1.95, 1.2, 0.82]),
    ("201 Go", "Godafoss", 0.4, 0.45, [1.6, 2.0]),
    ("202 Svartifoss", "Svartifoss", 0.5, 0.5, [0.56, 1.3]),
    ("203 Seljalandsfoss", "Seljalandsfoss", 0.5, 0.5, [0.66, 1.75]),
    ("204 ", "Irarfoss", 0.56, 0.45, [0.7, 1.5]),
    ("4k video", "Sun", 0.5, 0.5, [1.0, 0.88]),
    ("A freezing", "Soap bubble", 0.54, 0.75, [1.02, 0.77]),
    ("Drone video", "Fog", 0.5, 0.5, [2.5, 1.4]),
    ("Duckling", "Duckling", 0.5, 0.5, [1.25, 0.95]),
    ("Geroldsauer", "Waterfall", 0.5, 0.5, [0.58, 1.38]),
    ("Grand Prismatic", "Hot spring", 0.5, 0.5, [1.8, 1.1]),
    ("Jellyfish at Monterey Bay Aquarium 1", "Jellyfish", 0.8, 0.4, [0.64, 1.45]),
    ("Jellyfish at Monterey Bay Aquarium 4", "Crystal jelly", 0.45, 0.45, [1.28, 0.92]),
    ("Jellyfish at Monterey Bay Aquarium 8", "Sea nettles", 0.55, 0.5, [0.69, 1.62, 2.05]),
]


def titles():
    """The files credited under "Video wall"."""
    text = open(os.path.join(ROOT, "docs/images/CREDITS.md"), encoding="utf-8").read()
    section = text.split("\n## Video wall\n", 1)[1].split("\n## ", 1)[0]
    return re.findall(r"^\| (.+?\.(?:webm|ogv)) \|", section, re.M)


def fetch(title, into):
    path = os.path.join(into, title.replace(" ", "_"))
    url = "https://commons.wikimedia.org/wiki/Special:FilePath/" + urllib.parse.quote(title)
    for tries in range(9):
        if os.path.exists(path):
            return path
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=120) as r:
                with open(path + ".part", "wb") as f:
                    while block := r.read(1 << 20):
                        f.write(block)
            os.rename(path + ".part", path)
        except urllib.error.HTTPError as e:
            if e.code != 429 or tries == 8:
                raise
            # It says for how long, ten minutes as a rule.
            time.sleep(min(int(e.headers.get("Retry-After") or 60), 600) + 2)
    raise OSError(f"{title} could not be fetched")


def probe(path):
    """Width, height and seconds."""
    ask = ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height:format=duration", "-of", "csv=p=0", path]
    size, seconds = subprocess.run(ask, capture_output=True, text=True, check=True).stdout.split()
    w, h = size.split(",")[:2]
    return int(w), int(h), float(seconds)


def plan(paths):
    """The clips in the order they show: (path, name, x, y, shape, which, of, w, h, seconds)."""
    left = []
    for start, name, x, y, shapes in CLIPS:
        path = next(p for t, p in paths.items() if t.startswith(start))
        w, h, seconds = probe(path)
        if seconds > 14:
            others = [s for s in (0.8, 1.6, 1.15, 2.1, 0.67, 1.38) if min(abs(s - a) / a for a in shapes) > 0.13]
            shapes = shapes + others[:2]
        left += [(path, name, x, y, s, k, len(shapes), w, h, seconds) for k, s in enumerate(shapes)]
    rng = random.Random(3)
    rng.shuffle(left)
    left.sort(key=lambda c: c[5])
    order = []
    while left:
        recent, last = [c[1] for c in order[-26:]], order[-1][4] if order else 1.5
        near = [c for c in left[:14] if c[1] not in recent] or [c for c in left if c[1] not in recent[-12:]] or left
        # A tall one after a wide one.
        clip = max(near[:8], key=lambda c: abs(c[4] - last) + (0.6 if c[5] == left[0][5] else 0))
        order.append(clip)
        left.remove(clip)
    return order


def cut(n, clip, out):
    path, name, x, y, shape, k, of, w, h, seconds = clip
    # A little different for every clip, so that no two have the same.
    shape *= 1 + ((n * 37) % 11 - 5) * 0.006
    zoom = 1 if k == 0 else 0.86
    ch = (h if shape <= w / h else w / shape) * zoom
    cw = min(w, ch * shape)
    left, top = min(max(x * w - cw / 2, 0), w - cw), min(max(y * h - ch / 2, 0), h - ch)
    high = min(ch, 1080 if shape < 1.3 else 900)
    size = f"{int(high * shape) // 2 * 2}:{int(high) // 2 * 2}"
    at = 0 if seconds < 9 else seconds * 0.72 * k / of
    vf = f"crop={int(cw) // 2 * 2}:{int(ch) // 2 * 2}:{int(left)}:{int(top)},scale={size}:flags=lanczos,setsar=1"
    to = os.path.join(out, f"{n + 1:03d} {name}{f' {k + 1}' if k else ''}.mp4")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", str(at), "-t", "12", "-i", path, "-an", "-vf", vf, "-r", "30", "-c:v", "libx264", "-crf", "20", "-preset", "fast", "-pix_fmt", "yuv420p", "-movflags", "+faststart", to], check=True)


def main():
    sources, out = sys.argv[1:]
    os.makedirs(sources, exist_ok=True)
    os.makedirs(out, exist_ok=True)
    paths = {t: fetch(t, sources) for t in titles()}
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda a: cut(*a, out), enumerate(plan(paths))))


if __name__ == "__main__":
    main()
