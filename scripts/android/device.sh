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
        # Where a tap went missing: the device's log, and the touches the device itself got.
        if [[ -n ${ROSIER_DEVICE_LOG:-} ]]; then
            adb logcat -v threadtime >"$ROSIER_DEVICE_LOG/logcat.txt" 2>&1 </dev/null &
            adb shell getevent -lt >"$ROSIER_DEVICE_LOG/getevent.txt" 2>&1 </dev/null &
        fi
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
        # On a runner the launcher now and then stayed in front of a started rosier: ask again
        # until rosier has the focus.
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            adb shell am start -W -n "$activity"
            for _ in 1 2 3 4 5 6 7 8 9 10; do
                if adb shell dumpsys window | grep 'mCurrentFocus=.*io.github.nao1215.rosier/' >/dev/null; then
                    exit 0
                fi
                sleep .5
            done
        done
        exit 1
        ;;
    first|compose|commit)
        adb shell am broadcast -a dev.rosier.EDIT -p "$driver" --es step "$1" | grep 'result=1$'
        ;;
    open|close|pinch|scrolled)
        adb shell am instrument -w -e step "$1" "$driver/.Gestures" | tee result
        grep -q '^INSTRUMENTATION_CODE: 1$' result
        ;;
    # The grid dragged up by a finger, in the device's pixels (the window's, at 540 x 900).
    swipe) adb shell input swipe 130 695 130 280 300 ;;
    # A finger's tap at x y in the same pixels. The emulator's window now and then passed the
    # press of a click on to Android but not the release, so the tap never ended.
    tap) adb shell input tap "$2" "$3" ;;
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
