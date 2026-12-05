"""Long-run test: rosier driven for a long time over a big library, its
memory and threads sampled every second, to find growth and crashes.

Usage: soak.py <rosier (devtools build)> <library dir> <scenario> <minutes> <out.json>
  scenario: scroll     the All view paged down and up through every tile
            slideshow  four panes, each its own one-second slideshow
            strip      one picture, the pointer resting on the filmstrip's
                       right end, then its left end, over and over
Runs on the headless labwc of bench.py (BENCH_DIR holds its files).
Prints the resident memory of the first and last five minutes and
whether rosier was still running at the end.
"""
import json, os, signal, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench

def main():
    binary, lib, scenario, minutes, out = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4]), sys.argv[5]
    comp, xd, wenv = bench.start_compositor()
    home = tempfile.mkdtemp(prefix="soak-")
    db = f"{home}/data/rosier.db"
    os.makedirs(os.path.dirname(db))
    pics = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(lib) for f in fs if f.lower().endswith((".jpg", ".png")))
    session = {
        "scroll": ["scope all", "player 0"],
        "slideshow": ["player 1", "split 4", "focused 0", "interval 1"]
        + [l for k in range(4) for l in (f"pane-folder {os.path.dirname(pics[k * len(pics) // 4])}", f"file {pics[k * len(pics) // 4]}")],
        "strip": ["player 1", "split 1", "focused 0", f"pane-folder {os.path.dirname(pics[len(pics) // 2])}", f"file {pics[len(pics) // 2]}"],
    }[scenario]
    open(f"{home}/data/session", "w").write("\n".join(session) + "\n")
    subprocess.run([binary, "index", lib], env=dict(os.environ, ROSIER_DB=db), stdout=subprocess.DEVNULL, check=True)
    env = dict(os.environ, DISPLAY=xd, XDG_RUNTIME_DIR=bench.RUNTIME, HOME=home, XDG_CACHE_HOME=f"{home}/cache",
               XDG_DATA_HOME=f"{home}/share", XDG_CONFIG_HOME=f"{home}/config", ROSIER_DB=db,
               MESA_SHADER_CACHE_DIR=bench.DRIVER_CACHE)
    env.pop("WAYLAND_DISPLAY", None)
    p = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL, stderr=open(f"{home}/rosier.log", "w"), start_new_session=True)
    x = lambda *a: subprocess.run(["xdotool", *a], env=dict(os.environ, DISPLAY=xd), capture_output=True)
    time.sleep(5)
    x("mousemove", "900", "12", "click", "1")
    time.sleep(1)
    if scenario == "slideshow":
        for _ in range(4):
            x("key", "space")
            x("key", "Tab")
    samples = []
    t0 = time.monotonic()
    step = 0
    while time.monotonic() - t0 < minutes * 60:
        if p.poll() is not None:
            break
        if scenario == "scroll":
            # Down through everything, then back to the top.
            x("key", "Next") if (step // 600) % 2 == 0 else x("key", "Prior")
        elif scenario == "strip":
            # 20 s on the right end, 20 s on the left, the picture moved on
            # with a click now and then.
            phase = (step // 20) % 2
            x("mousemove", "640", "400")
            x("mousemove", "1074" if phase == 0 else "206", "692")
            if step % 37 == 0:
                x("click", "1")
        threads = len(os.listdir(f"/proc/{p.pid}/task")) if os.path.exists(f"/proc/{p.pid}") else 0
        samples.append((round(time.monotonic() - t0, 1), round(bench.group_rss_mb(p.pid), 1), threads))
        step += 1
        time.sleep(max(0.0, t0 + step - time.monotonic()))
    alive = p.poll() is None
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    comp.kill()
    json.dump({"scenario": scenario, "minutes": minutes, "alive": alive, "exit": p.returncode,
               "samples": samples, "log": open(f"{home}/rosier.log").read()[-4000:]}, open(out, "w"))
    span = int(min(300, len(samples) / 3))
    first = statistics.median(s[1] for s in samples[:span]) if samples else 0
    last = statistics.median(s[1] for s in samples[-span:]) if samples else 0
    print(f"{scenario}: {len(samples)} s, alive {alive}, RSS first {first:.0f} MB, last {last:.0f} MB, "
          f"max {max(s[1] for s in samples):.0f} MB, threads {samples[-1][2] if samples else 0}")

if __name__ == "__main__":
    main()
