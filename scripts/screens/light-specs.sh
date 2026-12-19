#!/usr/bin/env bash
# Writes the light-scheme copy of each spec given (tests/screens/<spec>.kago.yaml)
# that tests/screens/light.txt names, and prints the copies' paths on one line.
# A copy keeps the spec's app and settling, sets ROSIER_APPEARANCE=light, and
# keeps only the scenarios light.txt lists, each renamed <scenario>-light so
# its images do not overwrite the dark ones.
set -euo pipefail
dir=tests/screens
out=()
for spec in "$@"; do
  name=$(basename "${spec}" .kago.yaml)
  scenarios=$(awk -v n="${name}" '$0 !~ /^#/ && $1 == n { for (i = 2; i <= NF; i++) print $i }' "${dir}/light.txt")
  [ -n "${scenarios}" ] || continue
  copy="${dir}/${name}.light.kago.yaml"
  awk -v keep="$(echo "${scenarios}" | tr '\n' ' ')" '
    BEGIN { n = split(keep, k, " "); for (i = 1; i <= n; i++) wanted[k[i]] = 1 }
    /^suite:/ { section = "suite" }
    /^app:/ { section = "app" }
    /^settling:/ { section = "settling" }
    /^scenarios:/ { section = "scenarios"; print; next }
    section == "suite" && /^  name: / { print $0 "-light"; next }
    section == "app" && /^  env:$/ { print; print "    ROSIER_APPEARANCE: light"; next }
    section == "scenarios" && /^  - name: / {
      s = $0; sub(/^  - name: /, "", s); gsub(/["\047]/, "", s)
      on = (s in wanted)
      if (on) { found[s] = 1; print "  - name: " s "-light"; next }
    }
    section != "scenarios" || on { print }
    END {
      for (s in wanted) if (!(s in found)) {
        print FILENAME ": light.txt names a scenario it does not have: " s > "/dev/stderr"; bad = 1
      }
      exit bad
    }
  ' "${spec}" > "${copy}"
  out+=("${copy}")
done
echo "${out[*]:-}"
