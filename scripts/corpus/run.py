#!/usr/bin/env python3
"""Opens every file of the corpus as rosier's viewer and tiles would, one
process a file (`rosier decode`, a devtools build), so a crash or a hang
takes only that file. Each file ends up ok, unreadable (rosier says it
cannot read it), crashed (killed by a signal or an abort), hung (past
--timeout) or not a kind rosier opens. The results go to a new folder
under --out with results.json and summary.md, and the summary names the
files whose result changed since the run before.

    python3 scripts/corpus/run.py --rosier target/release/rosier [--corpus DIR] [--out DIR] [--jobs N]
"""

import argparse
import concurrent.futures as cf
import datetime
import json
import os
import subprocess
import time
from pathlib import Path


def one(rosier, path, timeout):
    t = time.monotonic()
    try:
        p = subprocess.run(
            [rosier, "decode", "1920", str(path)],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=timeout,
            env={**os.environ, "RUST_BACKTRACE": "0"},
        )
    except subprocess.TimeoutExpired:
        return {"status": "hung", "ms": int(timeout * 1000), "detail": ""}
    ms = int((time.monotonic() - t) * 1000)
    out = (p.stdout + p.stderr).strip()
    if p.returncode < 0 or p.returncode in (101, 134, 139) or "panicked" in out:
        return {"status": "crashed", "ms": ms, "detail": out[-400:]}
    if p.returncode != 0:
        return {"status": "unreadable", "ms": ms, "detail": out.splitlines()[-1][:300] if out else ""}
    if not p.stdout.strip():
        return {"status": "skipped", "ms": ms, "detail": ""}
    return {"status": "ok", "ms": ms, "detail": p.stdout.strip()[:200]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rosier", required=True)
    ap.add_argument("--corpus", default=str(Path.home() / "rosier-bench" / "corpus"))
    ap.add_argument("--out", default=str(Path.home() / "rosier-bench" / "corpus-runs"))
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--timeout", type=float, default=60.0)
    a = ap.parse_args()
    corpus = Path(a.corpus).expanduser()
    files = sorted(p for p in corpus.rglob("*") if p.is_file() and ".git" not in p.parts)
    rosier = str(Path(a.rosier).resolve())
    results = {}
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        futs = {ex.submit(one, rosier, f, a.timeout): f for f in files}
        for fut in cf.as_completed(futs):
            results[str(futs[fut].relative_to(corpus))] = fut.result()
    out_root = Path(a.out).expanduser()
    before = sorted(d for d in out_root.glob("*") if (d / "results.json").exists()) if out_root.exists() else []
    out = out_root / datetime.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    out.mkdir(parents=True)
    (out / "results.json").write_text(json.dumps(results, indent=1, sort_keys=True))
    counts = {}
    for r in results.values():
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    lines = [f"# corpus run {out.name}", "", f"{len(results)} files: " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())), ""]
    for status in ("crashed", "hung"):
        bad = sorted(k for k, r in results.items() if r["status"] == status)
        if bad:
            lines += [f"## {status}", ""] + [f"- {k}: {results[k]['detail'][-200:]!r}" for k in bad] + [""]
    slow = sorted(((r["ms"], k) for k, r in results.items() if r["status"] == "ok"), reverse=True)[:15]
    lines += ["## slowest opened", ""] + [f"- {ms} ms {k}" for ms, k in slow] + [""]
    if before:
        prev = json.loads((before[-1] / "results.json").read_text())
        changed = sorted(k for k in results if k in prev and prev[k]["status"] != results[k]["status"])
        lines += [f"## changed since {before[-1].name}", ""]
        lines += [f"- {k}: {prev[k]['status']} -> {results[k]['status']}" for k in changed] or ["- none"]
        lines += [""]
    (out / "summary.md").write_text("\n".join(lines))
    print("\n".join(lines[:3]))
    print(out)


if __name__ == "__main__":
    main()
