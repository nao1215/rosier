#!/bin/sh
# Packs a built Linux binary into dist/rosier-<tag>-<target>.tar.gz.
#
#   packaging/linux/package.sh <tag> <target> [binary]
#
# The archive holds one directory, rosier-<tag>-<target>/, with the binary and
# the licenses (run packaging/third-party-licenses.sh first). libmpv is not included: rosier loads the distribution's
# libmpv (libmpv2 / mpv-libs) at run time and plays no video without it.
set -eu
cd "$(dirname "$0")/../.."
tag=$1
target=$2
bin=${3:-target/release/rosier}

name="rosier-${tag}-${target}"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name"
cp "$bin" "$stage/$name/rosier"
chmod 0755 "$stage/$name/rosier"
cp LICENSE CHANGELOG.md "$stage/$name/"
[ -f README.md ] && cp README.md "$stage/$name/"
cp -R third_party "$stage/$name/third_party"
cp THIRD_PARTY_LICENSES.html "$stage/$name/"

mkdir -p dist
# Owner and group 0 and sorted entries, so the archive does not carry the
# build machine's user name.
tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner \
  -czf "dist/${name}.tar.gz" "$name"
echo "dist/${name}.tar.gz"
