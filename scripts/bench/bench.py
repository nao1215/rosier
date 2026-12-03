"""Time from launching a viewer to its final picture, on a headless labwc with the GPU renderer.

Usage: bench.py <out.json> <runs> <case>...
  case = name|command (with {} for the path)|path|kind
  kind = open, or folder; a kind ending in "-warm" first runs once untimed
         so the viewer's caches are filled.

Example: bench.py open.json 10 "rosier|rosier {}|photo-12mp.jpg|open" "qimgv|qimgv {}|photo-12mp.jpg|open"

The screen is captured with grim every frame; a run ends when nothing has
changed for 2 s, and its time is the first capture equal to the final one.
Needs labwc, Xwayland, grim, wlr-randr, numpy and Pillow. BENCH_DIR (default:
the current directory) holds the run's files; VK_ICD_FILENAMES picks the
Vulkan driver.
"""
import json, os, shutil, signal, subprocess, sys, tempfile, time
import numpy as np

B = os.environ.get("BENCH_DIR", os.getcwd())
RUNTIME = os.path.join(tempfile.gettempdir(), "viewer-bench-runtime")
SIZE = "1920x1080"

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

def same(a, b):
    d = np.abs(a - b).max(axis=2)
    return (d > 24).mean() < 0.003

def run_once(cmd, path, xd, wenv, settle=2.0, limit=120.0, home=None):
    keep = home is not None
    home = home or tempfile.mkdtemp(prefix="vb-")
    env = dict(os.environ, DISPLAY=xd, XDG_RUNTIME_DIR=RUNTIME, XDG_CACHE_HOME=f"{home}/cache",
               ROSIER_DB=f"{home}/rosier.db", QT_QPA_PLATFORM="xcb", GDK_BACKEND="x11",
               )
    env.pop("WAYLAND_DISPLAY", None)
    argv = [a.replace("{}", path) for a in cmd.split()]
    frames = []
    t0 = time.monotonic()
    p = subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    last_change = t0
    while True:
        t = time.monotonic() - t0
        a = shot(wenv)
        if frames and not same(a, frames[-1][1]):
            last_change = time.monotonic()
        frames.append((t, a))
        if t > 1.0 and time.monotonic() - last_change > settle:
            break
        if t > limit:
            break
    final = frames[-1][1]
    done = next(t for t, a in frames if same(a, final))
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    p.wait()
    time.sleep(0.5)
    if not keep:
        shutil.rmtree(home, ignore_errors=True)
    return done, final

def main():
    out, runs = sys.argv[1], int(sys.argv[2])
    comp, xd, wenv = start_compositor()
    results = json.load(open(out)) if os.path.exists(out) else {}
    try:
        for case in sys.argv[3:]:
            name, cmd, path, kind = case.split("|")
            times = []
            # "-warm": one untimed run fills the caches, then every run reuses them.
            home = None
            if kind.endswith("-warm"):
                home = tempfile.mkdtemp(prefix="vb-warm-")
                run_once(cmd, path, xd, wenv, limit=180.0, home=home)
            for k in range(runs):
                t, final = run_once(cmd, path, xd, wenv, limit=180.0 if kind.startswith("folder") else 30.0, home=home)
                times.append(round(t, 3))
                if k == 0:
                    from PIL import Image
                    Image.fromarray(final.astype(np.uint8)).save(f"{B}/final-{name}-{kind}-{os.path.basename(path)}.png")
                print(name, kind, os.path.basename(path), k, f"{t:.3f}", flush=True)
            if home:
                shutil.rmtree(home, ignore_errors=True)
            results.setdefault(kind, {}).setdefault(os.path.basename(path), {})[name] = times
            json.dump(results, open(out, "w"), indent=1)
    finally:
        comp.kill()

if __name__ == "__main__":
    main()
