import os, shutil, subprocess, sys, tempfile, time, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ready

GOOD = {"governors": ["performance"], "clock_capped": False, "power_profile": "performance", "cpu_celsius": 95.0, "clock_reached": 0.98,
        "gpu_busy_percent": 0, "other_cpus": 0.1, "busiest": ["bash"], "free_gb": 30.0}


class Ready(unittest.TestCase):
    def test_a_quiet_machine_is_fit(self):
        self.assertEqual(ready.problems(GOOD), [])

    def test_what_a_machine_does_not_tell_is_not_held_against_it(self):
        unknown = dict.fromkeys(GOOD, None) | {"other_cpus": 0.0, "busiest": []}
        self.assertEqual(ready.problems(unknown), [])

    def test_each_thing_in_the_way_is_said(self):
        for key, value, said in [
            ("governors", ["performance", "powersave"], "governor"),
            ("clock_capped", True, "top CPU clock"),
            ("power_profile", "balanced", "power profile"),
            ("clock_reached", 0.6, "60% of its top clock"),
            ("gpu_busy_percent", 99, "GPU is 99%"),
            ("other_cpus", 6.0, "6.0 CPUs (bash)"),
            ("free_gb", 2.0, "2.0 GB"),
        ]:
            with self.subTest(key):
                wrong = ready.problems(GOOD | {key: value})
                self.assertEqual(len(wrong), 1)
                self.assertIn(said, wrong[0])

    def test_a_wrong_mode_is_never_measured_anyway(self):
        # Measured in another mode, the numbers say nothing of the change, so BENCH_ANYWAY does not
        # let it through. What comes and goes (heat, load) it does.
        for key, value in [("governors", ["powersave"]), ("power_profile", "balanced"), ("clock_capped", True)]:
            with self.subTest(key):
                self.assertEqual(len(ready.modes(GOOD | {key: value})), 1)
        for key, value in [("clock_reached", 0.6), ("other_cpus", 6.0), ("gpu_busy_percent", 99), ("free_gb", 2.0)]:
            with self.subTest(key):
                self.assertEqual(ready.modes(GOOD | {key: value}), [])

    def test_a_clock_short_of_its_top_is_tried_again(self):
        tries = iter([0.85, 0.87, 0.93])
        self.assertEqual(ready.best_clock(lambda: next(tries), rest=0), 0.93)
        tries = iter([0.85, 0.86, 0.84])
        self.assertEqual(ready.best_clock(lambda: next(tries), rest=0), 0.86)
        self.assertIsNone(ready.best_clock(lambda: None, rest=0))

    def test_the_tree_holds_all_that_was_started_here(self):
        procs = {(1, 0): (0, "init", 5.0, 0.0, False), (10, 1): (1, "bench", 2.0, 1.5, False), (11, 2): (10, "viewer", 4.0, 0.5, False),
                 (12, 3): (11, "helper", 3.0, 0.0, False), (20, 1): (1, "render", 9.0, 0.0, False)}
        self.assertEqual(ready.tree(procs, 10), {(10, 1), (11, 2), (12, 3)})
        self.assertEqual(ready.own(procs, 10), 11.0)

    def test_a_program_that_changed_its_name_still_counts(self):
        before = {(20, 7): (1, "sh", 1.0, 0.0, False), (21, 7): (1, "idle", 3.0, 0.0, False), (22, 1): (1, "old", 90.0, 0.0, False)}
        after = {(20, 7): (1, "render", 3.0, 0.0, False), (21, 7): (1, "idle", 3.0, 0.0, False), (22, 9): (1, "new", 1.0, 0.0, False)}
        self.assertEqual(ready.largest(before, after, 10), ["render", "new"])

    def test_a_program_that_only_takes_spare_cpus_is_told_apart(self):
        before = {(20, 1): (1, "indexer", 5.0, 0.0, True), (21, 1): (1, "render", 1.0, 0.0, False)}
        after = {(20, 1): (1, "indexer", 7.0, 0.0, True), (21, 1): (1, "render", 2.0, 0.0, False)}
        self.assertEqual(ready.idle(before, after, 10), 2.0)
        self.assertEqual(ready.largest(before, after, 10), ["render"])

    def test_a_name_cut_inside_a_character_is_read(self):
        with tempfile.TemporaryDirectory() as proc:
            os.mkdir(f"{proc}/7")
            with open(f"{proc}/7/stat", "wb") as f:
                f.write(b"7 (a" + "あああああ".encode()[:14] + b") S 1 " + b"0 " * 9 + b"100 50 200 100 0 0 0 0 42 " + b"0 " * 18 + b"5 0")
            (key, (parent, _, cpu, waited, idle)), = ready.processes(proc).items()
            self.assertEqual((key, parent, cpu * ready.TICKS, waited * ready.TICKS, idle), ((7, 42), 1, 150, 300, True))

    def test_a_clock_that_cannot_be_read_is_not_a_low_one(self):
        with tempfile.TemporaryDirectory() as root:
            os.makedirs(f"{root}/devices/system/cpu/cpu0/cpufreq")
            with open(f"{root}/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "w") as f:
                f.write("5000")
            self.assertIsNone(ready.state(root)["clock_capped"])
            self.assertIsNone(ready.reached(root, 0.05))

    def test_the_state_is_read_from_the_system(self):
        with tempfile.TemporaryDirectory() as root:
            def put(path, text):
                os.makedirs(os.path.dirname(f"{root}/{path}"), exist_ok=True)
                with open(f"{root}/{path}", "w") as f:
                    f.write(text + "\n")
            for n, governor in enumerate(["performance", "powersave"]):
                put(f"devices/system/cpu/cpu{n}/cpufreq/scaling_governor", governor)
                put(f"devices/system/cpu/cpu{n}/cpufreq/scaling_max_freq", "3000")
                put(f"devices/system/cpu/cpu{n}/cpufreq/cpuinfo_max_freq", "5000" if n else "3000")
            put("class/hwmon/hwmon0/name", "nvme")
            put("class/hwmon/hwmon0/temp1_input", "99000")
            put("class/hwmon/hwmon1/name", "k10temp")
            put("class/hwmon/hwmon1/temp1_input", "61500")
            put("class/drm/card1/device/gpu_busy_percent", "7")
            self.assertEqual(ready.state(root), {"governors": ["performance", "powersave"], "clock_capped": True,
                                                 "cpu_celsius": 61.5, "gpu_busy_percent": 7})
            self.assertEqual(set(ready.state(f"{root}/none").values()), {None})

    def test_a_program_started_here_is_not_seen_as_another(self):
        spin = "import time\nt = time.monotonic()\nwhile time.monotonic() - t < 1: pass"
        start = ready.processes()
        # One waited for, so gone at the end, and one still there.
        subprocess.run([sys.executable, "-c", spin])
        p = subprocess.Popen([sys.executable, "-c", spin + "\ntime.sleep(5)"])
        try:
            time.sleep(1.5)
            now = ready.processes()
            self.assertGreater(ready.own(now, os.getpid()) - ready.own(start, os.getpid()), 0.8)
        finally:
            p.kill()
            p.wait()

    @unittest.skipUnless(shutil.which("systemd-run"), "needs systemd")
    def test_a_child_nobody_waited_for_counts_as_the_benchmarks(self):
        if subprocess.run(["systemd-run", "--user", "--scope", "-q", "true"], capture_output=True).returncode:
            self.skipTest("no user systemd to make a scope")
        # `sh` ends without waiting for a child in a session of its own.
        code = ("import sys; sys.path.insert(0, sys.argv[1]); import os, shutil, subprocess, time, ready\n"
                "ready.look = lambda: dict.fromkeys(('governors', 'clock_capped', 'power_profile', 'clock_reached',"
                " 'gpu_busy_percent', 'free_gb', 'busiest')) | {'other_cpus': 0.0}\n"
                "ready.require()\n"
                "a = ready.own_cpu(ready.processes())\n"
                "subprocess.run(['sh', '-c', 'setsid timeout 1 sh -c \"while :; do :; done\" &'])\n"
                "time.sleep(1.5)\n"
                "print(ready.own_scope() is not None, ready.own_cpu(ready.processes()) - a)")
        with tempfile.NamedTemporaryFile("w", suffix=".py") as f:
            f.write(code)
            f.flush()
            env = {k: v for k, v in os.environ.items() if k != "BENCH_SCOPE"}
            out = subprocess.run([sys.executable, f.name, os.path.dirname(ready.__file__)], capture_output=True, text=True, env=env)
        scoped, spent = out.stdout.split()
        self.assertEqual(scoped, "True")
        self.assertGreater(float(spent), 0.7)

    def test_an_orphan_of_a_killed_group_does_not_stay(self):
        code = ("import sys; sys.path.insert(0, sys.argv[1]); import ctypes, os, signal, subprocess, time, ready\n"
                "ctypes.CDLL(None).prctl(36, 1, 0, 0, 0)\n"
                "p = subprocess.Popen(['sh', '-c', 'sleep 60 & wait'], start_new_session=True)\n"
                "time.sleep(0.3); os.killpg(p.pid, signal.SIGKILL); p.wait(); ready.reap(p.pid)\n"
                "print(len(ready.tree(ready.processes(), os.getpid())))")
        out = subprocess.run([sys.executable, "-c", code, os.path.dirname(ready.__file__)], capture_output=True, text=True)
        self.assertEqual(out.stdout.strip(), "1", out.stderr)


if __name__ == "__main__":
    unittest.main()
