#!/usr/bin/env python3
"""In-app operation benchmark. Run through run.sh to start the headless display."""
import argparse
from collections import defaultdict
import hashlib
import json
import math
import os
from pathlib import Path
import shlex
import re
import signal
import sys
import subprocess
import tempfile
import time
import threading

from compare import compare, summarize
from make_library import make_library

HERE = Path(__file__).resolve().parent
STEPS = {"key": (1, None), "click": (2, 2), "move": (2, 2), "drag": (4, 4),
         "wheel": (3, 3), "ctrlwheel": (3, 3), "wait": (1, 1), "idle": (0, 0),
         "shot": (1, 1), "record": (1, 2), "stop": (0, 0)}
MODIFIERS = {"key:control", "key:shift", "key:alt"}
CONFIG = {"session", "library", "startup", "launch", "prefetch", "onboarding"}


def parse_flow(text):
    """Expand bounded nested repeats; reject malformed steps before launching."""
    result, stack = [], []
    for lineno, line in enumerate(text.splitlines(), 1):
        parts = shlex.split(line, comments=True)
        if not parts: continue
        verb, *args = parts
        if verb == "repeat":
            if len(args) != 1 or not args[0].isdigit() or not 1 <= int(args[0]) <= 1000:
                raise ValueError(f"line {lineno}: repeat needs 1..1000")
            stack.append((result, int(args[0]))); result = []; continue
        if verb == "end":
            if args or not stack: raise ValueError(f"line {lineno}: unmatched end")
            parent, count = stack.pop()
            if len(parent) + len(result) * count > 100_000: raise ValueError("too many expanded steps")
            parent.extend(result * count); result = parent
            continue
        if verb in CONFIG:
            if stack: raise ValueError(f"line {lineno}: configuration inside repeat")
            if (verb == "session" and not args) or (verb not in ("session", "onboarding") and len(args) != 1) or (verb == "onboarding" and args):
                raise ValueError(f"line {lineno}: invalid {verb}")
        else:
            step = args[1:] if verb == "op" else parts
            if verb == "op" and (len(args) < 2 or args[1] not in ("key", "click", "wheel", "ctrlwheel", "drag")):
                raise ValueError(f"line {lineno}: op needs a name and an input step")
            if not step or step[0] not in STEPS: raise ValueError(f"line {lineno}: unknown step")
            lo, hi = STEPS[step[0]]; n = len(step) - 1
            if n < lo or (hi is not None and n > hi): raise ValueError(f"line {lineno}: invalid arguments")
            if verb == "op" and step[0] == "key" and n != 1: raise ValueError("timed keys must be one chord")
            if step[0] in ("wheel", "ctrlwheel") and int(step[3]) == 0: raise ValueError("zero wheel notches")
        if verb == "prefetch" and args[0] not in ("on", "off"): raise ValueError("prefetch must be on or off")
        if verb == "op" and not re.fullmatch(r"[A-Za-z0-9_.-]+", args[0]): raise ValueError("invalid operation name")
        result.append(parts)
    if stack: raise ValueError("unterminated repeat")
    return result


class TraceReader:
    def __init__(self, path, process, timeout):
        self.path, self.process, self.timeout = path, process, timeout
        self.offset, self.seq, self.partial = 0, -1, b""

    def read(self):
        if not self.path.exists(): return []
        with self.path.open("rb") as f:
            f.seek(self.offset); chunk = f.read(); self.offset = f.tell()
        lines = (self.partial + chunk).split(b"\n"); self.partial = lines.pop()
        records = []
        for line in lines:
            row = json.loads(line)
            if row["seq"] != self.seq + 1: raise RuntimeError("trace sequence lost or duplicated")
            if any(not math.isfinite(row[k]) or row[k] < 0 for k in ("ms", "t")):
                raise RuntimeError("invalid trace time")
            self.seq = row["seq"]
            # Ctrl held for a wheel is traced as a key of its own, sometimes
            # only after the next key.
            if row["input"] not in MODIFIERS: records.append(row)
        return records

    def wait(self, prefix, count=1):
        deadline = time.monotonic() + self.timeout
        matched = []
        while time.monotonic() < deadline:
            if self.process.poll() is not None: raise RuntimeError(f"rosier exited {self.process.returncode}; see rosier.log")
            matched.extend(r for r in self.read() if r["input"].startswith(prefix))
            if len(matched) >= count:
                if len(matched) != count: raise RuntimeError(f"unexpected duplicate input: {prefix}")
                return matched
            time.sleep(.002)
        raise TimeoutError(f"no settled {prefix} ({len(matched)}/{count}) in {self.timeout}s; see {self.path}")


