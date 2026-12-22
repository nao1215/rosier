#!/usr/bin/env bash
# Names the light-scheme images (tests/screens/light.txt) a system lacks
# while it has the scenario's dark ones. A pull request compares the light
# scheme on X11 only, so a missing Windows image showed first on main.
set -euo pipefail
images=tests/screens/__screens__
missing=0
for system in "${images}"/*/; do
  while read -r scenario; do
    if [ -d "${system}${scenario}" ] && [ ! -d "${system}${scenario}-light" ]; then
      echo "::error::${system}${scenario}-light is missing. Approve the spec's images on every system (see screens.yml)."
      missing=1
    fi
  done < <(awk '$0 !~ /^#/ { for (i = 2; i <= NF; i++) print $i }' tests/screens/light.txt)
done
exit "${missing}"
