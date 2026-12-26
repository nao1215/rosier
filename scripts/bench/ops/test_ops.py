"""Pure parser, trace correlation, fixture and regression checks (no display)."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock

from compare import compare, regression, summarize
from make_library import photo, valid
from run import TraceReader, latency, parse_flow


class OpsTests(unittest.TestCase):
    def test_repeat_and_quoting(self):
        steps = parse_flow('session file "a b.jpg"\nrepeat 2\nrepeat 3\nop next key Right\nend\nend')
        self.assertEqual(steps[0], ["session", "file", "a b.jpg"])
        self.assertEqual(steps[1:], [["op", "next", "key", "Right"]] * 6)

    def test_bad_flows_fail_before_start(self):
        for flow in ("repeat 0", "repeat 2\nkey Right", "end", "op x wait 5", "op x key Left Right",
                     "wheel 5 5 0", "unknown", "repeat 2\nsession player 1\nend", "op x click 1"):
            with self.subTest(flow=flow), self.assertRaises(ValueError): parse_flow(flow)

    def test_all_shipped_flows_parse(self):
        for path in (Path(__file__).parent / "flows").glob("*.flow"):
            self.assertTrue(parse_flow(path.read_text()), path)

    def test_statistics_and_threshold_boundaries(self):
        self.assertEqual(summarize(list(range(1, 21))), dict(n=20, median=10.5, p90=18, min=1, max=20))
        self.assertEqual(summarize([3])["p90"], 3)
        for bad in ([], [-1], [float("nan")], [float("inf")]):
            with self.assertRaises(ValueError): summarize(bad)
        self.assertFalse(regression(32, 40))  # Exactly 25% and 8 ms.
        self.assertTrue(regression(32, 40.01))
        self.assertFalse(regression(1, 5))  # Large ratio, tiny absolute change.
        self.assertFalse(regression(100, 120))  # Large absolute change, small ratio.
        self.assertTrue(regression(100, 120, percent=10, ms=15))
        self.assertFalse(regression(0, 8)); self.assertTrue(regression(0, 8.1))

    def test_compare_missing_operations_are_not_silently_skipped(self):
        a = {"open": summarize([10] * 20)}
        text, failed = compare(a, {"open": summarize([20] * 20)})
        self.assertTrue(failed); self.assertIn("REGRESSION", text)
        text, failed = compare(a, {"next": summarize([2])})
        self.assertTrue(failed); self.assertIn("MISSING", text)

    def test_compare_cli_exit_status_and_incomplete_runs(self):
        with tempfile.TemporaryDirectory() as d:
            base, new = Path(d) / "base.json", Path(d) / "new.json"
            base.write_text(json.dumps(dict(ops={"open": summarize([10])}, complete=True)))
            command = [sys.executable, str(Path(__file__).with_name("compare.py")), str(base), str(new)]
            for value, complete, code in ((11, True, 0), (20, True, 1), (11, False, 2)):
                new.write_text(json.dumps(dict(ops={"open": summarize([value])}, complete=complete)))
                self.assertEqual(subprocess.run(command, capture_output=True).returncode, code)

    def test_partial_trace_lines_and_sequences(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "trace"
            reader = TraceReader(path, Mock(), 1)
            self.assertEqual(reader.read(), [])
            row = json.dumps(dict(seq=0, input="startup", ms=10, t=0)).encode()
            path.write_bytes(row[:10]); self.assertEqual(reader.read(), [])
            with path.open("ab") as f: f.write(row[10:] + b"\n")
            self.assertEqual(reader.read()[0]["ms"], 10)
            self.assertEqual(reader.read(), [])
            with path.open("ab") as f: f.write(row + b"\n")
            with self.assertRaises(RuntimeError): reader.read()

    def test_a_modifier_held_for_a_wheel_is_not_a_key(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "trace"
            rows = [dict(seq=k, input=i, ms=1, t=0) for k, i in enumerate(["key:control", "key:0"])]
            path.write_text("".join(json.dumps(r) + "\n" for r in rows))
            reader = TraceReader(path, Mock(poll=Mock(return_value=None)), 1)
            self.assertEqual([r["input"] for r in reader.wait("key:")], ["key:0"])

    def test_multi_input_latency_uses_app_timestamps(self):
        self.assertAlmostEqual(latency([dict(t=.2, ms=40), dict(t=.21, ms=50)]), 60)

    def test_fixture_seed_and_missing_cache_file(self):
        a = photo((64, 48), 1).tobytes()
        self.assertEqual(a, photo((64, 48), 1).tobytes())
        self.assertNotEqual(a, photo((64, 48), 2).tobytes())
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "manifest.json").write_text(json.dumps(dict(digest="abc", files={"one.jpg": 4})))
            self.assertFalse(valid(root, "abc"))
            (root / "one.jpg").write_bytes(b"1234")
            self.assertTrue(valid(root, "abc")); self.assertFalse(valid(root, "def"))


if __name__ == "__main__": unittest.main()
