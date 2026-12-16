#!/usr/bin/env python3
"""Fetches the public test files named in sources.json, each at its fixed
commit and only the folders listed, into a folder outside the repository
(default ~/rosier-bench/corpus). Running it again brings a source to its
commit and leaves the others as they are.

    python3 scripts/corpus/fetch.py [--into DIR] [--only NAME ...]
"""

import argparse
import json
import subprocess
from pathlib import Path


def git(*args, cwd):
    subprocess.run(["git", *args], cwd=cwd, check=True, stdout=subprocess.DEVNULL)


def fetch(src, into: Path):
    d = into / src["name"]
    d.mkdir(parents=True, exist_ok=True)
    if not (d / ".git").exists():
        git("init", "-q", cwd=d)
        git("remote", "add", "origin", src["repo"], cwd=d)
    paths = [p for p in src["paths"] if p != "."]
    if paths:
        git("sparse-checkout", "set", "--no-cone", *paths, cwd=d)
    git("fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", src["commit"], cwd=d)
    git("checkout", "-q", "--force", src["commit"], cwd=d)
    files = sum(1 for p in d.rglob("*") if p.is_file() and ".git" not in p.parts)
    print(f"{src['name']:18} {src['commit'][:10]}  {files} files  ({src['license']})")


def main():
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser()
    ap.add_argument("--into", default=str(Path.home() / "rosier-bench" / "corpus"))
    ap.add_argument("--only", nargs="*")
    a = ap.parse_args()
    sources = json.loads((here / "sources.json").read_text())["sources"]
    into = Path(a.into).expanduser()
    for src in sources:
        if not a.only or src["name"] in a.only:
            fetch(src, into)


if __name__ == "__main__":
    main()
