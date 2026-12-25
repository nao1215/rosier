#!/usr/bin/env bash
# Prints the specs that one of a display's jobs runs, on one line:
#   pick-specs.sh <display> <job, from 1> <jobs>
# The specs go out longest first, each to the job with the least to do so
# far, by the seconds in tests/screens/times.txt. A spec not listed there
# counts as 20 seconds.
set -euo pipefail
display=$1 job=$2 jobs=$3
dir=tests/screens
# Only X11 has rosier's own title bar with its buttons (macOS keeps its
# traffic lights), and only macOS keeps an app without a window running. A
# light copy goes where its spec goes.
skip=(! -name titlebar.kago.yaml ! -name quit.kago.yaml)
if [ "${display}" = x11 ]; then skip=(! -name quit.kago.yaml); fi
if [ "${display}" = macos ]; then skip=(! -name titlebar.kago.yaml); fi
find "${dir}" -maxdepth 1 -name '*.kago.yaml' ! -name '*.light.kago.yaml' "${skip[@]}" |
  awk -v display="${display}" '
    FNR == NR {
      if ($1 == "spec") { for (i = 2; i <= NF; i++) if ($i == display) column = i }
      else if (column) seconds[$1] = $column
      next
    }
    {
      name = $0; sub(/.*\//, "", name); sub(/\.kago\.yaml$/, "", name)
      print (name in seconds ? seconds[name] : 20), $0
    }' "${dir}/times.txt" - |
  LC_ALL=C sort -k1,1nr -k2,2 |
  awk -v job="${job}" -v jobs="${jobs}" '
    {
      least = 1
      for (j = 2; j <= jobs; j++) if (load[j] < load[least]) least = j
      load[least] += $1
      if (least == job) printf "%s%s", (n++ ? " " : ""), $2
    }
    END { print "" }'
