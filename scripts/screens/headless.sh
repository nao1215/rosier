#!/usr/bin/env bash
# Shared headless 1280x800 labwc/XWayland + CSD + lavapipe setup.
# Caller sets $work and owns cleanup of $labwc_pid and $csd_pid.
# shellcheck disable=SC2034
: "${work:?caller must supply a temporary work directory}"
export XDG_RUNTIME_DIR="$work/run"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
# No bus, or a file dialog of rosier would open on the desktop of whoever runs this.
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/no-bus"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 WAYLAND_DISPLAY='' DISPLAY='' \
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
DISPLAY="$display" python3 "$(dirname "${BASH_SOURCE[0]}")/x11-csd.py" > "$work/csd.log" 2>&1 &
csd_pid=$!
for _ in $(seq 1 50); do grep -q ready "$work/csd.log" && break; sleep 0.1; done
grep -q ready "$work/csd.log" || { cat "$work/csd.log"; echo "x11-csd.py did not start" >&2; exit 1; }
lvps=(/usr/share/vulkan/icd.d/lvp_icd*.json)
lvp=${lvps[0]}
[ -f "$lvp" ] || { echo "Mesa lavapipe ICD not found" >&2; exit 1; }
x() { DISPLAY="$display" xdotool "$@"; }

