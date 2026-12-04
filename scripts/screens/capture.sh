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
# mesa-vulkan-drivers, python3-xlib for x11-csd.py, and Pillow with WebP support
# for recordings.
#
# A flow is one step per line ('#' starts a comment):
#   session <line>      a line of the session file rosier starts from
#   onboarding          start with no folders (the first screen)
#   key <keys>          xdotool key names, e.g. Right, Return, ctrl+b, question
#   click <x> <y>       a left click at window pixels (x, y)
#   move <x> <y>        the pointer moves there
#   drag <x> <y> <x2> <y2>  the left button pressed at (x, y), moved to (x2, y2), let go
#   wheel <x> <y> <n>   n wheel notches there (negative: up); ctrlwheel holds Ctrl
#   wait <ms>           a pause
#   idle                until rosier has indexed, made its thumbnails and pictures
#   shot <name>         saves <out dir>/<flow>-<name>.png
#   record <name> [w]   starts recording the screen (the steps after it go on)
#   stop                ends it: <out dir>/<flow>-<name>.webp, w pixels wide
#                       (default 960), playing at the speed it was recorded;
#                       ROSIER_SCREENS_FRAMES=1 also keeps its full-size frames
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

# Records the screen until $rec/on is gone, each frame with the time it was
# taken, so the animation plays back at the speed things happened.
record_loop() {
  local n=0
  while [ -e "$rec/on" ]; do
    WAYLAND_DISPLAY=wayland-0 grim -t ppm "$rec/$(printf %06d "$n").ppm"
    date +%s.%N >> "$rec/times"
    n=$((n + 1))
  done
}

# Turns $rec's frames into $1, $2 pixels wide, each shown until the next.
# With ROSIER_SCREENS_FRAMES=1 the frames are also kept at full size in
# $1 without .webp plus .frames/ (NNNNNN.png and durations, in ms), for
# scripts/screens/readme/cut.py to cut, crop and caption.
encode_recording() {
  local keep=''
  [ -n "${ROSIER_SCREENS_FRAMES:-}" ] && keep="${1%.webp}.frames"
  python3 - "$rec" "$1" "$2" "$keep" <<'PY'
import os, shutil, sys
from PIL import Image, ImageChops
rec, out, width, keep = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
if keep:
    shutil.rmtree(keep, ignore_errors=True)
    os.makedirs(keep)
times = [float(t) for t in open(f"{rec}/times")]
names = sorted(f for f in os.listdir(rec) if f.endswith(".ppm"))[: len(times)]
times.append(times[-1] + 1.0)  # the last frame stays a second
# Each kept frame is shown until the next one; frames closer than 40 ms
# (past 25 a second) or identical to the one before add their time to it.
frames, durations, last = [], [], None
for i, name in enumerate(names):
    shown = (times[i + 1] - times[i]) * 1000
    full = Image.open(f"{rec}/{name}").convert("RGB")
    if last is not None and (durations[-1] < 40 or ImageChops.difference(last, full).getbbox() is None):
        durations[-1] += shown
        continue
    last = full
    if keep:
        full.save(f"{keep}/{len(frames):06d}.png", compress_level=1)
    frames.append(full.resize((width, round(full.height * width / full.width)), Image.LANCZOS))
    durations.append(shown)
if keep:
    with open(f"{keep}/durations", "w") as f:
        f.write("".join(f"{round(d)}\n" for d in durations))
frames[0].save(out, save_all=True, append_images=frames[1:], duration=[round(d) for d in durations],
               loop=0, quality=70, method=6)
print(f"{len(frames)} frames, {sum(durations) / 1000:.2f} s")
PY
}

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
      drag)
        read -r x2 y2 <<< "$c"
        x mousemove "$a" "$b" mousedown 1; sleep 0.2
        for t in 1 2 3 4 5; do
          x mousemove $((a + (x2 - a) * t / 5)) $((b + (y2 - b) * t / 5)); sleep 0.08
        done
        x mouseup 1; sleep 0.4 ;;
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
      record)
        rec="$work/rec-$flow-$a"; rec_name=$a; rec_width=${b:-960}
        mkdir -p "$rec"; touch "$rec/on"
        record_loop & rec_pid=$! ;;
      stop)
        rm -f "$rec/on"; wait "$rec_pid"
        encode_recording "$out/$flow-$rec_name.webp" "$rec_width"
        echo "$flow-$rec_name.webp: $(wc -l < "$rec/times") frames"; rm -rf "$rec" ;;
      *) echo "$file: unknown step $step" >&2; exit 1 ;;
    esac
  done < "$file"
  # Ask rosier to quit on its own (a coverage build then writes its counts),
  # and stop it if it has not within 10 s.
  touch "$busy.quit"
  for _ in $(seq 1 100); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
  if kill "$pid" 2>/dev/null; then echo "$flow: rosier did not quit within 10 s; stopped it" >&2; fi
  wait "$pid" 2>/dev/null || true
done
