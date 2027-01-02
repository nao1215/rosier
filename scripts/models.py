#!/usr/bin/env python3
"""Checks the models in tests/models with Quint, and picks the traces the tests replay.

    scripts/models.py traces [MODEL]      write the traces of each model anew
    scripts/models.py check [MODEL]       look for a trace that breaks the invariant, and whether
                                          the traces are of the models as they are now
    scripts/models.py search SEED         look through many more traces, others with each SEED

MODEL is library, scans, writers or board, and all of them without one. Quint runs in a container
(tests/models/Dockerfile), so this needs Docker. Nothing of npm is installed outside it.
"""
import json
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
import sys
import tempfile
from typing import Callable

import contained

MODELS = Path(__file__).resolve().parent.parent / "tests/models"


def plain(value):
    if isinstance(value, dict):
        if "#bigint" in value:
            return int(value["#bigint"])
        if "#set" in value:
            return sorted((plain(v) for v in value["#set"]), key=str)
        if "#map" in value:
            return [plain(v) for _, v in sorted((plain(k), v) for k, v in value["#map"])]
        if "#tup" in value:
            return [plain(v) for v in value["#tup"]]
        return {k: plain(v) for k, v in value.items() if k != "#meta"}
    if isinstance(value, list):
        return [plain(v) for v in value]
    return value


def library_step(state):
    """What a test can see of `state`, and what led to it."""
    return {
        "op": state["op"],
        "arg": state["arg"],
        "disk": state["disk"],
        "db": {k: v for k, v in state["db"].items() if k != "foreign"},
        "screen": {k: v for k, v in state["screen"].items() if k != "foreign"},
        # Those that saw the database, and those that did not yet.
        "reads": [r["at"] for r in state["reads"] if r["moment"]],
        "asked": [r["at"] for r in state["reads"] if not r["moment"]],
        "scanning": bool(state["scan"]),
        "again": state["again"],
    }


def library_situations(trace):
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


def library_still(state):
    return not (state["reads"] or state["scan"] or state["busy"])


def scans_step(state):
    return {k: state[k] for k in ("op", "arg", "disk", "db", "pending")}


def scans_situations(trace):
    for before, now in zip(trace, trace[1:]):
        looks = tuple(l["before"] != -1 for l in before["looks"])
        stale = tuple(l["before"] != -1 and l["gen"] < before["gen"] for l in before["looks"])
        pending = tuple(p["pos"] != 0 for p in before["pending"])
        older = tuple(p["pos"] != 0 and p["at"] < before["db"]["place"]["at"] for p in before["pending"])
        db = before["db"]
        rosier = now["arg"] // 10 if now["op"] in ("note", "star") else now["arg"] if now["op"] not in ("write", "delete") else 0
        yield (now["op"], rosier, looks, stale, pending, older, db["missing"], db["place"]["pos"] != 0,
               db["stars"] != 0, before["disk"]["version"] == 0)


def scans_still(state):
    return all(l["before"] == -1 for l in state["looks"]) and all(p["pos"] == 0 for p in state["pending"])


def writers_step(state):
    r = state["arg"]
    result = {k: state[k] for k in ("op", "arg", "db")}
    if state["op"] == "edit":
        result["edit"] = state["pending"][r]
    elif state["op"] == "save":
        result["conflict"] = state["conflict"]
    elif state["op"] == "reply":
        result["seen"] = state["seen"][r]
    return result


def writers_situations(trace):
    for before, now in zip(trace, trace[1:]):
        r = now["arg"]
        yield (now["op"], r, now["conflict"], before["reply"][r] == before["db"],
               tuple(bool(e["version"]) for e in before["pending"]),
               tuple(bool(v) for v in before["scanning"]), before["pending"][r]["kind"])


def writers_still(state):
    return not (any(state["scanning"]) or any(v["version"] for v in state["pending"] + state["reply"]))


def board_step(state):
    return {k: state[k] for k in ("op", "arg", "name", "known", "board", "undo", "redo", "db", "coming", "busy")}


