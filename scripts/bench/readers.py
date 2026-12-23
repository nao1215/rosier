"""How comic viewers open a book, turn its pages and keep up, on the headless
labwc of bench.py.

Usage: readers.py <out.json> <runs> [--books cbz,cbr,cb7,pdf] <viewer>=<command>...
  viewer = rosier, yacreader, mcomix or opencomic (their keys and settings
           are below); command = how to start it, without the book. It must
           draw through X11, where the keys go (opencomic takes
           --ozone-platform=x11).

Example: readers.py readers.json 10 rosier=target/release/rosier "mcomix=python3 -m mcomix"

Opens the books of books.py in BENCH_DIR (default: the current directory).
Every page says its number, which is read from the screen, so a viewer is
timed up to the page asked for and not up to a splash screen or an old page.
One run is, for each viewer and book:
    open    launch until page 1 is on screen
    turn    5 pages, two a second: each key press until the next page
    burst   40 presses, 25 a second: the last press until the page they lead
            to. "burst_page" is where the viewer stopped, 46 if it took all
    end     End, until the last page (200 pages in, not read ahead by any)
Seconds, or null after LIMIT. "peak_mb" is the most memory (PSS of the viewer
and all it starts) and "after_mb" what it holds 1 s after the end.
Only the first READ runs go past "open": the rest differs little from run to
run and takes most of the time.

Made alike for all: one page at a time fitted to the window, no page-turn
animation, no update check, a fresh home for every run (they go on from the
last page read otherwise) on the disk of BENCH_DIR, the book in the disk
cache. How far each reads ahead is left as it comes: it is part of what is
measured. Each round runs every viewer once. The screen is read about every
20 ms, which is how fine the times are. See ready.py for the machine, and for
runs thrown away.
"""
import json, os, shutil, signal, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np

import bench, books, ready

LIMIT = 30.0
TURNS, BURST, EVERY, READ = 5, 40, 0.04, 3
# The band of a page fitted to the screen, below any toolbar.
STRIP = "0,440 1920x240"


