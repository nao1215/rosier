"""Charts for the README from open.json (JPEG, HEIC and the other formats) and
folder.json in BENCH_DIR (medians, seconds).

Usage: chart.py [out dir]
"""
import json, statistics as st, sys
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

import os
B = os.environ.get("BENCH_DIR", os.getcwd())
OUT = sys.argv[1] if len(sys.argv) > 1 else f"{B}/out"
NAMES = {"rosier": "Rosier", "nsxiv": "nsxiv", "imv": "imv", "pqiv": "pqiv", "feh": "feh", "qimgv": "qimgv",
         "qview": "qView", "geeqie": "geeqie", "gwenview": "Gwenview", "loupe": "Loupe"}
# What a viewer cannot do, shown in place of its bar so the chart says so.
CANT_OPEN_HEIC = {"qimgv": "can't open HEIC"}
# qimgv opened these as an empty window; its time is of that window.
CANT_OPEN = {f: {"qimgv": f"can't open {n}"} for f, n in
             [("photo-12mp.tiff", "TIFF"), ("photo-12mp.webp", "WebP"), ("photo-12mp.avif", "AVIF")]}
NO_GRID = {a: "no thumbnail grid" for a in ("imv", "qview", "geeqie", "loupe")}
# One set of files for a light page and one for a dark page (names ending in
# "-dark"), each on the page color of GitHub's theme.
THEMES = {
    "": {"page": "#ffffff", "ink": "#343a42", "soft": "#59636e", "ours": "#2a5caa", "other": "#b6bdc6", "on_bar": "#1f2328", "on_ours": "#ffffff", "line": "#d1d9e0"},
    "-dark": {"page": "#0d1117", "ink": "#dde3ea", "soft": "#a5aeb8", "ours": "#588fe4", "other": "#5d6671", "on_bar": "#f0f6fc", "on_ours": "#0d1117", "line": "#3d444d"},
}
plt.rcParams.update({"font.family": "DejaVu Sans"})
# The README shows a chart 830 px wide. Sizes are in those pixels, and the file
# has twice as many each way.
WIDTH, DPI = 830, 200


def median(runs):
    """The median of the runs that finished, or None when none did."""
    done = [t for t in runs if t is not None]
    return st.median(done) if done else None

def panel(ax, look, title, data, xmax, missing={}, timeout="not shown in time", unit="s", digits=2):
    """One chart: a bar per viewer, best first, then those with none and why
    (`missing`, or a timeout when none of its runs finished)."""
    values = {a: None if a in missing else median(data[a]) for a in NAMES if a in data or a in missing}
    apps = sorted(values, key=lambda a: (values[a] is None, values[a] or 0))
    for y, a in enumerate(reversed(apps)):
        v, ours = values[a], a == "rosier"
        ax.text(-0.03 * xmax, y, NAMES[a], va="center", ha="right", fontsize=9.4, color=look["ink"])
        if v is None:
            ax.text(0, y, missing.get(a, timeout), va="center", fontsize=8.6, color=look["soft"])
            continue
        # A bar past the axis is cut at its end, its value written inside.
        cut = v > xmax
        ax.barh(y, min(v, xmax), height=0.62, color=look["ours" if ours else "other"], edgecolor="none")
        ax.text(xmax * 0.97 if cut else v + xmax * 0.025, y, f"{v:.{digits}f} {unit}" + (" ▸" if cut else ""), va="center",
                ha="right" if cut else "left", fontsize=9.4, color=look["ink" if not cut else "on_ours" if ours else "on_bar"])
    ax.set_ylim(-0.6, len(apps) - 0.4)
    ax.set_xlim(0, xmax)
    ax.set_title(title, loc="left", fontsize=9.8, color=look["ink"], pad=5)
    ax.set_xticks([])
    ax.set_yticks([])
    for s in ax.spines.values():
        s.set_visible(False)

