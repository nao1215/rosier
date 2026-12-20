"""Turns what capture.sh took into the README's pictures and animations.

Usage: cut.py <spec> <capture out dir> <dest dir> [name...]

The spec (media.txt here) lists each picture, one step per line ('#' starts
a comment):

  still <file> <shot> [crop x y w h] [width w] [canvas w h] [quality q]
      <capture out>/<shot>.png, cropped, saved as <file> (.jpg, .png or .webp)
  anim <file> [width w] [crop x y w h] [canvas w h] [quality q]
      starts an animation (.webp, or .mp4 through ffmpeg); the cut lines
      after it make it, in order
  cut <recording> <from s> <to s|end> [caption...]
      the part of <capture out>/<recording>.frames (capture.sh with
      ROSIER_SCREENS_FRAMES=1) between the two times, each frame shown for
      as long as it was on screen; the caption, if any, is drawn in the
      bottom-left corner

canvas centers the picture on a dark background of that size, as the
Microsoft Store wants its screenshots (store.txt).

Only whole frames are cut and nothing is sped up: an animation plays at the
speed it was recorded. With names, only those files are made.
"""
import os, subprocess, sys, tempfile
from PIL import Image, ImageChops, ImageDraw, ImageFont

FONT = "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"
BACKGROUND = (16, 16, 18)


def frames_of(rec):
    """(path, ms) for each frame of a kept recording."""
    durs = [int(x) for x in open(os.path.join(rec, "durations"))]
    return [(os.path.join(rec, f"{i:06d}.png"), d) for i, d in enumerate(durs)]


def caption(im, text):
    d = ImageDraw.Draw(im, "RGBA")
    size = max(14, im.width // 34)
    font = ImageFont.truetype(FONT, size)
    pad = size // 2
    x0, y0, x1, y1 = d.textbbox((0, 0), text, font=font)
    w, h = x1 - x0 + 2 * pad, y1 - y0 + 2 * pad
    left, top = size, im.height - size - h
    d.rounded_rectangle((left, top, left + w, top + h), radius=pad, fill=(0, 0, 0, 170))
    d.text((left + pad - x0, top + pad - y0), text, font=font, fill=(255, 255, 255, 255))


def shape(im, crop, width, canvas=None):
    if crop:
        x, y, w, h = crop
        im = im.crop((x, y, x + w, y + h))
    if width and im.width != width:
        im = im.resize((width, round(im.height * width / im.width)), Image.LANCZOS)
    if canvas:
        cw, ch = canvas
        if im.width > cw or im.height > ch:
            sys.exit(f"{im.width}x{im.height} does not fit a {cw}x{ch} canvas")
        back = Image.new("RGB", canvas, BACKGROUND)
        back.paste(im, ((cw - im.width) // 2, (ch - im.height) // 2))
        im = back
    return im


def save_mp4(dest, frames, durs):
    """Frames shown for durs ms each, as H.264 that the Store and players take."""
    with tempfile.TemporaryDirectory() as tmp:
        lines = []
        for i, (im, d) in enumerate(zip(frames, durs)):
            # Names relative to the listing, so no quote in TMPDIR reaches it.
            name = f"{i:06d}.png"
            im.save(os.path.join(tmp, name))
            lines += [f"file '{name}'", f"duration {d / 1000:.3f}"]
        # The concat demuxer drops the last duration without the file again.
        lines.append(f"file '{name}'")
        listing = os.path.join(tmp, "list.txt")
        with open(listing, "w") as f:
            f.write("\n".join(lines) + "\n")
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i", listing,
                        "-t", f"{sum(durs) / 1000:.3f}", "-vf", "fps=30,pad=ceil(iw/2)*2:ceil(ih/2)*2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "20",
                        "-movflags", "+faststart", dest], check=True)


def make_anim(dest, opts, cuts, src):
    frames, durs = [], []
    for rec, start, end, text in cuts:
        t = 0
        for path, d in frames_of(os.path.join(src, rec + ".frames")):
            a, b = t, t + d
            t = b
            lo, hi = max(a, start), min(b, end)
            if hi <= lo:
                continue
            im = shape(Image.open(path).convert("RGB"), opts.get("crop"), opts.get("width"))
            if text:
                caption(im, text)
            im = shape(im, None, None, opts.get("canvas"))
            if frames and ImageChops.difference(frames[-1], im).getbbox() is None:
                durs[-1] += hi - lo
                continue
            frames.append(im)
            durs.append(hi - lo)
    if dest.endswith(".mp4"):
        save_mp4(dest, frames, durs)
    else:
        frames[0].save(dest, save_all=True, append_images=frames[1:], duration=[round(d) for d in durs], loop=0,
                       quality=opts.get("quality", 70), method=6)
    return f"{frames[0].width}x{frames[0].height}, {len(frames)} frames, {sum(durs) / 1000:.1f} s"


def opts_of(words):
    o, i = {}, 0
    while i < len(words):
        if words[i] == "crop":
            o["crop"] = tuple(int(v) for v in words[i + 1:i + 5])
            i += 5
        elif words[i] == "canvas":
            o["canvas"] = (int(words[i + 1]), int(words[i + 2]))
            i += 3
        else:
            o[words[i]] = int(words[i + 1])
            i += 2
    return o


def main():
    spec, src, out = sys.argv[1:4]
    only = set(sys.argv[4:])
    os.makedirs(out, exist_ok=True)
    jobs = []
    for line in open(spec, encoding="utf-8"):
        w = line.split("#", 1)[0].split()
        if not w:
            continue
        if w[0] == "still":
            jobs.append(("still", w[1], w[2], opts_of(w[3:]), None))
        elif w[0] == "anim":
            jobs.append(("anim", w[1], None, opts_of(w[2:]), []))
        elif w[0] == "cut":
            end = float("inf") if w[3] == "end" else float(w[3]) * 1000
            jobs[-1][4].append((w[1], float(w[2]) * 1000, end, " ".join(w[4:])))
        else:
            sys.exit(f"{spec}: unknown step {w[0]}")
    for kind, name, shot, opts, cuts in jobs:
        if only and name not in only:
            continue
        dest = os.path.join(out, name)
        if kind == "still":
            im = shape(Image.open(os.path.join(src, shot + ".png")).convert("RGB"), opts.get("crop"), opts.get("width"),
                       opts.get("canvas"))
            if name.endswith(".jpg"):
                im.save(dest, quality=opts.get("quality", 88), optimize=True, progressive=True)
            elif name.endswith(".png"):
                im.save(dest, optimize=True)
            else:
                im.save(dest, quality=opts.get("quality", 80), method=6)
            print(f"{name}: {im.width}x{im.height}", flush=True)
        else:
            print(f"{name}: {make_anim(dest, opts, cuts, src)}", flush=True)


if __name__ == "__main__":
    main()
