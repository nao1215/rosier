#!/usr/bin/env bash
# Runs all the tests, those of the program itself in one process for each
# core, one test at a time in each:
#   test-apart.sh <options of cargo test>...
# Fails when a test does, or when the processes together ran fewer tests than
# there are.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "${work}"' EXIT
jobs=$(nproc)

# The architecture and command line tests take a second.
cargo test "$@" --test '*'

cargo test "$@" --bin rosier -- --list --format terse | sed -n 's/: test$//p' > "${work}/all"
total=$(wc -l < "${work}/all")
[ "${total}" -gt 0 ] || { echo "no tests found"; exit 1; }

pids=()
for ((k = 0; k < jobs; k++)); do
  # Every so many, so that the slow tests of one module are spread out.
  awk -v jobs="${jobs}" -v k="${k}" 'NR % jobs == k' "${work}/all" > "${work}/names-${k}"
  xargs -a "${work}/names-${k}" cargo test "$@" --bin rosier -- --exact --test-threads 1 > "${work}/log-${k}" 2>&1 &
  pids+=($!)
done
failed=0
for ((k = 0; k < jobs; k++)); do
  wait "${pids[k]}" || { failed=1; cat "${work}/log-${k}"; }
  grep '^test result' "${work}/log-${k}" || true
done
ran=$(sed -n 's/^test result: .* \([0-9]*\) passed; \([0-9]*\) failed; \([0-9]*\) ignored.*/\1 \2 \3/p' "${work}"/log-* |
  awk '{ n += $1 + $2 + $3 } END { print n + 0 }')
echo "${ran} of ${total} tests in ${jobs} processes"
[ "${failed}" = 0 ] && [ "${ran}" = "${total}" ]
