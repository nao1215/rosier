#!/usr/bin/env bash
# Build before running either client. Only --update writes approved images.
set -euo pipefail
cd "$(dirname "$0")/../.."
fail() { echo "$*" >&2; exit 1; }
usage="Usage: $0 web|android [--update]"
[[ $# = 1 || $# = 2 && $2 = --update ]] || fail "$usage"
target=$1
[[ $target = web || $target = android ]] || fail "$usage"
mode=(run)
if [[ $# = 2 ]]; then mode=(snapshot update); fi
[[ $(kago version) = 'kago v0.18.0' ]] || fail 'Install kago v0.18.0.'
export CARGO_TARGET_DIR
CARGO_TARGET_DIR=$(realpath -m "${CARGO_TARGET_DIR:-target}")
specs=(tests/screens/"$target"/*.kago.yaml)
[[ -f ${specs[0]} ]] || fail "No $target specs"
args=("${mode[@]}" --display x11 --artifacts-dir ".kago/$target" "${specs[@]}")
case "$target" in
    web)
        [[ $("${CHROME:-google-chrome}" --version) =~ ^Google\ Chrome(\ for\ Testing)?\ 158\.0\.8127\.88[[:space:]]*$ ]] ||
            fail 'Set CHROME to Google Chrome 158.0.8127.88.'
        export ROSIER_FONT=${ROSIER_FONT:-/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc}
        echo "b76b0433203017ca80401b2ee0dd69350349871c4b19d504c34dbdd80541690a  $ROSIER_FONT" | sha256sum -c -
        scripts/build-web.sh
        exec node scripts/web/screens.mjs "${args[@]}"
        ;;
    android)
        export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:${EMULATOR_DIR:-$ANDROID_HOME/emulator}:$PATH"
        grep -Fxq 'Pkg.Revision=37.3.10' "$(dirname "$(command -v emulator)")/source.properties" ||
            fail 'Use emulator 37.3.10.'
        grep -Fxq 'Pkg.Revision=7' "$ANDROID_HOME/system-images/android-36/google_apis/x86_64/source.properties" ||
            fail 'Install system-images;android-36;google_apis;x86_64 revision 7.'
        emulator -accel-check
        [[ -r /dev/kvm && -w /dev/kvm ]] || fail 'KVM is required.'
        export ANDROID_SERIAL=emulator-5584 ROSIER_AVD=rosier-$$
        adb start-server
        scripts/build-android.sh --max-workers=3 -Pscreens :driver:assembleDebug
        # With ROSIER_DEVICE_LOG set (CI does), what the runner was busy with goes there too,
        # beside the device's own logs (device.sh) and the emulator's (emulator.sh).
        if [[ -n ${ROSIER_DEVICE_LOG:-} ]]; then
            mkdir -p "$ROSIER_DEVICE_LOG"
            vmstat -t 1 >"$ROSIER_DEVICE_LOG/vmstat.txt" 2>&1 </dev/null &
        fi
        exec kago "${args[@]}" --parallel 1
        ;;
esac
