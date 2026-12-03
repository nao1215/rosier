#!/bin/sh
# Builds dist/rosier-<tag>-<arch>-alpine-linux-musl.apk on Alpine Linux from
# a rosier built there (musl, linked dynamically). Runs inside Alpine.
#
#   packaging/linux/apk.sh <tag> <arch> [binary]
#
# The libraries the binary links become so: dependencies; libmpv (mpv-libs)
# is added, since rosier loads it at run time to play video. Needs
# apk-tools 3 and binutils. With APK_SIGNING_KEY_FILE set, the package is
# signed with that RSA key (packaging/linux/rosier-apk.rsa.pub verifies it).
set -eu
cd "$(dirname "$0")/../.."
tag=$1
arch=$2
bin=${3:-target/release/rosier}

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
install -Dm0755 "$bin" "$root/usr/bin/rosier"
packaging/linux/desktop-files.sh "$root" "$bin"
doc="$root/usr/share/doc/rosier"
install -Dm0644 LICENSE "$doc/LICENSE"
install -Dm0644 CHANGELOG.md "$doc/CHANGELOG.md"
install -Dm0644 THIRD_PARTY_LICENSES.html "$doc/THIRD_PARTY_LICENSES.html"
cp -R third_party "$doc/third_party"

deps=$(readelf -d "$bin" | sed -n 's/.*NEEDED.*\[\(.*\)\]/so:\1/p' | tr '\n' ' ')
mkdir -p dist
out="dist/rosier-${tag}-${arch}-alpine-linux-musl.apk"
# apk-tools 3 (Alpine 3.24 and later) writes the package itself.
apk mkpkg ${APK_SIGNING_KEY_FILE:+--sign-key "$APK_SIGNING_KEY_FILE"} --files "$root" --output "$out" \
  --info "name:rosier" --info "version:${tag#v}-r0" --info "arch:${arch}" \
  --info "description:Fast viewer for huge folders of pictures and videos" \
  --info "url:https://github.com/nao1215/rosier" --info "license:MIT" \
  --info "depends:${deps}mpv-libs"
echo "$out"