def draw(name, heading, panels, rows, out=None):
    """Saves <name>.png and <name>-dark.png: `heading` over `panels`, each the
    arguments of `panel` after the look, with room for `rows` bars."""
    height = 86 + rows * 25
    for suffix, look in THEMES.items():
        fig, axs = plt.subplots(1, len(panels), figsize=(WIDTH / 100, height / 100), squeeze=False, facecolor=look["page"])
        for ax, (args, kwargs) in zip(axs[0], panels):
            ax.set_facecolor(look["page"])
            panel(ax, look, *args, **kwargs)
        # Each file measures something else, so a line parts it from the one above.
        fig.add_artist(plt.Line2D([0, 1], [1 - 1 / height] * 2, color=look["line"], linewidth=0.8))
        fig.text(12 / WIDTH, 1 - 26 / height, heading, fontsize=11, color=look["ink"], va="center")
        column = 1 / len(panels)
        for k, ax in enumerate(axs[0]):
            ax.set_position([k * column + 92 / WIDTH, 14 / height, column - 108 / WIDTH, 1 - 86 / height])
            if k:
                # Between two charts, before the names of the next.
                fig.add_artist(plt.Line2D([k * column] * 2, [14 / height, 1 - 48 / height], color=look["line"], linewidth=0.8))
        fig.savefig(f"{out or OUT}/{name}{suffix}.png", dpi=DPI, facecolor=look["page"])
        plt.close(fig)

def main():
    data = json.load(open(f"{B}/open.json"))
    runs = "median of 10 runs"
    def widest(of, cases, missing):
        return max(m for f, _ in cases for k, v in of[f].items()
                   if k in NAMES and k not in missing.get(f, {}) and (m := median(v)) is not None) * 1.42
    cases = [("photo-12mp.jpg", "12 MP JPEG"), ("photo-50mp.jpg", "50 MP JPEG"), ("photo-12mp.heic", "12 MP HEIC")]
    missing = {"photo-12mp.heic": CANT_OPEN_HEIC}
    for name, of, heading, extra in [
        ("bench-open", data["open"], f"Seconds from launch to the photo on screen, less is better ({runs})", {}),
        ("bench-memory", data["mem"]["open"], f"Peak memory while opening a photo, less is better ({runs})", {"unit": "MB", "digits": 0}),
    ]:
        xmax = widest(of, cases, missing)
        draw(name, heading, [((title, of[f], xmax, missing.get(f, {})), extra) for f, title in cases], len(NAMES))

    # The other formats are measured only when open.json has them (run-all).
    if all(f in data["open"] for f in CANT_OPEN):
        cases = [("photo-12mp.png", "PNG"), ("photo-12mp.tiff", "TIFF"), ("photo-12mp.webp", "WebP"), ("photo-12mp.avif", "AVIF")]
        xmax = widest(data["open"], cases, CANT_OPEN)
        draw("bench-formats", f"The same 12 MP photo in other formats, seconds from launch ({runs})",
             [((title, data["open"][f], xmax, CANT_OPEN.get(f, {})), {}) for f, title in cases], len(NAMES))

    # The viewers without a grid of thumbnails are left out, and named in the text.
    folder = {k: {a: v for a, v in json.load(open(f"{B}/folder.json"))[k]["folder20k"].items() if a in NAMES}
              for k in ("folder", "folder-warm")}
    # The axis fits all but the slowest viewer, whose bar is cut (pqiv took 12 s,
    # which would leave the others too thin to see).
    times = sorted(m for of in folder.values() for v in of.values() if (m := median(v)) is not None)
    xmax = max(t for t in times if t <= 4 * times[len(times) // 2]) * 1.42
    # feh did not show the folder within 180 s the first time, so its second
    # time is not run (each try would take 3 minutes).
    draw("bench-folder", f"Seconds from launch to a folder of 20,000 photos, less is better ({runs})",
         [(("First time, no thumbnails yet", folder["folder"], xmax, {}, "nothing in 180 s"), {}),
          (("Again, thumbnails cached", folder["folder-warm"], xmax, {"feh": "not run"}), {})], len(folder["folder"]))
    print("ok")

if __name__ == "__main__":
    main()