def latency(records):
    """A multi-notch op spans first wheel input to last painted completion."""
    return max(r["t"] * 1000 + r["ms"] for r in records) - min(r["t"] * 1000 for r in records)


class Driver:
    def __init__(self, trace, output):
        self.trace, self.output, self.recording = trace, output, None

    def x(self, *args):
        subprocess.run(["xdotool", *map(str, args)], check=True, stdout=subprocess.DEVNULL)

    def step(self, parts):
        verb, *args = parts
        if verb == "key":
            rows = []
            for key in args:
                self.x("key", "--clearmodifiers", "--delay", 0, key)
                rows.extend(self.trace.wait("key:"))
            return rows
        if verb == "idle": return self.step(["key", "F24"])
        if verb == "move":
            self.x("mousemove", *args)
            # Same hover setup as capture.sh; outside the measured input.
            time.sleep(.3)
            return []
        if verb == "wait": time.sleep(float(args[0]) / 1000); return []
        if verb == "click":
            self.x("mousemove", *args)
            time.sleep(.1)  # Let hover controls lay out before the press.
            self.x("click", 1)
            return self.trace.wait("mouse:Left")
        if verb in ("wheel", "ctrlwheel"):
            x, y, count = map(int, args); self.x("mousemove", x, y)
            if verb == "ctrlwheel": self.x("keydown", "ctrl")
            try:
                self.x("click", "--repeat", abs(count), "--delay", 80, 4 if count < 0 else 5)
                return self.trace.wait("wheel:", abs(count))
            finally:
                if verb == "ctrlwheel": self.x("keyup", "ctrl")
        if verb == "drag":
            x, y, x2, y2 = map(int, args); self.x("mousemove", x, y, "mousedown", 1)
            try:
                for i in range(1, 6):
                    self.x("mousemove", x + (x2 - x) * i // 5, y + (y2 - y) * i // 5); time.sleep(.08)
            finally: self.x("mouseup", 1)
            return self.trace.wait("mouse:Left")
        env = dict(os.environ, WAYLAND_DISPLAY=os.environ.get("ROSIER_OPBENCH_WAYLAND", "wayland-0"))
        if verb == "shot":
            subprocess.run(["grim", str(self.output / f"{args[0]}.png")], env=env, check=True)
        elif verb == "record":
            if self.recording is not None: raise ValueError("nested recording")
            self.recording = Recording(self.output, args[0], int(args[1]) if len(args) > 1 else 960, env)
        elif verb == "stop":
            if self.recording is None: raise ValueError("stop without record")
            self.recording.stop()
            self.recording = None
        return []


class Recording:
    """The capture.sh record/stop contract; diagnostic frames only."""
    def __init__(self, output, name, width, env):
        self.output, self.name, self.width, self.env = output, name, width, env
        self.frames, self.times, self.error = [], [], None
        self.done = threading.Event()
        self.thread = threading.Thread(target=self.capture, daemon=True)
        self.thread.start()

    def capture(self):
        try:
            while not self.done.is_set():
                path = self.output / f"{self.name}-{len(self.frames):06d}.ppm"
                subprocess.run(["grim", "-t", "ppm", str(path)], env=self.env, check=True, timeout=10)
                self.frames.append(path); self.times.append(time.monotonic())
        except Exception as error:
            self.error = error

    def stop(self):
        self.done.set(); self.thread.join(timeout=15)
        if self.thread.is_alive(): raise RuntimeError("recording did not stop")
        if self.error: raise self.error
        if not self.frames: raise ValueError("recording has no frames")
        from PIL import Image
        images = []
        for path in self.frames:
            with Image.open(path) as image:
                images.append(image.convert("RGB").resize((self.width, round(image.height * self.width / image.width))))
        times = self.times + [self.times[-1] + 1.0]
        durations = [max(1, round(1000 * (b - a))) for a, b in zip(times, times[1:])]
        images[0].save(self.output / f"{self.name}.webp", save_all=True, append_images=images[1:], duration=durations, loop=0)
        for path in self.frames: path.unlink()


def run_flow(binary, flow, library, output, timeout, shaders):
    output.mkdir(parents=True)
    tokens = {"@LIB@": str(library / "small"), "@LARGE@": str(library / "large"), "@SHAPES@": str(library / "shapes")}
    # A folder of real-sized pictures, each its own file. scripts/bench/inputs.py
    # makes them (folder20k, about 70 GB, or formats300/EXT), so they are not
    # built here.
    if "@PHOTOS@" in flow.read_text():
        photos = os.environ.get("ROSIER_OPBENCH_PHOTOS")
        if not photos or not Path(photos).is_dir():
            raise ValueError(f"{flow.name} needs ROSIER_OPBENCH_PHOTOS, a folder that scripts/bench/inputs.py makes")
        tokens["@PHOTOS@"] = photos
    steps = parse_flow(flow.read_text())
    for row in steps:
        for i, word in enumerate(row):
            for key, value in tokens.items(): word = word.replace(key, value)
            row[i] = word
    settings = {row[0]: row[1] for row in steps if row[0] in CONFIG - {"session", "onboarding"}}
    source = settings.get("library", str(library / "small"))
    with tempfile.TemporaryDirectory(prefix="rosier-opbench-") as temporary:
        home = Path(temporary); (home / "data").mkdir()
        session = "\n".join(" ".join(row[1:]) for row in steps if row[0] == "session")
        (home / "data/session").write_text(session + "\n")
        env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(home / "share"),
                   XDG_CONFIG_HOME=str(home / "config"), XDG_CACHE_HOME=str(home / "cache"),
                   ROSIER_DB=str(home / "data/rosier.db"), ROSIER_OPTRACE=str(output / "trace.jsonl"),
                   ROSIER_BUSY_FILE=str(home / "busy"), MESA_SHADER_CACHE_DIR=str(shaders),
                   LANG="en_US.UTF-8", LC_ALL="en_US.UTF-8", LANGUAGE="en")
        for key in ("WAYLAND_DISPLAY", "ROSIER_SERIAL_THUMBS", "ROSIER_NO_BACKDROP", "ROSIER_OPTRACE_NO_PREFETCH"):
            env.pop(key, None)
        if settings.get("prefetch") == "off": env["ROSIER_OPTRACE_NO_PREFETCH"] = "1"
        # A release before `rosier init` creates its library itself, and would take the word for a file to open.
        if b"rosier init" in subprocess.run([binary, "--help"], env=env, capture_output=True).stdout:
            subprocess.run([binary, "init"], env=env, stdout=subprocess.DEVNULL, check=True)
        argv = [str(binary)]
        if not any(row[0] == "onboarding" for row in steps): argv.append(settings.get("launch", source))
        # Timestamp is in the same monotonic clock used by optrace on Linux.
        env["ROSIER_OPTRACE_START_NS"] = str(time.monotonic_ns())
        with (output / "rosier.log").open("w") as log:
            process = subprocess.Popen(argv, env=env, stdout=log, stderr=log, start_new_session=True)
            driver = None
            try:
                trace = TraceReader(output / "trace.jsonl", process, timeout)
                samples = defaultdict(list)
                startup = trace.wait("startup")
                if "startup" in settings: samples[settings["startup"]].append(latency(startup))
                driver = Driver(trace, output)
                # labwc gives XWayland windows keyboard focus on a click, not
                # on xdotool windowfocus (capture.sh clicks the title bar the
                # same way). That click focuses the window and may not reach
                # rosier at all; if it does, its record matches no op prefix.
                subprocess.check_output(["xdotool", "search", "--sync", "--onlyvisible", "--pid", str(process.pid)], text=True, timeout=10)
                driver.x("mousemove", 900, 12, "click", 1)
                time.sleep(.4)
                driver.step(["move", "900", "12"])
                driver.step(["idle"])
                for row in steps:
                    if row[0] in CONFIG: continue
                    if row[0] == "op":
                        records = driver.step(row[2:]); samples[row[1]].append(latency(records))
                    else: driver.step(row)
                if driver.recording: raise ValueError("unterminated record")
                return samples
            finally:
                if (home / "busy").exists(): (output / "last-busy.txt").write_bytes((home / "busy").read_bytes())
                if driver and driver.recording:
                    driver.recording.done.set()
                    driver.recording.thread.join(timeout=15)
                (home / "busy.quit").touch()
                try: process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGTERM)
                    try: process.wait(timeout=3)
                    except subprocess.TimeoutExpired: os.killpg(process.pid, signal.SIGKILL); process.wait()


