#!/usr/bin/env python3
"""Compare operation medians; fail only when both regression limits are exceeded."""
import argparse
import json
import math
import statistics


def summarize(samples):
    if not samples or any(not math.isfinite(x) or x < 0 for x in samples):
        raise ValueError("samples must be nonempty, finite, nonnegative milliseconds")
    ordered = sorted(samples)
    # Nearest-rank p90; no interpolation between measurements.
    return dict(n=len(samples), median=statistics.median(samples),
                p90=ordered[math.ceil(.9 * len(ordered)) - 1], min=min(samples), max=max(samples))


def regression(base, new, percent=25, ms=8):
    return new - base > ms and new - base > base * percent / 100


def compare(base, new, percent=25, ms=8):
    lines = ["| Operation | Base median ms | New median ms | Change | Result |",
             "|:--|--:|--:|--:|:--|"]
    failed = False
    for name in sorted(base.keys() | new.keys()):
        if name not in base or name not in new:
            lines.append(f"| {name} | — | — | — | MISSING |")
            failed = True; continue
        b, n = base[name]["median"], new[name]["median"]
        if any(not math.isfinite(v) or v < 0 for v in (b, n)) or min(base[name]["n"], new[name]["n"]) < 1:
            raise ValueError(f"{name}: invalid summary")
        bad = regression(b, n, percent, ms); failed |= bad
        change = f"{(n / b - 1) * 100:+.1f}%" if b else ("+∞" if n else "0.0%")
        lines.append(f"| {name} | {b:.2f} | {n:.2f} | {change} ({n-b:+.2f} ms) | {'REGRESSION' if bad else 'ok'} |")
    if not base or not new: raise ValueError("empty benchmark results")
    return "\n".join(lines), failed


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("base"); p.add_argument("new")
    p.add_argument("--percent", type=float, default=25); p.add_argument("--ms", type=float, default=8)
    args = p.parse_args()
    if args.percent < 0 or args.ms < 0 or not all(math.isfinite(v) for v in (args.percent, args.ms)): p.error("thresholds must be nonnegative")
    with open(args.base) as f: base = json.load(f)
    with open(args.new) as f: new = json.load(f)
    if base.get("complete") is False or new.get("complete") is False: p.error("cannot compare incomplete runs")
    for key in ("schema", "fixture", "flows", "photos", "resolution", "renderer", "cache"):
        if base.get(key) != new.get(key): p.error(f"incompatible {key}; rerun with the same harness/environment")
    table, failed = compare(base["ops"], new["ops"], args.percent, args.ms)
    print(table)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
