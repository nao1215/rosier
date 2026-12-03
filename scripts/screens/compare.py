#!/usr/bin/env python3
"""Compares screenshots with the approved ones.

    compare.py <approved dir> <new dir> [--diff <dir>] [--max-share PERCENT]

A pixel counts as changed when a channel moved by more than 40 of 255 (text
edges and gradients shift a little between runs). A screen fails when more
than --max-share percent of its pixels changed (default 0.05; two CI runs
match exactly, and switching one sidebar language changes about 0.3%), or its size or
the list of screens differs. For each failing screen, --diff gets a picture
of the new screenshot with the changed pixels in magenta. Needs Pillow.
"""

import argparse
import pathlib
import sys

from PIL import Image, ImageChops


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("approved", type=pathlib.Path)
    p.add_argument("new", type=pathlib.Path)
    p.add_argument("--diff", type=pathlib.Path)
    p.add_argument("--max-share", type=float, default=0.05)
    a = p.parse_args()

    approved = {f.name for f in a.approved.glob("*.png")}
    new = {f.name for f in a.new.glob("*.png")}
    failed = False
    for name in sorted(approved ^ new):
        print(f"{name}: only in {'approved' if name in approved else 'new'} screenshots")
        failed = True
    for name in sorted(approved & new):
        old = Image.open(a.approved / name).convert("RGB")
        cur = Image.open(a.new / name).convert("RGB")
        if old.size != cur.size:
            print(f"{name}: size {cur.size}, approved {old.size}")
            failed = True
            continue
        # Largest channel change per pixel, then which pixels moved enough.
        diff = ImageChops.difference(old, cur)
        moved = max_channel(diff).point(lambda v: 255 if v > 40 else 0)
        count = moved.histogram()[255]
        share = 100.0 * count / (old.width * old.height)
        ok = share <= a.max_share
        print(f"{name}: {share:.3f}% changed {'ok' if ok else 'FAIL'}")
        if not ok:
            failed = True
            if a.diff:
                a.diff.mkdir(parents=True, exist_ok=True)
                marked = cur.copy()
                marked.paste((255, 0, 255), mask=moved)
                marked.save(a.diff / name)
    return 1 if failed else 0


def max_channel(img: Image.Image) -> Image.Image:
    r, g, b = img.split()
    return ImageChops.lighter(ImageChops.lighter(r, g), b)


if __name__ == "__main__":
    sys.exit(main())
