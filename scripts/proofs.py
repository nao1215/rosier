#!/usr/bin/env python3
"""Checks the proofs in tests/proofs with Lean, and writes out the cases that a test compares rosier with.

    scripts/proofs.py cases     check the proofs, and write tests/proofs/*.txt anew
    scripts/proofs.py check     check the proofs, and whether those files are of them

Lean runs in a container (tests/proofs/Dockerfile), so this needs Docker.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import re
import sys

import contained

PROOFS = Path(__file__).resolve().parent.parent / "tests/proofs"
# What would have Lean take something without a proof.
UNPROVED = re.compile(r"\b(sorry|admit|axiom|native_decide|unsafe|partial|implemented_by|extern)\b")


def cases(proof: Path):
    if found := UNPROVED.search(proof.read_text()):
        sys.exit(f"{proof.name} has {found[0]}")
    return contained.run(PROOFS, "-DwarningAsError=true", f"/files/{proof.name}")


def main():
    if sys.argv[1:] not in (["cases"], ["check"]):
        sys.exit(__doc__)
    proofs = sorted(PROOFS.glob("*.lean"))
    contained.image(PROOFS)
    with ThreadPoolExecutor(4) as pool:
        for proof, now in zip(proofs, pool.map(cases, proofs)):
            table = proof.with_suffix(".txt")
            if sys.argv[1] == "cases":
                table.write_text(now)
            elif not table.exists() or table.read_text() != now:
                sys.exit(f"{table.name} is not of {proof.name} as it is now. Run scripts/proofs.py cases")
            print(f"{proof.name} holds, with {now.count(chr(10))} cases")


if __name__ == "__main__":
    main()
