import os, subprocess, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ready

GOOD = {"governors": ["performance"], "clock_capped": False, "power_profile": "performance", "cpu_celsius": 50.0,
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
            ("cpu_celsius", 93.5, "94 C"),
            ("gpu_busy_percent", 99, "GPU is 99%"),
            ("other_cpus", 6.0, "6.0 CPUs (bash)"),
            ("free_gb", 2.0, "2.0 GB"),
        ]:
            with self.subTest(key):
                wrong = ready.problems(GOOD | {key: value})
                self.assertEqual(len(wrong), 1)
                self.assertIn(said, wrong[0])

    def test_only_programs_not_started_here_count(self):
        before = {1: (0, "init", 5.0), 10: (1, "bench", 1.0), 20: (1, "render", 3.0)}
        after = {1: (0, "init", 5.0), 10: (1, "bench", 2.0), 11: (10, "viewer", 4.0), 12: (11, "helper", 4.0),
                 20: (1, "render", 5.5), 21: (20, "render", 1.0)}
        self.assertEqual(ready.others(before, after, 10), [(2.5, "render"), (1.0, "render")])

    def test_a_process_id_used_again_does_not_count_backwards(self):
        before = {20: (1, "old", 90.0)}
        self.assertEqual(ready.others(before, {20: (1, "new", 1.0)}, 10), [])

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
        before = ready.processes()
        p = subprocess.Popen([sys.executable, "-c", spin + "\ntime.sleep(5)"])
        try:
            import time
            time.sleep(1.5)
            after = ready.processes()
            self.assertGreater(after[p.pid][2], 0.3)
            mine = sum(u for u, _ in ready.others(before, after, os.getpid()))
            all_of_it = sum(u for u, _ in ready.others(before, after, -1))
            self.assertGreater(all_of_it - mine, 0.3)
        finally:
            p.kill()
            p.wait()


if __name__ == "__main__":
    unittest.main()
