#!/usr/bin/env bash
set -euo pipefail
activity=io.github.nao1215.rosier/dev.gpui.mobile.GpuiInputActivity
driver=dev.rosier.screens
if [[ $1 = boot ]]; then
    adb wait-for-device
    until [[ $(adb shell getprop sys.boot_completed) = 1 ]]; do sleep 1; done
fi
# Never install, type or change settings on an unrelated device.
[[ $(adb shell getprop ro.boot.qemu.avd_name) = "$ROSIER_AVD" ]] || exit 1
case "$1" in
    boot)
        adb shell settings put global window_animation_scale 0
        adb shell settings put global transition_animation_scale 0
        adb shell settings put global animator_duration_scale 0
        adb shell wm user-rotation lock 0
        adb shell input keyevent KEYCODE_WAKEUP
        adb shell wm dismiss-keyguard
        adb install "$CARGO_TARGET_DIR/android/outputs/apk/debug/app-debug.apk"
        adb install "$CARGO_TARGET_DIR/android-driver/outputs/apk/debug/driver-debug.apk"
        until adb shell ime list -a -s | grep -Fxq "$driver/.Keyboard"; do sleep 1; done
        adb shell ime enable "$driver/.Keyboard"
        adb shell ime set "$driver/.Keyboard"
        adb shell am start -W -n "$activity"
        ;;
    first|compose|commit)
        adb shell am broadcast -a dev.rosier.EDIT -p "$driver" --es step "$1" | grep 'result=1$'
        ;;
    open|close|pinch|scrolled)
        adb shell am instrument -w -e step "$1" "$driver/.Gestures" | tee result
        grep -q '^INSTRUMENTATION_CODE: 1$' result
        ;;
    rotate) adb shell wm user-rotation lock 1 ;;
    portrait) adb shell wm user-rotation lock 0 ;;
    home|back)
        adb shell dumpsys window | grep 'mCurrentFocus=.*io.github.nao1215.rosier/' >/dev/null
        adb shell input keyevent "${1^^}"
        until adb shell dumpsys window | grep 'mCurrentFocus=.*launcher' >/dev/null; do sleep .2; done
        if [[ $1 = home ]]; then adb shell am start -W -n "$activity"; fi
        ;;
    *) exit 2 ;;
esac
