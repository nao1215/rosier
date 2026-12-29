#!/bin/bash
# stuck-tests.sh SECONDS: writes where every thread of the unit tests is if they still
# run after SECONDS, and ends them, so the job fails with something to go by.
#
# Two tests that play many videos stopped for good once on a CI runner, at the
# same moment, and the log said no more than that. For CI only, as it ends the first
# program of that name it finds.
set -u
[ "${CI:-}" = true ] || { echo "only for CI" >&2; exit 1; }
sleep "$1"
# By the name of the program, as a command line can name it too (cargo's, a debugger's).
pid=$(pgrep '^rosier-[0-9a-f]' | head -1)
[ -n "${pid}" ] || exit 0
echo "The tests still run after $1 s. The threads of process ${pid}:"
command -v gdb > /dev/null || sudo apt-get install -y -q gdb > /dev/null
sudo timeout 120 gdb -p "${pid}" -batch -ex 'set pagination off' -ex 'thread apply all backtrace 40'
kill -ABRT "${pid}"
