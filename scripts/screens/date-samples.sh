#!/usr/bin/env bash
# Gives the sample library of tests/screens one fixed time. The samples have no
# Exif date, so sorting by date taken goes by the file time, which a checkout
# sets to the second it wrote each file.
#
# The scenarios share the samples and run two at a time. When a file's time
# changes, rosier takes it for written over and shows it anew, in the scenario
# next to this one too. The CI therefore runs this before the first scenario,
# and it leaves a file alone that has the time already.
set -euo pipefail
cd "$(dirname "$0")/../../tests/screens/library"
ref=$(mktemp)
trap 'rm -f "${ref}"' EXIT
touch -t 202601010000 "${ref}"
for file in * volumes/*; do
  if [ "${file}" -nt "${ref}" ] || [ "${file}" -ot "${ref}" ]; then touch -r "${ref}" "${file}"; fi
done
