#!/usr/bin/env bash
# Takes the screenshots in scripts/screens/scenes.txt with a release build of
# rosier (built with --features devtools) on a headless Wayland compositor:
# labwc with the pixman renderer, rosier on its XWayland, drawn by Mesa's
# lavapipe (software Vulkan), so it needs no GPU and runs the same on CI.
#
#   scripts/screens/capture.sh <rosier binary> <out dir>
#
# Needs labwc, Xwayland, grim, wlr-randr, xdotool and mesa-vulkan-drivers. Every scene
# starts from a fresh database and thumbnail cache over tests/screens/library.
set -euo pipefail

bin=$(realpath "$1")
out=$(realpath -m "$2")
root=$(cd "$(dirname "$0")/../.." && pwd)
lib="$root/tests/screens/library"
mkdir -p "$out"
work=$(mktemp -d)
trap 'kill "${labwc_pid:-0}" 2>/dev/null || true; rm -rf "$work"' EXIT

export XDG_RUNTIME_DIR="$work/run"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 WAYLAND_DISPLAY= DISPLAY= \
  labwc -d > "$work/labwc.log" 2>&1 &
labwc_pid=$!
display=''
for _ in $(seq 1 100); do
  display=$(grep -o 'xwayland is running on display :[0-9]*' "$work/labwc.log" | grep -o ':[0-9]*$' || true)
  [ -n "$display" ] && break
  sleep 0.2
done
[ -n "$display" ] || { cat "$work/labwc.log"; echo "XWayland did not start" >&2; exit 1; }
WAYLAND_DISPLAY=wayland-0 wlr-randr --output HEADLESS-1 --custom-mode 1280x800

lvp=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -n 1)
# scenes.txt, tab-separated: name, seconds to wait, the session file's lines
# joined with | (- for none; @LIB@ is the sample library), overlay (or -).
while IFS=$'\t' read -r name wait session overlay; do
  case "$name" in ''|'#'*) continue ;; esac
  home="$work/$name"
  mkdir -p "$home/data" "$home/cache"
  if [ "$session" != "-" ]; then
    printf '%s\n' "$session" | tr '|' '\n' | sed "s|@LIB@|$lib|g" > "$home/data/session"
  fi
  # Indexed first, so the session's panes find their files at once.
  if [ "$name" != onboarding ]; then
    ROSIER_DB="$home/data/rosier.db" "$bin" index "$lib" > /dev/null
  fi
  env -u WAYLAND_DISPLAY DISPLAY="$display" VK_ICD_FILENAMES="$lvp" \
    LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en \
    HOME="$home" XDG_DATA_HOME="$home/share" XDG_CONFIG_HOME="$home/config" \
    XDG_CACHE_HOME="$home/cache" ROSIER_DB="$home/data/rosier.db" \
    ROSIER_OVERLAY="${overlay#-}" \
    "$bin" > "$home/rosier.log" 2>&1 &
  pid=$!
  # The pointer rests on the title bar, away from tiles and panes.
  sleep 1
  DISPLAY="$display" xdotool mousemove 900 12
  sleep "$wait"
  WAYLAND_DISPLAY=wayland-0 grim "$out/$name.png"
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "$name"
done < "$root/scripts/screens/scenes.txt"
