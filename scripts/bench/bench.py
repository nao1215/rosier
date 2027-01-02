"""Time from launching a viewer to its final picture, on a headless labwc with the GPU renderer.

Usage: bench.py <out.json> <runs> <case>...
  case = name|command (with {} for the path)|path|kind
  kind = open, or folder; a kind ending in "-warm" first runs once untimed
         so the viewer's caches are filled.

Example: bench.py open.json 10 "rosier|rosier {}|pictures/photo-12mp.jpg|open" "qimgv|qimgv {}|pictures/photo-12mp.jpg|open"

Each viewer runs on a session bus of its own (dbus-run-session), whose
start is part of the time, the same for every viewer.

The screen is captured with grim every frame; a run ends when nothing has
changed for 2 s, and its time is the first capture equal to the final one.
The memory of a run is the most its processes (the viewer and anything it
starts) held at once, in MB of proportional set size (PSS: a page shared by
several of them counts once in all), read from /proc every frame.
A run still changing (or still empty) after 30 s (a picture) or 180 s (a
folder) is recorded as null; after two in a row that viewer's remaining runs
are skipped.

The machine is checked first (see ready.py), and its state is kept with the
results as "machine". A run during which other programs used the CPU is thrown
away and made again. After TRIES of them in a row the benchmark stops.

Each run starts with empty viewer caches (thumbnails, databases), but the
GPU driver's shader cache is shared by every run and filled by one untimed
run of each viewer first: on a desktop it is kept between launches, and
without it every GPU-drawn viewer compiled its shaders on each launch while
the CPU-drawn ones (feh, nsxiv) paid nothing.
Needs labwc, Xwayland, grim, wlr-randr, numpy and Pillow. BENCH_DIR (default:
the current directory) holds the run's files; VK_ICD_FILENAMES picks the
Vulkan driver.
"""
import json, os, shutil, subprocess, sys, tempfile, time
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ready

B = os.environ.get("BENCH_DIR", os.getcwd())
RUNTIME = os.path.join(tempfile.gettempdir(), "viewer-bench-runtime")
SIZE = "1920x1080"
TRIES = 3
DRIVER_CACHE = os.path.join(B, "driver-cache")
DBUS_CONF = os.path.join(os.path.dirname(os.path.abspath(__file__)), "dbus-session.conf")
# The run's own session bus is not the viewer's memory.
NOT_THE_VIEWER = ("dbus-run-sessio", "dbus-daemon")

def start_compositor():
    shutil.rmtree(RUNTIME, ignore_errors=True); os.makedirs(RUNTIME, mode=0o700)
    env = dict(os.environ, XDG_RUNTIME_DIR=RUNTIME, WLR_BACKENDS="headless", WLR_RENDERER="gles2",
               WLR_HEADLESS_OUTPUTS="1", WAYLAND_DISPLAY="", DISPLAY="")
    log = open(f"{B}/labwc.log", "w")
    p = subprocess.Popen(["labwc", "-C", os.path.join(os.path.dirname(os.path.abspath(__file__)), "labwc"), "-d"], env=env, stdout=log, stderr=subprocess.STDOUT)
    xd = None
    for _ in range(100):
        time.sleep(0.1)
        t = open(f"{B}/labwc.log").read()
        if "xwayland is running on display :" in t:
            xd = t.split("xwayland is running on display ")[1].split()[0]; break
    wenv = dict(os.environ, XDG_RUNTIME_DIR=RUNTIME, WAYLAND_DISPLAY="wayland-0")
    subprocess.run(["wlr-randr", "--output", "HEADLESS-1", "--custom-mode", SIZE], env=wenv, capture_output=True)
    return p, xd, wenv

def shot(wenv):
    out = subprocess.run(["grim", "-t", "ppm", "-"], env=wenv, capture_output=True).stdout
    # P6\nW H\n255\n
    parts = out.split(b"\n", 3)
    w, h = map(int, parts[1].split())
    a = np.frombuffer(parts[3], np.uint8).reshape(h, w, 3)
    return a[::4, ::4].astype(np.int16)

def group_rss_mb(pgid):
    """Memory of every process in process group `pgid`, in MB: the sum of
    their proportional set sizes (PSS). Summing resident sizes counted each
    shared library and GPU mapping once per process, so a viewer that
    decodes in helper processes looked several times its real size."""
    total = 0
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open(f"/proc/{pid}/stat") as f:
                stat = f.read()
            fields = stat.rsplit(")", 1)[1].split()
            # After the command: state, ppid, pgrp, ...
            if int(fields[2]) != pgid or stat.split("(", 1)[1].rsplit(")", 1)[0] in NOT_THE_VIEWER:
                continue
            with open(f"/proc/{pid}/smaps_rollup") as f:
                for line in f:
                    if line.startswith("Pss:"):
                        total += int(line.split()[1]) << 10
                        break
        except (OSError, IndexError, ValueError):
            continue
    return total / (1 << 20)

def same(a, b):
    d = np.abs(a - b).max(axis=2)
    return (d > 24).mean() < 0.003

