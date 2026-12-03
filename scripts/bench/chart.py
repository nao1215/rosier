"""Charts for the README from open.json and folder.json in BENCH_DIR (medians, seconds).

Usage: chart.py [out dir]
"""
import json, statistics as st, sys
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

import os
B = os.environ.get("BENCH_DIR", os.getcwd())
OUT = sys.argv[1] if len(sys.argv) > 1 else f"{B}/out"
NAMES = {"rosier": "Rosier", "qimgv": "qimgv", "qview": "qView", "gwenview": "Gwenview", "loupe": "Loupe"}
ACCENT, OTHER, INK, FAINT = "#e8678f", "#9a9aa2", "#8b8b93", "#8b8b9340"
plt.rcParams.update({"font.family": "DejaVu Sans", "font.size": 10, "text.color": INK, "axes.labelcolor": INK,
                     "xtick.color": INK, "ytick.color": INK, "svg.fonttype": "path"})

def panel(ax, title, data, xmax, missing=()):
    apps = [a for a in ["rosier", "qimgv", "qview", "gwenview", "loupe"] if a in data or a in missing]
    ys = list(range(len(apps)))[::-1]
    for y, a in zip(ys, apps):
        if a in missing:
            ax.text(0.01 * xmax, y, "can't open", va="center", fontsize=9, color=INK, style="italic")
            continue
        v = st.median(data[a])
        ax.barh(y, v, height=0.56, color=ACCENT if a == "rosier" else OTHER, edgecolor="none")
        ax.text(v + xmax * 0.015, y, f"{v:.2f} s", va="center", fontsize=9, color=INK,
                fontweight="bold" if a == "rosier" else "normal")
    ax.set_yticks(ys, [NAMES[a] for a in apps])
    ax.set_xlim(0, xmax)
    ax.set_title(title, loc="left", fontsize=10.5, color=INK, pad=6)
    for s in ["top", "right", "left"]:
        ax.spines[s].set_visible(False)
    ax.spines["bottom"].set_color(FAINT)
    ax.tick_params(axis="y", length=0)
    ax.tick_params(axis="x", colors=INK, labelsize=8)
    ax.grid(False)
    ax.set_axisbelow(True)

o = json.load(open(f"{B}/open.json"))["open"]
fig, axs = plt.subplots(1, 3, figsize=(11, 2.9), sharey=False)
cases = [("photo-12mp.jpg", "12 MP JPEG (phone photo)"), ("photo-50mp.jpg", "50 MP JPEG (8688 × 5792)"), ("photo-12mp.heic", "12 MP HEIC (iPhone format)")]
xmax = max(st.median(v) for f, _ in cases for v in o[f].values() if v) * 1.3
for ax, (f, title) in zip(axs, cases):
    d = dict(o[f])
    missing = ("qimgv",) if f.endswith(".heic") else ()
    for m in missing:
        d.pop(m, None)
    panel(ax, title, d, xmax, missing)
fig.text(0.01, 0.01, "Seconds from launching with the file to the picture on screen; median of 10, shorter is faster.", fontsize=8.5, color=INK)
fig.tight_layout(rect=(0, 0.06, 1, 1))
fig.savefig(f"{OUT}/bench-open.png", transparent=True, dpi=180)

f = json.load(open(f"{B}/folder.json"))
fig, axs = plt.subplots(1, 2, figsize=(9, 2.3))
xmax = max(st.median(v) for k in f for v in f[k]["folder20k"].values()) * 1.3
panel(axs[0], "First time (no thumbnails yet)", f["folder"]["folder20k"], xmax)
panel(axs[1], "Again (thumbnails cached)", f["folder-warm"]["folder20k"], xmax)
fig.text(0.01, 0.01, "Seconds from launching with a folder of 20,000 photos to its first screen of thumbnails; median of 10.", fontsize=8.5, color=INK)
fig.tight_layout(rect=(0, 0.08, 1, 1))
fig.savefig(f"{OUT}/bench-folder.png", transparent=True, dpi=180)
print("ok")
