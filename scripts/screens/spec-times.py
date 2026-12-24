#!/usr/bin/env python3
"""Write tests/screens/times.txt from the timings of a Screenshots run.

    gh run download <run id> -p 'screens-times-*' -D /tmp/times
    scripts/screens/spec-times.py /tmp/times

Use a pull request's run: one on main also runs the light copies everywhere.
"""

import collections
import json
import pathlib
import re
import sys

DISPLAYS = ["x11", "wayland", "windows", "macos"]
OUT = pathlib.Path(__file__).parents[2] / "tests/screens/times.txt"
HEAD = """\
# About how many seconds each spec takes on each display, with the light copy
# a pull request runs on X11. scripts/screens/pick-specs.sh shares the specs
# out over a display's jobs by them. A spec not listed counts as 20 seconds.
# Written by scripts/screens/spec-times.py.
"""


def main() -> None:
    seconds = collections.defaultdict(lambda: dict.fromkeys(DISPLAYS, 0.0))
    for report in pathlib.Path(sys.argv[1]).glob("screens-times-*/report.json"):
        display = report.parent.name.split("-")[2]
        for scenario in json.loads(report.read_text()):
            spec = re.split(r"[/\\]", scenario["spec"])[-1].split(".")[0]
            seconds[spec][display] += scenario["duration_ns"] / 1e9
    rows = [["spec", *DISPLAYS]]
    rows += [[spec, *(str(round(times[d])) for d in DISPLAYS)] for spec, times in sorted(seconds.items())]
    OUT.write_text(HEAD + "".join(" ".join(row) + "\n" for row in rows))


main()
