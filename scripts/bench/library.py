"""How rosier copes with a big library of your own: how long until each
screen settles, and how much memory it holds, from an empty cache.

Usage: library.py <rosier (devtools build)> <work dir> <out.json> <folder>... [--book REL]
  The folders are added to a fresh library in <work dir> (its database and
  thumbnail cache live there, so a library on another disk keeps its
  thumbnails on that disk), then rosier is driven through:
    scan        `rosier scan` of the folders, before the window opens
    first       launch to the first screen of thumbnails, settled
    pagedown    300 presses of Page Down, one every 0.1 s, then settled
    end         End (the last tiles), settled
    home        Home, settled
    rescan      `rosier scan` again, with nothing changed
  With --book, also (REL is a book under the first folder):
    open        the book opened from the command line, its first page shown
    turn        20 presses of Right, each once the spread before settled;
                the seconds are the slowest of them
    last        End in the book, settled
  Each step records the seconds until rosier says it is idle and the
  screen stops changing, and the most memory (PSS of rosier and its
  helpers, MB) during it; the memory 10 s after the step ends is kept too.
  A step not settled within LIMIT has null seconds, and ends the run.
  The machine is checked first (see ready.py), and its state is kept as
  "machine". A step during which other programs used the CPU ends the run
  too, as the steps go on from each other and one cannot be made again.
  Nothing in the output names a file: folders are kept as counts only.

Runs on the headless labwc of bench.py (BENCH_DIR holds its files).
"""
import atexit, json, os, signal, subprocess, sys, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench
import ready

SETTLE = 2.0
LIMIT = 900.0


