#!/usr/bin/env python3
"""Makes the 360° and 180° samples the sphere spec opens.

    python3 tests/screens/sphere/make.py

- room.jpg: a 360° picture (2048 x 1024, equirectangular) with Google's
  Photo Sphere XMP, so rosier opens it looked around in.
- stage_180_LR.webm: a VR180 video, the two eyes side by side (1024 x 512),
  named as VR players read it. It runs 10 minutes at one frame a second, so
  the spec never reaches its end and moves on to the next file. The right eye is tinted red, so a shot shows
  which eye is on screen.

Each picture is a room drawn on the sphere: a sky above, a floor below, a
grid line every 30 degrees, and the direction written at each quarter.
Needs Pillow and ffmpeg (with libvpx).
"""

import math
import os
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
# BACK is written at both edges, which meet behind.
LABELS = {0: "FRONT", 90: "RIGHT", 180: "BACK", -180: "BACK", -90: "LEFT"}


def room(width, height, lon_span, tint=None):
    """An equirectangular room `lon_span` degrees across, centred on front."""
    img = Image.new("RGB", (width, height))
    px = img.load()
    for y in range(height):
        lat = 90 - 180 * (y + 0.5) / height
        for x in range(width):
            if lat > 0:
                t = lat / 90
                c = (int(90 + 60 * t), int(150 + 60 * t), 235)
            else:
                t = -lat / 90
                c = (int(150 - 60 * t), int(110 - 40 * t), int(70 - 30 * t))
            px[x, y] = c
    d = ImageDraw.Draw(img)
    per_deg = width / lon_span
    lon0 = -lon_span / 2
    for lon in range(-180, 181, 30):
        if lon0 <= lon <= -lon0:
            x = (lon - lon0) * per_deg
            d.line([(x, 0), (x, height)], fill=(255, 255, 255), width=3)
    for lat in range(-60, 61, 30):
        y = (90 - lat) / 180 * height
        d.line([(0, y), (width, y)], fill=(255, 255, 255), width=1 if lat else 4)
    font = ImageFont.load_default(size=max(16, height // 14))
    for lon, text in LABELS.items():
        if lon0 <= lon <= -lon0:
            x = (lon - lon0) * per_deg
            d.text((x, height * 0.42), text, fill=(20, 20, 20), font=font, anchor="mm")
    # A sun high up and to the right of front, a box on the floor to the left.
    sx, sy = (30 - lon0) * per_deg, (90 - 50) / 180 * height
    r = height / 18
    d.ellipse([sx - r, sy - r, sx + r, sy + r], fill=(255, 220, 60))
    bx, by = (-40 - lon0) * per_deg, (90 + 35) / 180 * height
    d.rectangle([bx - r, by - r, bx + r, by + r], fill=(200, 40, 160))
    if tint:
        img = Image.blend(img, Image.new("RGB", img.size, tint), 0.45)
    return img


XMP = (
    b'<?xpacket begin="\xef\xbb\xbf" id="W5M0MpCehiHzreSzNTczkc9d"?>'
    b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
    b'<rdf:Description rdf:about="" xmlns:GPano="http://ns.google.com/photos/1.0/panorama/"'
    b' GPano:ProjectionType="equirectangular" GPano:UsePanoramaViewer="True"'
    b' GPano:FullPanoWidthPixels="2048" GPano:FullPanoHeightPixels="1024"/>'
    b'</rdf:RDF></x:xmpmeta><?xpacket end="w"?>'
)


def with_xmp(jpeg):
    """`jpeg` with an APP1 XMP segment right after its SOI marker."""
    body = b"http://ns.adobe.com/xap/1.0/\x00" + XMP
    seg = b"\xff\xe1" + (len(body) + 2).to_bytes(2, "big") + body
    return jpeg[:2] + seg + jpeg[2:]


def main():
    out = os.path.join(HERE, "room.jpg")
    with tempfile.TemporaryDirectory() as tmp:
        plain = os.path.join(tmp, "room.jpg")
        room(2048, 1024, 360).save(plain, quality=90)
        with open(plain, "rb") as f:
            data = with_xmp(f.read())
        with open(out, "wb") as f:
            f.write(data)
        eyes = Image.new("RGB", (1024, 512))
        eyes.paste(room(512, 512, 180), (0, 0))
        eyes.paste(room(512, 512, 180, tint=(255, 0, 0)), (512, 0))
        frame = os.path.join(tmp, "eyes.png")
        eyes.save(frame)
        video = os.path.join(HERE, "stage_180_LR.webm")
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-loop", "1", "-i", frame, "-t", "600", "-r", "1", "-g", "600",
             "-c:v", "libvpx", "-crf", "6", "-b:v", "2M", "-threads", "1", "-pix_fmt", "yuv420p", video],
            check=True,
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
