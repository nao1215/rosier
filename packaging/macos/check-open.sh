#!/usr/bin/env bash
# Opens pictures in the app as the Finder's "Open With" does, first with the app
# closed and then with it running, and checks that it shows them. It needs a
# desktop, as the macOS runners have.
#
#   packaging/macos/check-open.sh target/release/Rosier.app
set -euo pipefail

app=$1
work=$(mktemp -d)
work=$(cd "${work}" && pwd -P)
db=${work}/data/rosier.db
mkdir -p "${work}/Pictures" "${work}/data"
for name in "first one" second; do
  cp tests/fixtures/still.png "${work}/Pictures/${name}.png"
done
# In the library, so that the session names the picture on screen.
ROSIER_DB=${db} "${app}/Contents/MacOS/rosier" add "${work}/Pictures"

# Waits until the session says that <file> is on screen.
shows() {
  for _ in $(seq 1 60); do
    if grep -qxF "file $1" "${work}/data/session" 2>/dev/null; then
      echo "shows $1"
      return
    fi
    sleep 0.5
  done
  echo "::error::the app did not open $1"
  cat "${work}/data/session" || true
  exit 1
}

trap 'pkill -f "${app}/Contents/MacOS/rosier" || true' EXIT
open --env "ROSIER_DB=${db}" -a "${PWD}/${app}" "${work}/Pictures/first one.png"
shows "${work}/Pictures/first one.png"
open -a "${PWD}/${app}" "${work}/Pictures/second.png"
shows "${work}/Pictures/second.png"
