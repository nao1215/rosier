"""Collects the README's sample pictures and makes the 23,112-photo library.

Usage: collect.py <out dir> [--count N]

  <out dir>/sources/<section>/  the pictures credited in docs/images/CREDITS.md
                                for the library recording: downloaded from
                                Wikimedia Commons (1920 px wide, a standard size) and
                                Unsplash, the wallpapers copied from
                                /usr/share/backgrounds (their packages must be
                                installed)
  <out dir>/photos23k/<year>/   N crops of those (default 23,112), the same
                                bytes on every run

Files already there are kept, so a second run only fetches what is missing.
Needs Pillow and curl.
"""
import io, os, random, re, subprocess, sys, time, urllib.parse, urllib.request, glob, shutil
from PIL import Image, ImageOps

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
CREDITS = os.path.join(ROOT, "docs/images/CREDITS.md")
# The sections whose pictures the library recording is cut from.
# Portraits, flowers, the sea, owls and turtles must all show in it.
SECTIONS = ["Travel", "Sea & Sky", "Flowers", "Wallpapers", "Portraits", "Also in the 23,112-photo recording",
            "Owls", "Turtles"]
AGENT = {"User-Agent": "readme-sample-collector/1.0"}


def sources():
    """(section, kind, reference, file name) for each credited picture."""
    out, sec = [], None
    for line in open(CREDITS, encoding="utf-8"):
        if line.startswith("## ") or line.startswith("### "):
            sec = line.lstrip("#").strip()
            continue
        if sec not in SECTIONS:
            continue
        # Names may hold parentheses ("Lac_d'Aumar_(10).jpg"): read up to the extension.
        for f in re.findall(r"commons\.wikimedia\.org/wiki/File:(.+?\.(?:jpe?g|JPE?G|png|PNG|tiff?|webp))", line):
            name = urllib.parse.unquote(f)
            out.append((sec, "commons", name, name.replace(" ", "_")))
        for u in re.findall(r"unsplash\.com/photos/([A-Za-z0-9_-]+)", line):
            # Portraits name the file in the first column.
            first = line.split("|")[1].strip() if line.startswith("|") else ""
            name = first if first.lower().endswith(".jpg") else f"unsplash-{u}.jpg"
            out.append((sec, "unsplash", u, name))
        m = re.match(r"\| ([^|]+\.(?:png|jpg|jpeg)) \|.*\| ([a-z0-9-]*wallpapers[a-z0-9-]*) \|", line) or re.match(
            r"\| ([^|]+\.(?:png|jpg)) \| Debian package `([^`]+)`", line)
        if m:
            out.append((sec, "local", m.group(1).strip(), m.group(1).strip()))
    seen, uniq = set(), []
    for s in out:
        if (s[1], s[2]) not in seen:
            seen.add((s[1], s[2]))
            uniq.append(s)
    return uniq


def fetch(kind, ref):
    if kind == "commons":
        # A standard thumbnail width (mediawiki.org Common_thumbnail_sizes);
        # other widths are refused with 429.
        url = "https://commons.wikimedia.org/wiki/Special:FilePath/" + urllib.parse.quote(ref.replace(" ", "_")) + "?width=1920"
    else:
        # The download link wants a login; the photo's page names the image
        # itself in og:image.
        # urllib's request is refused (401) after the redirect; curl's is not.
        page = subprocess.run(["curl", "-sL", "-A", AGENT["User-Agent"], f"https://unsplash.com/photos/{ref}"],
                              capture_output=True, text=True, check=True).stdout
        m = re.search(r'property="og:image" content="(https://images\.unsplash\.com/[^"?]+)', page) or re.search(
            r'content="(https://images\.unsplash\.com/[^"?]+)[^"]*" property="og:image"', page)
        if not m:
            raise RuntimeError(f"no image on the Unsplash page of {ref}")
        url = m.group(1) + "?w=1920&q=90&fm=jpg"
    for attempt in range(6):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=60) as r:
                return r.read()
        except Exception as e:  # rate limits and timeouts: wait and try again
            print(f"  retry {ref}: {e}", flush=True)
            time.sleep(30 * (attempt + 1))
    raise RuntimeError(f"could not fetch {ref}")


def collect(out):
    have = []
    for sec, kind, ref, name in sources():
        d = os.path.join(out, "sources", re.sub(r"[^A-Za-z0-9]+", "-", sec).strip("-").lower())
        os.makedirs(d, exist_ok=True)
        path = os.path.join(d, name)
        if not os.path.exists(path):
            if kind == "local":
                hits = glob.glob(f"/usr/share/backgrounds/**/{ref}", recursive=True)
                if not hits:
                    print(f"missing wallpaper {ref} (install its package)", flush=True)
                    continue
                shutil.copy(hits[0], path)
            else:
                data = fetch(kind, ref)
                with open(path + ".part", "wb") as f:
                    f.write(data)
                os.replace(path + ".part", path)
                time.sleep(3)
            print(f"got {sec}: {name}", flush=True)
        have.append(path)
    return sorted(have)


def crops(out, files, count):
    """count crops of the pictures, spread over year folders like a phone's."""
    rng = random.Random(23112)
    pics = []
    for f in files:
        im = ImageOps.exif_transpose(Image.open(f)).convert("RGB")
        im.thumbnail((2400, 2400))
        pics.append(im)
    shapes = [(4, 3), (3, 2), (16, 9), (1, 1), (3, 4), (2, 3)]
    for i in range(count):
        path = os.path.join(out, "photos23k", str(2015 + i * 11 // count), f"IMG_{i:05d}.jpg")
        im = pics[rng.randrange(len(pics))]
        w, h = rng.choice(shapes)
        scale = rng.uniform(0.35, 0.9)
        cw = int(min(im.width, im.height * w / h) * scale)
        ch = int(cw * h / w)
        x, y = rng.randrange(im.width - cw + 1), rng.randrange(im.height - ch + 1)
        if os.path.exists(path):
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        tile = im.crop((x, y, x + cw, y + ch))
        tile.thumbnail((1600, 1600))
        tile.save(path, "JPEG", quality=85)
        if (i + 1) % 2000 == 0:
            print(f"{i + 1}/{count}", flush=True)


def main():
    out = sys.argv[1]
    count = int(sys.argv[sys.argv.index("--count") + 1]) if "--count" in sys.argv else 23112
    files = collect(out)
    print(f"{len(files)} source pictures", flush=True)
    crops(out, files, count)


if __name__ == "__main__":
    main()
