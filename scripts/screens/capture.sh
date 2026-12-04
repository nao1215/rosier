#!/usr/bin/env bash
# End-to-end screenshot tests: plays each flow in scripts/screens/flows with
# real input (xdotool) against a release build of rosier (--features
# devtools) and saves the screenshots the flow asks for.
#
#   scripts/screens/capture.sh <rosier binary> <out dir> [flow name...]
#
# rosier runs on a headless labwc (pixman renderer) through XWayland and draws
# with Mesa's lavapipe, so no GPU is needed and CI runs it the same way. Each
# flow starts from a fresh database over tests/screens/library, indexed before
# rosier starts. Needs labwc, Xwayland, grim, wlr-randr, xdotool and
# mesa-vulkan-drivers, and python3-xlib for x11-csd.py.
#
# A flow is one step per line ('#' starts a comment):
#   session <line>      a line of the session file rosier starts from
#   onboarding          start with no folders (the first screen)
#   key <keys>          xdotool key names, e.g. Right, Return, ctrl+b, question
#   click <x> <y>       a left click at window pixels (x, y)
#   move <x> <y>        the pointer moves there
#   wheel <x> <y> <n>   n wheel notches there (negative: up); ctrlwheel holds Ctrl
#   wait <ms>           a pause
#   idle                until rosier has indexed, made its thumbnails and pictures
#   shot <name>         saves <out dir>/<flow>-<name>.png
# @LIB@ in a session line is the sample library.
set -euo pipefail

bin=$(realpath "$1")
out=$(realpath -m "$2")
shift 2
root=$(cd "$(dirname "$0")/../.." && pwd)
# ROSIER_SCREENS_LIB and ROSIER_SCREENS_FLOWS point at another library and
# flows (the README pictures are taken this way, from real photos).
lib="${ROSIER_SCREENS_LIB:-$root/tests/screens/library}"
flowdir="${ROSIER_SCREENS_FLOWS:-$root/scripts/screens/flows}"
mkdir -p "$out"
work=$(mktemp -d)
# Only the processes started so far: "kill 0" would stop this script's
# whole process group, the caller included, and hide why it stopped.
trap 'kill ${pid:+"$pid"} ${csd_pid:+"$csd_pid"} ${labwc_pid:+"$labwc_pid"} 2>/dev/null || true; rm -rf "$work"' EXIT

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
# rosier draws its own title bar, as on a desktop with a compositor.
DISPLAY="$display" python3 "$(dirname "$0")/x11-csd.py" > "$work/csd.log" 2>&1 &
csd_pid=$!
for _ in $(seq 1 50); do grep -q ready "$work/csd.log" && break; sleep 0.1; done
grep -q ready "$work/csd.log" || { cat "$work/csd.log"; echo "x11-csd.py did not start" >&2; exit 1; }
lvp=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -n 1)
x() { DISPLAY="$display" xdotool "$@"; }

wait_idle() {
  # Settled once the status file has said idle for half a second.
  local calm=0
  for _ in $(seq 1 600); do
    if [ "$(cat "$busy" 2>/dev/null)" = idle ]; then calm=$((calm + 1)); else calm=0; fi
    [ "$calm" -ge 5 ] && return 0
    sleep 0.1
  done
  echo "$flow: rosier still $(cat "$busy") after 60 s" >&2
  return 1
}

flows=("$@")
[ ${#flows[@]} -gt 0 ] || flows=($(cd "$flowdir" && ls *.flow | sed 's/\.flow$//'))
for flow in "${flows[@]}"; do
  file="$flowdir/$flow.flow"
  home="$work/$flow"
  mkdir -p "$home/data" "$home/cache"
  busy="$home/busy"
  grep -E '^session ' "$file" | sed -e 's/^session //' -e "s|@LIB@|$lib|g" > "$home/data/session" || true
  if ! grep -qx onboarding "$file"; then
    ROSIER_DB="$home/data/rosier.db" "$bin" index "$lib" > /dev/null
  fi
  env -u WAYLAND_DISPLAY DISPLAY="$display" VK_ICD_FILENAMES="$lvp" \
    LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en \
    HOME="$home" XDG_DATA_HOME="$home/share" XDG_CONFIG_HOME="$home/config" \
    XDG_CACHE_HOME="$home/cache" ROSIER_DB="$home/data/rosier.db" ROSIER_BUSY_FILE="$busy" \
    ROSIER_SERIAL_THUMBS=1 ROSIER_NO_BACKDROP=1 \
    "$bin" > "$home/rosier.log" 2>&1 &
  pid=$!
  # The window takes input once it has been clicked; the title bar is safe.
  for _ in $(seq 1 100); do [ -s "$busy" ] && break; sleep 0.1; done
  sleep 1
  x mousemove 900 12 click 1
  # A move after the click, so rosier knows where the pointer is now.
  sleep 0.3
  x mousemove 905 14
  sleep 0.2
  x mousemove 900 12
  sleep 0.3
  while read -r step a b c; do
    case "$step" in
      ''|'#'*|session|onboarding) ;;
      key) x key --delay 80 $a $b $c; sleep 0.3 ;;
      click) x mousemove "$a" "$b" click 1; sleep 0.4 ;;
      move) x mousemove "$a" "$b"; sleep 0.3 ;;
      wheel|ctrlwheel)
        button=5; n=$c; [ "$n" -lt 0 ] && { button=4; n=$((-n)); }
        x mousemove "$a" "$b"
        [ "$step" = ctrlwheel ] && x keydown ctrl
        for _ in $(seq 1 "$n"); do x click "$button"; sleep 0.08; done
        [ "$step" = ctrlwheel ] && x keyup ctrl
        sleep 0.3 ;;
      wait) sleep "$(awk "BEGIN{print $a/1000}")" ;;
      idle) wait_idle ;;
      shot) sleep 0.3; WAYLAND_DISPLAY=wayland-0 grim "$out/$flow-$a.png"; echo "$flow-$a" ;;
      *) echo "$file: unknown step $step" >&2; exit 1 ;;
    esac
  done < "$file"
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
done
