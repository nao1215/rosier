#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "$1" >&2
    exit 1
}

: "${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK directory}"
: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to the Android NDK directory}"
[[ -f $ANDROID_HOME/platforms/android-37.0/android.jar ]] || fail "Install SDK Platform 37.0."
[[ -d $ANDROID_HOME/build-tools/37.0.0 ]] || fail "Install SDK Build Tools 37.0.0."
grep -Fxq 'Pkg.Revision = 30.0.16248370' "$ANDROID_NDK_HOME/source.properties" ||
    fail "Set ANDROID_NDK_HOME to NDK 30.0.16248370."
[[ $("${JAVA_HOME:+$JAVA_HOME/bin/}javac" -version) =~ ^javac\ 17(\.|$) ]] || fail "Use JDK 17."
for tool in sha256sum unzip; do
    command -v "$tool" >/dev/null || fail "Install $tool."
done
[[ $(cargo ndk --version) == "cargo-ndk 4.1.2" ]] || fail "Run cargo install cargo-ndk --version 4.1.2 --locked"
installed=$(rustup target list --installed)
for target in aarch64-linux-android x86_64-linux-android; do
    grep -Fxq "$target" <<< "$installed" || fail "Run rustup target add $target"
done

android/gradlew --no-daemon :app:assembleDebug "$@"
apk="${CARGO_TARGET_DIR:-target}/android/outputs/apk/debug/app-debug.apk"
for abi in arm64-v8a x86_64; do
    unzip -tqq "$apk" "lib/$abi/librosier_android.so" || fail "Missing or corrupt $abi library in $apk"
done
echo "Built $apk (arm64-v8a and x86_64)"
