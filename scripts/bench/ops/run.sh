#!/usr/bin/env bash
# Usage: run.sh <devtools binary> <output directory> [--base <binary>] [options]
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d)
trap 'kill ${runner_pid:+"$runner_pid"} ${csd_pid:+"$csd_pid"} ${labwc_pid:+"$labwc_pid"} 2>/dev/null || true; rm -rf "$work"' EXIT
source "$root/scripts/screens/headless.sh"
export DISPLAY="$display" VK_ICD_FILENAMES="$lvp"
# Keep the Wayland display only for optional screenshots, not rosier.
export ROSIER_OPBENCH_WAYLAND=wayland-0
unset WAYLAND_DISPLAY
python3 "$root/scripts/bench/ops/run.py" "$@" &
runner_pid=$!
wait "$runner_pid"
