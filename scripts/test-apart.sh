#!/usr/bin/env bash
# Runs all the tests, those of the program and of the shared crate in one process for each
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
# The server is a program of its own, left out of the default members and of --lib below. Its
# tests run it as a child, which writes its counts too. It has none of rosier's features.
cargo test --release --locked -p rosier-server -p rosier-server-handlers

# apart <name> <options that pick the tests>...
apart() {
  local name=$1 of=("${@:2}") total ran failed=0 pids=() k
  cargo test "${build[@]}" "${of[@]}" -- --list --format terse | sed -n 's/: test$//p' > "${work}/all"
  total=$(wc -l < "${work}/all")
  [ "${total}" -gt 0 ] || { echo "no tests found in ${name}"; exit 1; }
  rm -f "${work}"/log-*
  for ((k = 0; k < jobs; k++)); do
    # Every so many, so that the slow tests of one module are spread out.
    awk -v jobs="${jobs}" -v k="${k}" 'NR % jobs == k' "${work}/all" > "${work}/names-${k}"
    xargs -a "${work}/names-${k}" cargo test "${build[@]}" "${of[@]}" -- --exact --test-threads 1 \
      > "${work}/log-${k}" 2>&1 &
    pids+=($!)
  done
  for ((k = 0; k < jobs; k++)); do
    wait "${pids[k]}" || { failed=1; cat "${work}/log-${k}"; }
    grep '^test result' "${work}/log-${k}" || true
  done
  ran=$(sed -n 's/^test result: .* \([0-9]*\) passed; \([0-9]*\) failed; \([0-9]*\) ignored.*/\1 \2 \3/p' "${work}"/log-* |
    awk '{ n += $1 + $2 + $3 } END { print n + 0 }')
  echo "${name}: ${ran} of ${total} tests in ${jobs} processes"
  [ "${failed}" = 0 ] && [ "${ran}" = "${total}" ]
}

build=("$@")
apart rosier --bin rosier
# rosier has no library. With it in the build the features are those already built.
apart rosier-media --workspace --lib
