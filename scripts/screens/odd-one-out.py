#!/usr/bin/env python3
"""Lists the approved pictures that look unlike the same one of the other systems.

A key or click that a runner misses leaves the app on another screen, and
`kago snapshot update` approves that as well. The systems draw text and the
window differently, so the pictures are compared small, against the median of
them all. Exits with 1 when one is far off.

    python3 scripts/screens/odd-one-out.py [--all]
"""

import glob
import os
import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

ROOT = "tests/screens/__screens__/"
# Not Wayland, where the content starts higher without a title bar of the app.
SYSTEMS = ["linux-x11", "macos", "windows"]
# The part of a picture that may differ. The wheel scrolls further on one system than on
# another, and a window of its own is not at the same place.
FAR = 0.3
# These differ for a reason. The first is in a format only one build of libmpv reads, and
# the others follow the scheme of the system.
KNOWN = {"odd-files/shared-grid-tile.png", "scheme/system.png", "scheme/system-again.png"}


def small(path):
    """The picture without its title bar, 64 by 40."""
    image = Image.open(path).convert("RGB")
    w, h = image.size
    return np.asarray(image.crop((0, h // 20, w, h)).resize((64, 40), Image.Resampling.BOX)).astype(int)


def odd(name):
    """How far the system most unlike the others is from them, or None with too few."""
    paths = {s: ROOT + name.replace("SYSTEM", s, 1) for s in SYSTEMS}
    seen = {s: small(p) for s, p in paths.items() if os.path.exists(p)}
    if len(seen) < 3:
        return None
    middle = np.median(np.stack(list(seen.values())), axis=0)
    off = {s: float((np.abs(v - middle).max(2) > 40).mean()) for s, v in seen.items()}
    system = max(off, key=off.get)
    return off[system], system, name.replace("SYSTEM-", "", 1)


def main():
    names = {p[len(ROOT):].replace(s, "SYSTEM", 1) for s in SYSTEMS for p in glob.glob(f"{ROOT}{s}-*/*/*.png")}
    with ProcessPoolExecutor() as pool:
        found = sorted(filter(None, pool.map(odd, sorted(names), chunksize=8)), reverse=True)
    far = [f for f in found if f[0] > FAR and f[2].split("/", 1)[1] not in KNOWN]
    for part, system, name in found if "--all" in sys.argv else far:
        print(f"{part:.3f} {system} {name}")
    sys.exit(bool(far))


if __name__ == "__main__":
    main()
