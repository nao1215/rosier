#!/usr/bin/env python3
"""Checks the models in tests/models with Quint, and picks the traces the tests replay.

    scripts/models.py traces          write tests/models/library.json anew
    scripts/models.py check           look for a trace that breaks the invariant, and
                                      whether library.json is of the model as it is now
    scripts/models.py search SEED     look through many more traces, others with each SEED

Quint runs in a container (tests/models/Dockerfile), so this needs Docker. Nothing of npm is installed outside it.
"""
import json
import os
from concurrent.futures import ThreadPoolExecutor
from functools import cache
from pathlib import Path
import subprocess
import sys
import tempfile

MODELS = Path(__file__).resolve().parent.parent / "tests/models"
INSIDE, TRACES = "/models/library.qnt", MODELS / "library.json"
# The traces to pick from, and how many of them are kept.
SEED, STEPS, SAMPLES, KEPT = 14, 40, 1500, 96


# What the container may do. It has no network, changes nothing but /out and its own /tmp, and gets
# no more rights than the user has.
CONFINED = ["--network=none", "--read-only", "--tmpfs=/tmp", "--cap-drop=ALL", "--security-opt=no-new-privileges",
            "--pids-limit=256", "--memory=4g", "--memory-swap=4g", "--env=HOME=/tmp"]


@cache
def image():
    """The image with Quint, built from the packages that package-lock.json names."""
    done = subprocess.run(["docker", "build", "--quiet", str(MODELS)], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(done.stderr[-4000:])
    return done.stdout.strip()


def quint(*args, out=None):
    """Runs Quint on the models, which are in /models. What it writes to /out comes to `out`."""
    run = ["docker", "run", "--rm", *CONFINED, f"--volume={MODELS}:/models:ro"]
    if out:
        run += [f"--volume={out}:/out", f"--user={os.getuid()}:{os.getgid()}"]
    done = subprocess.run([*run, image(), *map(str, args)], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(done.stdout[-6000:] + done.stderr[-2000:])


def run(seed, samples, *more, out=None):
    # The simulator written in TypeScript comes with Quint. The other one is a download.
    quint("run", INSIDE, "--backend=typescript", "--invariant=invariant", f"--max-steps={STEPS}",
          f"--max-samples={samples}", f"--seed={seed}", *more, out=out)


def plain(value):
    if isinstance(value, dict):
        if "#bigint" in value:
            return int(value["#bigint"])
        if "#set" in value:
            return sorted((plain(v) for v in value["#set"]), key=str)
        if "#map" in value:
            return [plain(v) for _, v in sorted((plain(k), v) for k, v in value["#map"])]
        return {k: plain(v) for k, v in value.items() if k != "#meta"}
    return value


def step(state):
    """What a test can see of `state`, and what led to it."""
    return {
        "op": state["op"],
        "arg": state["arg"],
        "disk": state["disk"],
        "db": state["db"],
        "screen": state["screen"],
        # Those that saw the database, and those that did not yet.
        "reads": [r["at"] for r in state["reads"] if r["moment"]],
        "asked": [r["at"] for r in state["reads"] if not r["moment"]],
        "scanning": bool(state["scan"]),
        "again": state["again"],
    }


def situations(trace):
    """What happens in `trace`, each with what else was under way."""
    for before, now in zip(trace, trace[1:]):
        read = next((r for r in before["reads"] if r["at"] == now["arg"] and now["op"].startswith("read ")), None)
        late = read and (read["moment"] < before["latest"], read["has"] < len(before["given"]),
                         before["saved"] - read["has"] > 1, any(r["at"] < read["at"] for r in before["reads"]))
        past = now["op"] == "scan ends" and before["scan"][0]["moment"] < before["latest"]
        file = now["arg"] // 10 if now["op"] in ("star", "watch") else now["arg"]
        of = now["op"] in ("star", "watch") and before["screen"]["files"][file] == before["db"]["files"][file]
        same = not before["scan"] or before["scan"][0]["of"] == before["screen"]["sources"]
        yield (now["op"], late, past, same, of, len(before["reads"]), bool(before["scan"]), before["again"], before["busy"],
               before["saved"] < len(before["given"]), len(before["screen"]["sources"]))


def traces():
    with tempfile.TemporaryDirectory() as out:
        run(SEED, SAMPLES, f"--n-traces={SAMPLES}", "--out-itf=/out/{seq}.json", out=out)
        read = []
        for path in sorted(Path(out).glob("*.json"), key=lambda p: int(p.stem)):
            states = json.loads(path.read_text())["states"]
            read.append([plain(next(v for k, v in s.items() if k.split("::")[-1] == "s")) for s in states])
    # The one with the most that no other has, again and again.
    # All of them go on until nothing is under way.
    ended = [t for t in read if not (t[-1]["reads"] or t[-1]["scan"] or t[-1]["busy"])]
    left, seen, kept = [(set(situations(t)), t) for t in ended], set(), []
    while left and len(kept) < KEPT:
        best = max(range(len(left)), key=lambda k: len(left[k][0] - seen))
        new, trace = left.pop(best)
        if not new - seen:
            break
        seen |= new
        kept.append(trace)
    everything = set().union(*(set(situations(t)) for t in read))
    print(f"{len(kept)} of {len(read)} traces, with {len(seen)} of {len(everything)} situations")
    return "[\n" + ",\n".join(json.dumps([step(s) for s in t], separators=(",", ":")) for t in kept) + "\n]\n"


def main():
    match sys.argv[1:]:
        case ["traces"]:
            TRACES.write_text(traces())
        case ["check"]:
            quint("typecheck", INSIDE)
            with ThreadPoolExecutor(4) as pool:
                stale = pool.submit(traces)
                list(pool.map(lambda seed: run(seed, 6000), range(1, 4)))
            if stale.result() != TRACES.read_text():
                sys.exit("tests/models/library.json is not of this model. Run scripts/models.py traces")
        case ["search", seed]:
            first = int(seed) * 1000
            with ThreadPoolExecutor(4) as pool:
                list(pool.map(lambda k: run(first + k, 25000), range(16)))
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
