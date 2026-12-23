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
ACCENT, OTHER, INK, FAINT = "#e8678f", "#9a9aa2", "#8b8b93", "#8b8b9340"
plt.rcParams.update({"font.family": "DejaVu Sans", "font.size": 10, "text.color": INK, "axes.labelcolor": INK,
                     "xtick.color": INK, "ytick.color": INK, "svg.fonttype": "path"})

def median(runs):
    """The median of the runs that finished, or None when none did."""
    done = [t for t in runs if t is not None]
    return st.median(done) if done else None

def panel(ax, title, data, xmax, missing={}, timeout="not shown in time", unit="s", digits=2):
    """One chart: a bar per viewer, or why it has none (`missing`, or a
    timeout when none of its runs finished)."""
    apps = [a for a in NAMES if a in data or a in missing]
    ys = list(range(len(apps)))[::-1]
    for y, a in zip(ys, apps):
        v = None if a in missing else median(data[a])
        if v is None:
            label = missing.get(a, timeout)
            ax.text(0.01 * xmax, y, label, va="center", fontsize=9, color=INK, style="italic")
            continue
        # A bar past the axis is cut at its end, its value written inside.
        cut = v > xmax
        ax.barh(y, min(v, xmax), height=0.56, color=ACCENT if a == "rosier" else OTHER, edgecolor="none")
        ax.text(xmax * 0.985 if cut else v + xmax * 0.015, y, f"{v:.{digits}f} {unit}" + (" ▸" if cut else ""), va="center",
                ha="right" if cut else "left", fontsize=9, color="white" if cut else INK,
                fontweight="bold" if a == "rosier" else "normal")
    ax.set_yticks(ys, [NAMES[a] for a in apps])
    ax.set_ylim(-0.7, len(apps) - 0.4)
    ax.set_xlim(0, xmax)
    ax.set_title(title, loc="left", fontsize=10.5, color=INK, pad=6)
    for s in ["top", "right", "left"]:
        ax.spines[s].set_visible(False)
    ax.spines["bottom"].set_color(FAINT)
    ax.tick_params(axis="y", length=0)
    ax.tick_params(axis="x", colors=INK, labelsize=8)
    ax.grid(False)
    ax.set_axisbelow(True)

def main():
    o = json.load(open(f"{B}/open.json"))["open"]
    fig, axs = plt.subplots(1, 3, figsize=(11, 5.0), sharey=False)
    cases = [("photo-12mp.jpg", "12 MP JPEG (phone photo)"), ("photo-50mp.jpg", "50 MP JPEG (8688 × 5792)"), ("photo-12mp.heic", "12 MP HEIC (iPhone format)")]
    xmax = max(m for f, _ in cases for k, v in o[f].items()
               if k in NAMES and not (f.endswith(".heic") and k in CANT_OPEN_HEIC) and (m := median(v)) is not None) * 1.3
    for ax, (f, title) in zip(axs, cases):
        panel(ax, title, o[f], xmax, CANT_OPEN_HEIC if f.endswith(".heic") else {})
    fig.text(0.01, 0.01, "Seconds from launching with the file to the picture on screen; median of 10, shorter is faster.", fontsize=8.5, color=INK)
    fig.tight_layout(rect=(0, 0.06, 1, 1))
    fig.savefig(f"{OUT}/bench-open.png", transparent=True, dpi=180)

    # The other formats are measured only when open.json has them (run-all).
    if all(f in o for f in CANT_OPEN):
        fig, axs = plt.subplots(1, 4, figsize=(13, 5.0), sharey=False)
        cases = [("photo-12mp.png", "PNG"), ("photo-12mp.tiff", "TIFF"), ("photo-12mp.webp", "WebP"), ("photo-12mp.avif", "AVIF")]
        xmax = max(m for f, _ in cases for k, v in o[f].items()
                   if k in NAMES and k not in CANT_OPEN.get(f, {}) and (m := median(v)) is not None) * 1.3
        for ax, (f, title) in zip(axs, cases):
            panel(ax, f"12 MP {title}", o[f], xmax, CANT_OPEN.get(f, {}))
        fig.text(0.01, 0.01, "The same 12 MP photo in other formats: seconds from launching with the file to the picture on screen; median of 10.", fontsize=8.5, color=INK)
        fig.tight_layout(rect=(0, 0.06, 1, 1))
        fig.savefig(f"{OUT}/bench-formats.png", transparent=True, dpi=180)

    # Memory: the most the viewer's processes held at once while showing it.
    m = json.load(open(f"{B}/open.json"))["mem"]["open"]
    fig, axs = plt.subplots(1, 3, figsize=(11, 5.0), sharey=False)
    cases = [("photo-12mp.jpg", "12 MP JPEG"), ("photo-50mp.jpg", "50 MP JPEG"), ("photo-12mp.heic", "12 MP HEIC")]
    xmax = max(v for f, _ in cases for k, runs in m[f].items()
               if k in NAMES and not (f.endswith(".heic") and k in CANT_OPEN_HEIC) and (v := median(runs)) is not None) * 1.3
    for ax, (f, title) in zip(axs, cases):
        panel(ax, title, m[f], xmax, CANT_OPEN_HEIC if f.endswith(".heic") else {}, unit="MB", digits=0)
    fig.text(0.01, 0.01, "Memory (PSS, MB) of the viewer and the processes it starts, at its peak while opening the photo; median of 10, smaller is better.", fontsize=8.5, color=INK)
    fig.tight_layout(rect=(0, 0.06, 1, 1))
    fig.savefig(f"{OUT}/bench-memory.png", transparent=True, dpi=180)

    f = json.load(open(f"{B}/folder.json"))
    fig, axs = plt.subplots(1, 2, figsize=(9, 5.0))
    # The axis fits all but the slowest viewer, whose bar is cut (pqiv took 12 s,
    # which would leave the others too thin to see).
    times = sorted(m for k in ("folder", "folder-warm") for a, v in f[k]["folder20k"].items()
                   if a in NAMES and (m := median(v)) is not None)
    slow = [t for t in times if t > 4 * times[len(times) // 2]]
    xmax = max(t for t in times if t not in slow) * 1.3
    panel(axs[0], "First time (no thumbnails yet)", f["folder"]["folder20k"], xmax, NO_GRID, "nothing in 180 s")
    # feh did not show the folder within 180 s the first time, so its second
    # time is not run (each try would take 3 minutes).
    panel(axs[1], "Again (thumbnails cached)", f["folder-warm"]["folder20k"], xmax, NO_GRID | {"feh": "not run"})
    fig.text(0.01, 0.01, "Seconds from launching with a folder of 20,000 photos to its first screen of thumbnails; median of 10.", fontsize=8.5, color=INK)
    fig.tight_layout(rect=(0, 0.08, 1, 1))
    fig.savefig(f"{OUT}/bench-folder.png", transparent=True, dpi=180)
    print("ok")

if __name__ == "__main__":
    main()