def photos_identity():
    """Which folder ROSIER_OPBENCH_PHOTOS named, as a hash of its path and of
    its files' names and sizes, so runs on different pictures do not
    compare. The dates in the first files' Exif count too, as they make bursts.
    The path itself stays out of the results (it may be private)."""
    photos = os.environ.get("ROSIER_OPBENCH_PHOTOS")
    if not photos or not Path(photos).is_dir():
        return None
    h = hashlib.sha256(str(Path(photos).resolve()).encode())
    left = 8
    for f in sorted(Path(photos).iterdir()):
        if f.is_file():
            h.update(f"{f.name}\0{f.stat().st_size}\0".encode())
            if left:
                left -= 1
                with f.open("rb") as head:
                    h.update(head.read(4096))
    return h.hexdigest()


def table(ops):
    return "\n".join(["| Operation | n | Median ms | p90 ms | Min ms | Max ms |", "|:--|--:|--:|--:|--:|--:|"] + [
        f"| {name} | {v['n']} | {v['median']:.2f} | {v['p90']:.2f} | {v['min']:.2f} | {v['max']:.2f} |" for name, v in sorted(ops.items())])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path); parser.add_argument("output", type=Path)
    parser.add_argument("--base", type=Path); parser.add_argument("--rounds", type=int, default=20)
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--flow", action="append", help="flow basename; repeat to select several")
    parser.add_argument("--timeout", type=float, default=120)
    parser.add_argument("--percent", type=float, default=25); parser.add_argument("--ms", type=float, default=8)
    args = parser.parse_args()
    if args.percent < 0 or args.ms < 0 or not all(math.isfinite(v) for v in (args.percent, args.ms, args.timeout)): parser.error("thresholds must be finite and nonnegative")
    if args.rounds < 1 or args.warmup < 0 or args.timeout <= 0: parser.error("invalid run count or timeout")
    if not os.environ.get("DISPLAY"): parser.error("run via run.sh (requires labwc/XWayland)")
    output = args.output.resolve()
    if output.exists() and any(output.iterdir()): parser.error("output directory must be empty")
    output.mkdir(parents=True, exist_ok=True)
    flows = [HERE / "flows" / f"{name}.flow" for name in args.flow] if args.flow else sorted((HERE / "flows").glob("*.flow"))
    # Without that folder, a run of every flow leaves out the flows that
    # need it. Asked for by name, they fail.
    if not args.flow and not os.environ.get("ROSIER_OPBENCH_PHOTOS"):
        flows = [f for f in flows if "@PHOTOS@" not in f.read_text()]
    for flow in flows: parse_flow(flow.read_text())
    # Measured on a machine set up another way, or busy, nothing can be compared (see ready.py).
    sys.path.insert(0, str(HERE.parent))
    import ready
    machine = ready.require()
    library = make_library()
    binaries = {"new": args.binary.resolve()}
    if args.base: binaries = {"base": args.base.resolve(), **binaries}
    for binary in binaries.values():
        if not binary.is_file() or not os.access(binary, os.X_OK): parser.error(f"not an executable: {binary}")
    (output / "shaders").mkdir()
    results = {label: defaultdict(list) for label in binaries}
    metadata = {"schema": 1, "fixture": json.loads((library / "manifest.json").read_text())["digest"],
                "rounds": args.rounds, "warmup_rounds": args.warmup, "resolution": "1280x800",
                "renderer": os.environ.get("VK_ICD_FILENAMES"), "cache": "fresh app caches, shared shader cache, warm OS cache",
                "flows": {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in flows},
                "photos": photos_identity(), "machine": machine}
    failed = False
    try:
        for round_index in range(-args.warmup, args.rounds):
            ready.still_set_up()
            for flow_index, flow in enumerate(flows):
                order = list(binaries)
                if (round_index + flow_index) % 2: order.reverse()
                for label in order:
                    print(f"round {round_index + 1}: {label} / {flow.stem}", flush=True)
                    samples = run_flow(binaries[label], flow, library, output / "raw" / f"{round_index + args.warmup:03d}-{flow.stem}-{label}", args.timeout, output / "shaders")
                    if round_index >= 0:
                        for name, values in samples.items(): results[label][name].extend(values)
    # ready.still_set_up() leaves with SystemExit; the rounds done so far are still written.
    except (Exception, SystemExit) as e:
        (output / "error.txt").write_text(f"{type(e).__name__}: {e}\n"); failed = True
        print(f"FAILED: {e}", flush=True)
    for label, values in results.items():
        ops = {name: summarize(samples) for name, samples in values.items()}
        result = dict(metadata, binary=str(binaries[label]), binary_sha256=hashlib.sha256(binaries[label].read_bytes()).hexdigest(), complete=not failed, ops=ops, samples=values)
        (output / f"{label}.json").write_text(json.dumps(result, indent=2) + "\n")
        (output / f"{label}.md").write_text(table(ops) + "\n"); print(table(ops))
    if args.base and not failed:
        text, regressed = compare({n: summarize(v) for n, v in results["base"].items()}, {n: summarize(v) for n, v in results["new"].items()}, args.percent, args.ms)
        (output / "compare.md").write_text(text + "\n"); print(text); failed |= regressed
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