def put(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def yacreader(home):
    put(f"{home}/share/YACReader/YACReaderCommon.ini", "[General]\nLAST_VERSION_INSTALLED=10.6.0\n")
    put(f"{home}/share/YACReader/YACReader/YACReader.ini", "[General]\nLAST_VERSION_CHECK=2099-01-01\n")


def mcomix(home):
    put(f"{home}/config/mcomix/preferences.conf", json.dumps({"store recent file info": False, "auto open next archive": False}))


def opencomic(home):
    """Its settings are only kept with everything else it writes, so they are
    changed in the file its first, untimed run left."""
    for path in (f"{home}/config/{d}/storage/config.json" for d in ("OpenComic", "opencomic")):
        if os.path.exists(path):
            with open(path) as f:
                config = json.load(f)
            config.update(readingViewSpeed=0, checkReleases=False, restoreTabsFromLastSession=False)
            put(path, json.dumps(config))
            return
    sys.exit("opencomic left no config.json")


# next page, last page, a key that turns two pages at a time into one,
# settings, and whether those need the files of a first run.
VIEWERS = {
    "rosier": ("Next", "End", "b", None, False),
    "yacreader": ("Right", "End", None, yacreader, False),
    "mcomix": ("Next", "End", None, mcomix, False),
    "opencomic": ("Right", "End", None, opencomic, True),
}


class Run:
    """One viewer with one book open."""

    def __init__(self, command, book, home, xd, wenv):
        self.wenv, self.xenv = wenv, dict(os.environ, DISPLAY=xd)
        os.makedirs(f"{home}/tmp", exist_ok=True)
        env = dict(os.environ, DISPLAY=xd, XDG_RUNTIME_DIR=bench.RUNTIME, HOME=home, TMPDIR=f"{home}/tmp",
                   XDG_CACHE_HOME=f"{home}/cache", XDG_CONFIG_HOME=f"{home}/config", XDG_DATA_HOME=f"{home}/share",
                   ROSIER_DB=f"{home}/rosier.db", QT_QPA_PLATFORM="xcb", GDK_BACKEND="x11", LANG="C.UTF-8",
                   LC_ALL="C.UTF-8", LANGUAGE="en", MESA_SHADER_CACHE_DIR=bench.DRIVER_CACHE)
        env.pop("WAYLAND_DISPLAY", None)
        argv = ["dbus-run-session", f"--config-file={bench.DBUS_CONF}", "--", *command.split(), book]
        self.started = time.monotonic()
        self.p = subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self.peak, self.done = 0.0, threading.Event()
        self.watcher = threading.Thread(target=self.watch, daemon=True)
        self.watcher.start()

    def watch(self):
        while not self.done.wait(0.5):
            self.peak = max(self.peak, self.memory())

    def memory(self):
        return bench.group_rss_mb(self.p.pid)

    def pages(self):
        out = subprocess.run(["grim", "-g", STRIP, "-t", "ppm", "-"], env=self.wenv, capture_output=True).stdout
        head, size, _, data = out.split(b"\n", 3)
        w, h = map(int, size.split())
        return books.read_band(np.frombuffer(data, np.uint8).reshape(h, w, 3)[::4, ::4])

    def until(self, page, t0, limit=LIMIT):
        """Seconds from `t0` until `page` alone is on screen, or None."""
        while (now := time.monotonic()) - t0 < limit and self.p.poll() is None:
            if self.pages() == [page]:
                return round(now - t0, 3)
        return None

    def key(self, name):
        t0 = time.monotonic()
        subprocess.run(["xdotool", "key", "--clearmodifiers", name], env=self.xenv, capture_output=True)
        return t0

    def close(self):
        self.done.set()
        self.watcher.join()
        try:
            os.killpg(self.p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        self.p.wait()
        ready.reap(self.p.pid)
        time.sleep(0.5)


def measure(run, viewer, pages, read):
    forward, last, single = VIEWERS[viewer][:3]
    r = {"open": run.until(1, run.started), "turn": [], "burst": None, "burst_page": None, "end": None}
    if r["open"] is None or not read:
        return r
    time.sleep(1.5)
    # The first key sent to a window on Xwayland can be lost (rosier's was).
    # Every viewer gets one that does nothing.
    run.key("Shift_L")
    if single:
        run.key(single)
    time.sleep(0.5)
    page = 1
    for _ in range(TURNS):
        t0 = run.key(forward)
        page += 1
        took = run.until(page, t0)
        r["turn"].append(took)
        if took is None:
            return r
        time.sleep(max(0.0, 0.5 - (time.monotonic() - t0)))
    t0 = time.monotonic()
    for k in range(BURST):
        time.sleep(max(0.0, t0 + k * EVERY - time.monotonic()))
        pressed = run.key(forward)
    r["burst"] = run.until(page + BURST, pressed, 10.0)
    r["burst_page"] = page + BURST if r["burst"] is not None else next(iter(run.pages()), None)
    time.sleep(0.5)
    r["end"] = run.until(pages, run.key(last))
    time.sleep(1)
    r["after_mb"] = round(run.memory())
    return r


def main():
    args = sys.argv[1:]
    kinds = ["cbz", "cbr", "cb7", "pdf"]
    if "--books" in args:
        k = args.index("--books")
        kinds = args[k + 1].split(",")
        del args[k : k + 2]
    out, runs = args[0], int(args[1])
    viewers = dict(a.split("=", 1) for a in args[2:])
    if not viewers or set(viewers) - set(VIEWERS):
        sys.exit(f"viewers: {', '.join(VIEWERS)}")
    files = {k: os.path.abspath(os.path.join(bench.B, "books", f"book.{k}")) for k in kinds}
    machine = ready.require()
    comp, xd, wenv = bench.start_compositor()
    results = {"machine": machine, "runs": runs, "viewers": viewers, "books": {}}
    root = tempfile.mkdtemp(prefix="readers-", dir=bench.B)
    try:
        homes = {}
        for viewer, command in viewers.items():
            home = homes[viewer] = f"{root}/{viewer}"
            os.makedirs(home)
            settings, first = VIEWERS[viewer][3:]
            if settings and not first:
                settings(home)
            # Untimed: fills the driver's shader cache, and leaves the
            # settings of those that write them themselves.
            warm = f"{root}/warm-{viewer}"
            shutil.copytree(home, warm)
            run = Run(command, files[kinds[0]], warm, xd, wenv)
            seen = run.until(1, run.started)
            time.sleep(3)
            if first:
                # Asked to quit, so that it saves what it has.
                os.killpg(run.p.pid, signal.SIGTERM)
                time.sleep(3)
                settings(warm)
                shutil.copytree(f"{warm}/config", f"{home}/config", ignore_dangling_symlinks=True, ignore=shutil.ignore_patterns("Singleton*"))
            run.close()
            if seen is None:
                sys.exit(f"{viewer} did not show the first page")
        for n in range(runs):
            for kind, book in files.items():
                with open(book, "rb") as f:
                    while f.read(1 << 24):
                        pass
                for viewer, command in viewers.items():
                    rows = results["books"].setdefault(kind, {}).setdefault(viewer, [])
                    if [r["open"] for r in rows[-2:]] == [None, None]:
                        continue  # it cannot open this one
                    for _ in range(bench.TRIES):
                        home = tempfile.mkdtemp(dir=root)
                        shutil.copytree(homes[viewer], home, dirs_exist_ok=True)
                        with ready.Watch() as watch:
                            run = Run(command, book, home, xd, wenv)
                            try:
                                row = measure(run, viewer, 200, n < READ)
                            finally:
                                run.close()
                        shutil.rmtree(home, ignore_errors=True)
                        if not watch.disturbed:
                            break
                        print(f"{viewer} {kind} {n}: thrown away, other programs used {watch.cpus} CPUs", flush=True)
                    else:
                        sys.exit(f"Stopped: {bench.TRIES} runs in a row were disturbed. The runs before them are in {out}.")
                    row.update(peak_mb=round(run.peak) if n < READ else None, other_cpus=watch.cpus)
                    rows.append(row)
                    print(viewer, kind, n, json.dumps(row), flush=True)
                    with open(out, "w") as f:
                        json.dump(results, f, indent=1)
    finally:
        comp.kill()
        shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    main()
