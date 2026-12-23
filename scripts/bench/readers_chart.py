"""Charts of readers.json, made by readers.py, in BENCH_DIR (medians), and
the table of every number for docs/comic-viewers.md on standard output.

Usage: readers_chart.py [out dir]
"""
import json, os, statistics, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from chart import B, INK, NAMES, OUT, panel, plt
from readers import READ

NAMES.clear()
NAMES.update(rosier="Rosier", yacreader="YACReader", mcomix="MComix", opencomic="OpenComic")
BOOKS = [("cbz", "CBZ"), ("cbr", "CBR"), ("cb7", "CB7"), ("pdf", "PDF")]


def median(values):
    done = [v for v in values if v is not None]
    # A viewer that managed no more than half of its runs has no median.
    return statistics.median(done) if len(done) * 2 > len(values) else None


def read(rows):
    """The runs that went past opening the book (see readers.py)."""
    return [r for r in rows if r["turn"]]


def cell(value, digits=2):
    return "–" if value is None else f"{value:.{digits}f}"


def main():
    with open(f"{B}/readers.json") as f:
        result = json.load(f)
    books, n = result["books"], result["runs"]
    kinds = [(kind, title) for kind, title in BOOKS if kind in books]
    books = {kind: {v: rows for v, rows in of.items() if v in NAMES} for kind, of in books.items()}
    for name, field, unit, digits, foot in [
        ("bench-comics-open", "open", "s", 2, f"Seconds until the first page shows. Median of {n} runs."),
        ("bench-comics-memory", "peak_mb", "MB", 0, f"Peak memory in MB (PSS). Median of {min(n, READ)} runs."),
    ]:
        # One value a viewer, so the bars follow the same rule as the table.
        data = {kind: {v: [median([r[field] for r in (rows if field == "open" else read(rows))])] for v, rows in of.items()}
                for kind, of in books.items()}
        xmax = max((m for of in data.values() for (m,) in of.values() if m is not None), default=1.0) * 1.35
        fig, axs = plt.subplots(1, len(kinds), figsize=(13 * len(kinds) / len(BOOKS), 2.9), squeeze=False)
        for ax, (kind, title) in zip(axs[0], kinds):
            panel(ax, title, data[kind], xmax, unit=unit, digits=digits)
        fig.text(0.01, 0.02, foot, fontsize=8.5, color=INK)
        fig.tight_layout(rect=(0, 0.09, 1, 1))
        fig.savefig(f"{OUT}/{name}.png", transparent=True, dpi=180)
    print("| Book | Viewer | Open | Next page | 40 presses | Last page | Peak MB |")
    print("|:--|:--|--:|--:|--:|--:|--:|")
    for kind, title in kinds:
        for v, rows in books[kind].items():
            full = read(rows)
            turns = [t for r in full for t in r["turn"]]
            print(f"| {title} | {NAMES[v]} | {cell(median([r['open'] for r in rows]))} | {cell(median(turns) if turns else None)} "
                  f"| {cell(median([r['burst'] for r in full]))} | {cell(median([r['end'] for r in full]))} "
                  f"| {cell(median([r['peak_mb'] for r in full]), 0)} |")


if __name__ == "__main__":
    main()
