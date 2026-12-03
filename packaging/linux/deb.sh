#!/bin/sh
# Builds dist/rosier-<tag>-<target>.deb from a built Linux binary.
#
#   packaging/linux/deb.sh <tag> <target> [binary]
#
# Installs /usr/bin/rosier with its menu entry, icons and licenses. libmpv
# comes from the distribution (libmpv2, or libmpv1 on older releases); the
# other libraries are found by dpkg-shlibdeps. Needs dpkg-dev.
set -eu
cd "$(dirname "$0")/../.."
tag=$1
target=$2
bin=${3:-target/release/rosier}
version=${tag#v}
case "$target" in
  x86_64-*) arch=amd64 ;;
  aarch64-*) arch=arm64 ;;
  *) echo "unknown target $target" >&2; exit 1 ;;
esac

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
install -Dm0755 "$bin" "$root/usr/bin/rosier"
packaging/linux/desktop-files.sh "$root" "$bin"
doc="$root/usr/share/doc/rosier"
install -Dm0644 LICENSE "$doc/copyright"
install -Dm0644 THIRD_PARTY_LICENSES.html "$doc/THIRD_PARTY_LICENSES.html"
cp -R third_party "$doc/third_party"
gzip -9n -c CHANGELOG.md > "$doc/changelog.gz"

# Libraries the binary links (dpkg-shlibdeps reads them from the ELF).
mkdir -p "$root/debian"
printf 'Source: rosier\n' > "$root/debian/control"
deps=$(cd "$root" && dpkg-shlibdeps -O -e usr/bin/rosier 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
rm -rf "$root/debian"

size=$(du -sk --exclude=DEBIAN "$root" | cut -f1)
mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: rosier
Version: ${version}
Architecture: ${arch}
Maintainer: Naohiro CHIKAMATSU <https://github.com/nao1215/rosier>
Installed-Size: ${size}
Depends: ${deps:+${deps}, }libmpv2 | libmpv1
Recommends: mesa-vulkan-drivers
Section: graphics
Priority: optional
Homepage: https://github.com/nao1215/rosier
Description: fast viewer for huge folders of pictures and videos
 Rosier shows tens of thousands of pictures and videos at once, plays up to
 four at a time, and reads comic archives. It never moves, renames or
 uploads a file.
CONTROL

mkdir -p dist
out="dist/rosier-${tag}-${target}.deb"
dpkg-deb --root-owner-group -Zxz --build "$root" "$out" > /dev/null
echo "$out"