def run_once(cmd, path, xd, wenv, settle=2.0, limit=120.0, home=None):
    keep = home is not None
    home = home or tempfile.mkdtemp(prefix="vb-")
    env = dict(os.environ, DISPLAY=xd, XDG_RUNTIME_DIR=RUNTIME, XDG_CACHE_HOME=f"{home}/cache",
               HOME=home, XDG_DATA_HOME=f"{home}/share",
               XDG_CONFIG_HOME=f"{home}/config", QT_QPA_PLATFORM="xcb", GDK_BACKEND="x11",
               MESA_SHADER_CACHE_DIR=DRIVER_CACHE, __GL_SHADER_DISK_CACHE_PATH=DRIVER_CACHE,
               )
    env.pop("ROSIER_DB", None)
    env.pop("WAYLAND_DISPLAY", None)
    argv = [a.replace("{}", path) for a in cmd.split()]
    # Each run gets a session bus of its own. On the desktop's bus Gwenview
    # opened the file manager on every launch, which then told the user
    # that the run's folder had gone.
    argv = ["dbus-run-session", f"--config-file={DBUS_CONF}", "--", *argv]
    frames = []
    t0 = time.monotonic()
    p = subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    last_change = None
    peak = 0.0
    while True:
        t = time.monotonic() - t0
        a = shot(wenv)
        peak = max(peak, group_rss_mb(p.pid))
        if frames and not same(a, frames[-1][1]):
            last_change = time.monotonic()
        frames.append((t, a))
        # Settled only once the screen has changed at all: a viewer slow to
        # map its window would otherwise end the run on the empty screen.
        if last_change is not None and t > 1.0 and time.monotonic() - last_change > settle:
            break
        if t > limit:
            break
    final = frames[-1][1]
    # Still changing (or never drawn) at the limit: no time, recorded as null.
    timed_out = t > limit
    done = None if timed_out else next(t for t, a in frames if same(a, final))
    ready.stop(p)
    time.sleep(0.5)
    if not keep:
        shutil.rmtree(home, ignore_errors=True)
    return done, final, round(peak, 1)

def main():
    out, runs = sys.argv[1], int(sys.argv[2])
    cases = [c.split("|") for c in sys.argv[3:]]
    machine = ready.require()
    comp, xd, wenv = start_compositor()
    results = json.load(open(out)) if os.path.exists(out) else {}
    results["machine"] = machine
    times = [[] for _ in cases]
    other = [[] for _ in cases]
    mems = [[] for _ in cases]
    # "-warm": one untimed run fills the caches, then every run reuses them.
    homes = [tempfile.mkdtemp(prefix="vb-warm-") if kind.endswith("-warm") else None for _, _, _, kind in cases]
    try:
        # The driver's shader cache, filled once per viewer (see above).
        for cmd in dict.fromkeys(cmd for _, cmd, _, _ in cases):
            path = next(p for _, c, p, _ in cases if c == cmd)
            run_once(cmd, path, xd, wenv, limit=30.0)[0]
        for (name, cmd, path, kind), home in zip(cases, homes):
            if home:
                run_once(cmd, path, xd, wenv, limit=180.0, home=home)
        # Round k runs every viewer once, so a burst of other work on the
        # machine slows all of them instead of one viewer's ten runs. Every
        # other round goes the other way round: the one run second came out
        # about 13 ms slower on a cold folder, with the same binary both times.
        for k in range(runs):
            order = list(enumerate(zip(cases, homes)))
            for i, ((name, cmd, path, kind), home) in order if k % 2 == 0 else reversed(order):
                if times[i][-2:] == [None, None]:
                    continue  # timed out twice in a row; the rest would as well
                for _ in range(TRIES):
                    with ready.Watch() as watch:
                        t, final, mem = run_once(cmd, path, xd, wenv, limit=180.0 if kind.startswith("folder") else 30.0, home=home)
                    if not watch.disturbed:
                        break
                    print(name, kind, os.path.basename(path), k, f"thrown away: other programs used {watch.cpus} CPUs", flush=True)
                else:
                    sys.exit(f"Stopped: {TRIES} runs in a row were disturbed. The runs before them are in {out}.")
                other[i].append(watch.cpus)
                mems[i].append(mem)
                times[i].append(None if t is None else round(t, 3))
                if k == 0:
                    from PIL import Image
                    Image.fromarray(final.astype(np.uint8)).save(f"{B}/final-{name}-{kind}-{os.path.basename(path)}.png")
                print(name, kind, os.path.basename(path), k, "timeout" if t is None else f"{t:.3f}", f"{mem} MB", f"others {watch.cpus} CPUs", flush=True)
                results.setdefault(kind, {}).setdefault(os.path.basename(path), {})[name] = times[i]
                results.setdefault("other_cpus", {}).setdefault(kind, {}).setdefault(os.path.basename(path), {})[name] = other[i]
                results.setdefault("mem", {}).setdefault(kind, {}).setdefault(os.path.basename(path), {})[name] = mems[i]
                json.dump(results, open(out, "w"), indent=1)
    finally:
        comp.kill()
        for home in homes:
            if home:
                shutil.rmtree(home, ignore_errors=True)

if __name__ == "__main__":
    main()
