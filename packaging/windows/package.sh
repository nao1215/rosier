#!/usr/bin/env bash
# Packs rosier.exe and libmpv-2.dll into dist/rosier-<tag>-<target>.zip.
#
#   packaging/windows/package.sh <tag> <target> <libmpv-dir> [rosier.exe]
#
# <libmpv-dir> is what fetch-libmpv.sh wrote (libmpv-2.dll and LIBMPV.txt).
# rosier looks for libmpv-2.dll next to its exe first, so the two sit side by
# side in rosier-<tag>-<target>/.
set -euo pipefail
cd "$(dirname "$0")/../.."
tag=$1
target=$2
mpv=$3
exe=${4:-target/release/rosier.exe}

name="rosier-${tag}-${target}"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name"
cp "$exe" "$stage/$name/rosier.exe"
cp "$mpv/libmpv-2.dll" "$mpv/LIBMPV.txt" "$stage/$name/"
cp LICENSE CHANGELOG.md "$stage/$name/"
[ -f README.md ] && cp README.md "$stage/$name/"
cp -R third_party "$stage/$name/third_party"
cp THIRD_PARTY_LICENSES.html "$stage/$name/"

mkdir -p dist
zip="$PWD/dist/${name}.zip"
rm -f "$zip"
# 7z is a native Windows program: hand it a Windows path.
if command -v cygpath >/dev/null; then zip_arg=$(cygpath -w "$zip"); else zip_arg=$zip; fi
(cd "$stage" && 7z a -tzip -mx=9 "$zip_arg" "$name" >/dev/null)
echo "dist/${name}.zip"
