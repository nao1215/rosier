#!/usr/bin/env bash
# Called after a kago run that failed. When every scenario that went wrong
# stopped on a runner fault, runs the specs of those scenarios once more:
#
#   KGO4005  the window never took app.size (seen on the X11 runners)
#   KGO4002  with Windows' "assumed buffer larger than it is" error
#
# Any other error, and any shot that differs, fails the run as it is.
# The first run stays in the workflow step itself. Started from this
# script, kago missed changes on the macOS runners three runs in a row.
#
#   kago-retry.sh <artifacts dir> <exit status> <kago command and flags> -- <specs or dirs>
set -uo pipefail

dir=$1
status=$2
shift 2
cmd=()
while [ "$#" -gt 0 ] && [ "$1" != -- ]; do
  cmd+=("$1")
  shift
done

if [ "${status}" -eq 0 ] || [ ! -f "${dir}/report.json" ]; then
  exit "${status}"
fi

# The specs to run again, or nothing when a scenario went wrong otherwise.
again=$(jq -r '
  def fault: .execution_error == true and (.error | type == "string") and
    ((.error | startswith("KGO4005:")) or
     ((.error | startswith("KGO4002:")) and
      (.error | contains("Windows system assumed buffer larger than it is"))));
  map(select(.error != null)) as $bad
  | if ($bad | length) > 0 and ($bad | all(fault))
    then $bad | map(.spec) | unique | .[] else empty end
' "${dir}/report.json") || exit "${status}"
if [ -z "${again}" ]; then
  exit "${status}"
fi

specs=()
while IFS= read -r spec; do
  specs+=("${spec}")
done <<< "${again}"
echo "::warning::runner fault (KGO4005, or KGO4002 from Windows); running once more: ${specs[*]}"
kago "${cmd[@]}" --artifacts-dir "${dir}/retry" "${specs[@]}"
