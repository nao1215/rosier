#!/bin/sh
# Builds dist/rosier-<tag>-<target>.rpm from a built Linux binary with
# cargo-generate-rpm (no rpmbuild needed; the file list is in Cargo.toml).
#
#   packaging/linux/rpm.sh <tag> <target> [binary]
#
# The libraries the binary links become requirements; libmpv (mpv-libs on
# Fedora) is recommended, since rosier loads it only to play video.
set -eu
cd "$(dirname "$0")/../.."
tag=$1
target=$2
bin=${3:-target/release/rosier}
case "$target" in
  x86_64-*) arch=x86_64 ;;
  aarch64-*) arch=aarch64 ;;
  *) echo "unknown target $target" >&2; exit 1 ;;
esac

root=target/rpmroot
rm -rf "$root"
install -Dm0755 "$bin" "$root/usr/bin/rosier"
packaging/linux/desktop-files.sh "$root" "$bin"
doc="$root/usr/share/doc/rosier"
install -Dm0644 LICENSE "$doc/LICENSE"
install -Dm0644 CHANGELOG.md "$doc/CHANGELOG.md"
install -Dm0644 THIRD_PARTY_LICENSES.html "$doc/THIRD_PARTY_LICENSES.html"
cp -R third_party "$doc/third_party"

mkdir -p dist
out="dist/rosier-${tag}-${target}.rpm"
cargo generate-rpm --arch "$arch" --set-metadata "version = \"${tag#v}\"" -o "$out" > /dev/null
echo "$out"
