"""Runs the tools that check the models and the proofs, each in a container of its own."""
import os
from functools import cache
from pathlib import Path
import subprocess
import sys

# What the container may do. It has no network, changes nothing but /out and its own /tmp, and gets
# no more rights than the user has.
CONFINED = ["--network=none", "--read-only", "--tmpfs=/tmp", "--cap-drop=ALL", "--security-opt=no-new-privileges",
            "--pids-limit=256", "--memory=4g", "--memory-swap=4g", "--env=HOME=/tmp"]


@cache
def image(folder: Path):
    """The image of the Dockerfile in `folder`."""
    done = subprocess.run(["docker", "build", "--quiet", str(folder)], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(done.stderr[-4000:])
    return done.stdout.strip()


def run(folder: Path, *args, out=None):
    """Runs the tool of `folder`, which has the files there in /files, and returns what it says. What
    it writes to /out comes to `out`."""
    run = ["docker", "run", "--rm", *CONFINED, f"--volume={folder}:/files:ro"]
    if out:
        run += [f"--volume={out}:/out", f"--user={os.getuid()}:{os.getgid()}"]
    done = subprocess.run([*run, image(folder), *map(str, args)], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(done.stdout[-6000:] + done.stderr[-2000:])
    return done.stdout
