#!/usr/bin/env bash
# kago owns this workdir and removes it, including the AVD, on every exit.
set -euo pipefail
export ANDROID_AVD_HOME="$PWD/avd" ANDROID_USER_HOME="$HOME/.android"
mkdir -p "$ANDROID_AVD_HOME" "$ANDROID_USER_HOME"
image='system-images;android-36;google_apis;x86_64'
avdmanager create avd -n "$ROSIER_AVD" -k "$image" -d pixel_2 <<< no >/dev/null
conf="$ANDROID_AVD_HOME/$ROSIER_AVD.avd/config.ini"
sed -i -E '/^(hw.lcd.(density|width|height)|skin.(dynamic|name|path)|showDeviceFrame) *=/d' "$conf"
cat >> "$conf" <<CFG
hw.lcd.density=240
hw.lcd.width=540
hw.lcd.height=900
skin.name=540x900
skin.path=540x900
showDeviceFrame=no
CFG
# On a nested KVM, as on GitHub's runners, the emulator would otherwise cover
# the app with a dialog about it.
emulator -avd "$ROSIER_AVD" -port "${ANDROID_SERIAL#emulator-}" -accel on \
    -fixed-scale -skin 540x900 -no-snapshot -no-audio -no-boot-anim \
    -gpu swiftshader -cores 2 -memory 3072 -no-metrics -no-nested-warnings >emu.log 2>&1 &
pid=$!
while kill -0 "$pid" 2>/dev/null; do
    if [[ -f quit ]]; then
        kill -TERM "$pid"
        break
    fi
    sleep .25
done
status=0
wait "$pid" || status=$?
# kago removes this workdir; the emulator's output is kept where CI collects it.
if [[ -n ${ROSIER_DEVICE_LOG:-} ]]; then
    cp emu.log "$ROSIER_DEVICE_LOG/" || true
fi
# kago shows the end of this output when the window never comes.
if [[ $status != 0 && ! -f quit ]]; then
    tail -n 40 emu.log >&2
fi
exit "$status"
