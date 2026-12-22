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
    turn        20 presses of Right, each to its spread settled
    last        End in the book, settled
  Each step records the seconds until rosier says it is idle and the
  screen stops changing, and the most memory (PSS of rosier and its
  helpers, MB) during it; the memory 10 s after the step ends is kept too.
  Nothing in the output names a file: folders are kept as counts only.

Runs on the headless labwc of bench.py (BENCH_DIR holds its files).
"""
import json, os, signal, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench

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
        os.makedirs(os.path.join(work, sub), exist_ok=True)
    db = os.path.join(work, "data", "rosier.db")
    env = dict(os.environ, HOME=work, XDG_CACHE_HOME=f"{work}/cache", XDG_DATA_HOME=f"{work}/share",
               XDG_CONFIG_HOME=f"{work}/config", ROSIER_DB=db, ROSIER_BUSY_FILE=f"{work}/busy",
               MESA_SHADER_CACHE_DIR=bench.DRIVER_CACHE, LANG="en_US.UTF-8", LC_ALL="en_US.UTF-8", LANGUAGE="en")
    env.pop("WAYLAND_DISPLAY", None)
    results = {"folders": len(folders)}

    def scan(name):
        t0 = time.monotonic()
        subprocess.run([binary, "scan"], env=env, stdout=subprocess.DEVNULL, check=True)
        results[name] = {"seconds": round(time.monotonic() - t0, 2)}

    subprocess.run([binary, "add", *folders], env=env, stdout=subprocess.DEVNULL, check=True)
    scan("scan")
    info = subprocess.run([binary, "info", "--json"], env=env, capture_output=True, text=True).stdout
    try:
        results["library"] = {k: v for k, v in json.loads(info).items() if k in ("items", "images", "videos", "books")}
    except ValueError:
        results["library"] = info[-400:]

    comp, xd, wenv = bench.start_compositor()
    genv = dict(env, DISPLAY=xd, XDG_RUNTIME_DIR=bench.RUNTIME)
    x = lambda *a: subprocess.run(["xdotool", *a], env=dict(os.environ, DISPLAY=xd), capture_output=True)

    def launch(argv):
        open(f"{work}/data/session", "w").write("scope all\nplayer 0\n")
        return subprocess.Popen([binary, *argv], env=genv, stdout=subprocess.DEVNULL,
                                stderr=open(f"{work}/rosier.log", "a"), start_new_session=True)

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

    def settle(p, name, act=None):
        """Runs `act`, then waits for rosier idle and a still screen."""
        peak = 0.0
        t0 = time.monotonic()
        if act:
            act()
        last, still_since, done_at = None, None, None
        while time.monotonic() - t0 < LIMIT and p.poll() is None:
            peak = max(peak, bench.group_rss_mb(p.pid))
            frame = bench.shot(wenv)
            now = time.monotonic()
            if last is not None and frame.shape == last.shape and abs(frame - last).max() < 8:
                still_since = still_since or now
            else:
                still_since, done_at = None, None
            last = frame
            if still_since and not busy():
                done_at = done_at or still_since
                if now - still_since >= SETTLE:
                    break
            time.sleep(0.1)
        seconds = round((done_at or time.monotonic()) - t0, 2)
        time.sleep(10)
        after = bench.group_rss_mb(p.pid) if p.poll() is None else None
        results[name] = {"seconds": seconds, "peak_mb": round(peak), "after_10s_mb": after and round(after),
                         "alive": p.poll() is None}
        print(f"{name}: {results[name]}", file=sys.stderr)

    p = launch([])
    time.sleep(1)
    settle(p, "first")
    focus()

    def pages():
        for _ in range(300):
            x("key", "Next")
            time.sleep(0.1)

    settle(p, "pagedown", pages)
    settle(p, "end", lambda: x("key", "End"))
    settle(p, "home", lambda: x("key", "Home"))
    (open(f"{work}/busy.quit", "w").close())
    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
    os.remove(f"{work}/busy.quit")
    scan("rescan")

    if book:
        p = launch([os.path.join(folders[0], book)])
        settle(p, "open")
        focus()

        def turn():
            for _ in range(20):
                x("key", "Right")
                time.sleep(0.15)

        settle(p, "turn", turn)
        settle(p, "last", lambda: x("key", "End"))
        open(f"{work}/busy.quit", "w").close()
        try:
            p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
        os.remove(f"{work}/busy.quit")

    comp.kill()
    json.dump(results, open(out, "w"), indent=1)


if __name__ == "__main__":
    main()
