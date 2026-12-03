#!/bin/sh
# Builds dist/rosier-<tag>-<target>.AppImage: rosier with libmpv and the
# libraries it needs, runnable on its own (chmod +x, then run). Graphics,
# audio and the C library still come from the system, as in every AppImage.
#
#   packaging/linux/appimage.sh <tag> <target> <linuxdeploy> [binary]
#
# Needs the distribution's libmpv installed (libmpv1 on Ubuntu 22.04) and
# linuxdeploy with its AppImage plugin (the release workflow downloads both).
set -eu
cd "$(dirname "$0")/../.."
tag=$1
target=$2
linuxdeploy=$3
bin=${4:-target/release/rosier}
case "$target" in
  x86_64-*) multiarch=x86_64-linux-gnu ;;
  aarch64-*) multiarch=aarch64-linux-gnu ;;
  *) echo "unknown target $target" >&2; exit 1 ;;
esac
libmpv=$(ls /usr/lib/$multiarch/libmpv.so.2 /usr/lib/$multiarch/libmpv.so.1 2>/dev/null | head -n 1)
[ -n "$libmpv" ] || { echo "libmpv is not installed" >&2; exit 1; }

app=$(mktemp -d)/AppDir
trap 'rm -rf "$(dirname "$app")"' EXIT
install -Dm0755 "$bin" "$app/usr/bin/rosier"
packaging/linux/desktop-files.sh "$app" "$bin" rosier
doc="$app/usr/share/doc/rosier"
install -Dm0644 LICENSE "$doc/LICENSE"
install -Dm0644 THIRD_PARTY_LICENSES.html "$doc/THIRD_PARTY_LICENSES.html"
cp -R third_party "$doc/third_party"

mkdir -p dist
out="$(pwd)/dist/rosier-${tag}-${target}.AppImage"
# libmpv is loaded at run time, so linuxdeploy is told about it; it then
# bundles libmpv's own dependencies (FFmpeg and the rest) as well.
APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="$out" OUTPUT="$out" \
  "$linuxdeploy" --appdir "$app" \
  --executable "$app/usr/bin/rosier" \
  --library "$libmpv" \
  --desktop-file "$app/usr/share/applications/rosier.desktop" \
  --icon-file "$app/usr/share/icons/hicolor/256x256/apps/rosier.png" \
  --output appimage > /dev/null
chmod 0755 "$out"
echo "dist/rosier-${tag}-${target}.AppImage"