def main():
    args = sys.argv[1:]
    book = None
    if "--book" in args:
        k = args.index("--book")
        book = args[k + 1]
        del args[k : k + 2]
    binary, work, out, folders = args[0], os.path.abspath(args[1]), args[2], args[3:]
    for sub in ("data", "cache", "share", "config"):
        path = os.path.join(work, sub)
        # Kept from a run before, its thumbnails would be measured warm.
        if os.path.isdir(path) and os.listdir(path):
            sys.exit(f"{path} is not empty: give a new work dir")
        os.makedirs(path, exist_ok=True)
    db = os.path.join(work, "data", "rosier.db")
    env = dict(os.environ, HOME=work, XDG_CACHE_HOME=f"{work}/cache", XDG_DATA_HOME=f"{work}/share",
               XDG_CONFIG_HOME=f"{work}/config", ROSIER_DB=db, ROSIER_BUSY_FILE=f"{work}/busy",
               MESA_SHADER_CACHE_DIR=bench.DRIVER_CACHE, LANG="en_US.UTF-8", LC_ALL="en_US.UTF-8", LANGUAGE="en")
    env.pop("WAYLAND_DISPLAY", None)
    results = {"folders": len(folders), "machine": ready.require()}

    def save():
        json.dump(results, open(out, "w"), indent=1)

    def undisturbed(name, watch):
        results[name]["other_cpus"] = watch.cpus
        if watch.disturbed:
            save()
            sys.exit(f"Stopped at {name}: other programs used {watch.cpus} CPUs meanwhile")

    def scan(name):
        with ready.Watch() as other:
            t0 = time.monotonic()
            subprocess.run([binary, "scan"], env=env, stdout=subprocess.DEVNULL, check=True)
            took = time.monotonic() - t0
        results[name] = {"seconds": round(took, 2)}
        undisturbed(name, other)

    subprocess.run([binary, "add", *folders], env=env, stdout=subprocess.DEVNULL, check=True)
    scan("scan")
    info = subprocess.run([binary, "info", "--json"], env=env, capture_output=True, text=True).stdout
    try:
        results["library"] = {k: v for k, v in json.loads(info).items() if k in ("items", "images", "videos", "books")}
    except ValueError:
        results["library"] = info[-400:]

    started = []

    def clean_up():
        """However the run ends: leaves nothing running."""
        for p in started:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait()
            ready.reap(p.pid)
        comp.kill()

    comp, xd, wenv = bench.start_compositor()
    atexit.register(clean_up)
    genv = dict(env, DISPLAY=xd, XDG_RUNTIME_DIR=bench.RUNTIME)
    x = lambda *a: subprocess.run(["xdotool", *a], env=dict(os.environ, DISPLAY=xd), capture_output=True, check=True)

    def launch(argv):
        open(f"{work}/data/session", "w").write("scope all\nplayer 0\n")
        started.append(subprocess.Popen([binary, *argv], env=genv, stdout=subprocess.DEVNULL,
                                        stderr=open(f"{work}/rosier.log", "a"), start_new_session=True))
        return started[-1]

    def focus():
        # The window takes keys once its title bar is clicked. That bar is
        # labwc's, so rosier never sees the pointer there and takes it to be
        # where the screen began (the middle), where a video tile coming to
        # rest plays under it. The pointer goes on to the empty foot of the
        # sidebar, over no tile.
        x("mousemove", "900", "12", "click", "1")
        x("mousemove", "120", "900")
        x("mousemove", "124", "904")
        time.sleep(0.5)

    def busy():
        try:
            return open(f"{work}/busy").read().strip() != "idle"
        except OSError:
            return True

    def still(p, t0):
        """The seconds from `t0` until rosier was idle with a still screen,
        both without a break for SETTLE. None if that did not come."""
        last, since = None, None
        while time.monotonic() - t0 < LIMIT and p.poll() is None:
            frame = bench.shot(wenv)
            now = time.monotonic()
            same = last is not None and frame.shape == last.shape and abs(frame - last).max() < 8
            last = frame
            if same and not busy():
                since = since or now
                if now - since >= SETTLE:
                    return since - t0
            else:
                since = None
            time.sleep(0.1)
        return None

    def settle(p, name, act=None, t0=None):
        """Runs `act`, then waits for rosier idle and a still screen. The
        memory is read all along, on a thread of its own. `act` may give the
        seconds itself."""
        peak, done = [0.0], threading.Event()

        def watch():
            while not done.is_set() and p.poll() is None:
                peak[0] = max(peak[0], bench.group_rss_mb(p.pid))
                done.wait(0.1)

        watcher = threading.Thread(target=watch)
        watcher.start()
        try:
            with ready.Watch() as other:
                t0 = t0 or time.monotonic()
                seconds = (act() if act else None) or still(p, t0)
        finally:
            done.set()
            watcher.join()
        time.sleep(10)
        after = bench.group_rss_mb(p.pid) if p.poll() is None else None
        results[name] = {"seconds": seconds and round(seconds, 2), "peak_mb": round(peak[0]),
                         "after_10s_mb": after and round(after), "alive": p.poll() is None}
        undisturbed(name, other)
        save()
        print(f"{name}: {results[name]}", file=sys.stderr)
        if seconds is None:
            sys.exit(f"{name} did not settle")

    t0 = time.monotonic()
    p = launch([])
    settle(p, "first", t0=t0)
    focus()

    def pages():
        for _ in range(300):
            x("key", "Next")
            time.sleep(0.1)

    settle(p, "pagedown", pages)
    settle(p, "end", lambda: x("key", "End") and None)
    settle(p, "home", lambda: x("key", "Home") and None)
    (open(f"{work}/busy.quit", "w").close())
    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
    os.remove(f"{work}/busy.quit")
    scan("rescan")
    save()

    if book:
        t0 = time.monotonic()
        p = launch([os.path.join(folders[0], book)])
        settle(p, "open", t0=t0)
        focus()

        def turn():
            slowest = 0.0
            for _ in range(20):
                t0 = time.monotonic()
                x("key", "Right")
                took = still(p, t0)
                if took is None:
                    return None
                slowest = max(slowest, took)
            return slowest

        settle(p, "turn", turn)
        settle(p, "last", lambda: x("key", "End") and None)
        open(f"{work}/busy.quit", "w").close()
        try:
            p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
        os.remove(f"{work}/busy.quit")


if __name__ == "__main__":
    main()