def board_situations(trace):
    for before, now in zip(trace, trace[1:]):
        yield (now["op"], now["arg"], before["coming"], before["busy"], before["name"] == before["known"], len(before["board"]),
               len(before["undo"]), len(before["redo"]), before["board"] == before["db"])


def board_still(state):
    return not state["coming"] and not state["busy"] and state["name"] == state["known"]


@dataclass
class Model:
    """A module of a file in tests/models, and how its traces are picked. `step` is what a test can
    see of a state, and `situations` what happens in a trace, each with what else was under way."""
    file: str
    main: str
    seed: int
    steps: int
    samples: int
    kept: int
    checked: int
    step: Callable
    situations: Callable
    still: Callable

    def run(self, seed, samples, *more, out=None):
        # The simulator written in TypeScript comes with Quint. The other one is a download.
        contained.run(MODELS, "run", f"/files/{self.file}", f"--main={self.main}", "--backend=typescript",
                      "--invariant=invariant", f"--max-steps={self.steps}", f"--max-samples={samples}",
                      f"--seed={seed}", *more, out=out)

    @property
    def traces_file(self):
        return MODELS / f"{self.main}.json"

    def traces(self):
        with tempfile.TemporaryDirectory() as out:
            self.run(self.seed, self.samples, f"--n-traces={self.samples}", "--out-itf=/out/{seq}.json", out=out)
            read = []
            for path in sorted(Path(out).glob("*.json"), key=lambda p: int(p.stem)):
                states = json.loads(path.read_text())["states"]
                read.append([plain(next(v for k, v in s.items() if k.split("::")[-1] == "s")) for s in states])
        # The one with the most that no other has, again and again.
        # All of them go on until nothing is under way.
        ended = [t for t in read if self.still(t[-1])]
        left, seen, kept = [(set(self.situations(t)), t) for t in ended], set(), []
        while left and len(kept) < self.kept:
            best = max(range(len(left)), key=lambda k: len(left[k][0] - seen))
            new, trace = left.pop(best)
            if not new - seen:
                break
            seen |= new
            kept.append(trace)
        everything = set().union(*(set(self.situations(t)) for t in read))
        print(f"{self.main}: {len(kept)} of {len(read)} traces, with {len(seen)} of {len(everything)} situations")
        return "[\n" + ",\n".join(json.dumps([self.step(s) for s in t], separators=(",", ":")) for t in kept) + "\n]\n"


ALL = {
    "library": Model("library.qnt", "library", 14, 40, 1500, 96, 6000, library_step, library_situations, library_still),
    "scans": Model("library.qnt", "scans", 3, 30, 1500, 64, 6000, scans_step, scans_situations, scans_still),
    "writers": Model("library.qnt", "writers", 7, 32, 1000, 40, 6000, writers_step, writers_situations, writers_still),
    "board": Model("board.qnt", "board", 5, 30, 1500, 48, 6000, board_step, board_situations, board_still),
}


def chosen(names):
    if any(n not in ALL for n in names):
        sys.exit(__doc__)
    return [ALL[n] for n in names or ALL]


def main():
    match sys.argv[1:]:
        case ["traces", *names]:
            for model in chosen(names):
                model.traces_file.write_text(model.traces())
        case ["check", *names]:
            models = chosen(names)
            for file in sorted({m.file for m in models}):
                contained.run(MODELS, "typecheck", f"/files/{file}")
            with ThreadPoolExecutor(4) as pool:
                stale = {m.main: pool.submit(m.traces) for m in models}
                runs = [pool.submit(m.run, seed, m.checked) for m in models for seed in range(1, 4)]
                [r.result() for r in runs]
            for m in models:
                if stale[m.main].result() != m.traces_file.read_text():
                    sys.exit(f"tests/models/{m.traces_file.name} is not of its model. Run scripts/models.py traces")
        case ["search", seed]:
            first = int(seed) * 1000
            with ThreadPoolExecutor(4) as pool:
                runs = [pool.submit(m.run, first + k, 25000) for m in ALL.values() for k in range(16)]
                [r.result() for r in runs]
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
