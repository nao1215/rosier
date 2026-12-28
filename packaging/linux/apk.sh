#!/bin/sh
# Builds dist/rosier-<tag>-<arch>-alpine-linux-musl.apk on Alpine Linux from
# a rosier built there (musl, linked dynamically). Runs inside Alpine.
#
#   packaging/linux/apk.sh <tag> <arch> [binary]
#
# The libraries the binary links become so: dependencies; libmpv (mpv-libs)
# is added, since rosier loads it at run time to play video. Needs
# apk-tools 3 and binutils. The package is not signed: build-artifacts.yml does
# that apart from the build (packaging/linux/rosier-apk.rsa.pub verifies it).
set -eu
cd "$(dirname "$0")/../.."
tag=$1
arch=$2
bin=${3:-target/release/rosier}

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
packaging/linux/stage.sh "$root" "$bin"
doc="$root/usr/share/doc/rosier"
install -Dm0644 CHANGELOG.md "$doc/CHANGELOG.md"

deps=$(readelf -d "$bin" | sed -n 's/.*NEEDED.*\[\(.*\)\]/so:\1/p' | tr '\n' ' ')
mkdir -p dist
out="dist/rosier-${tag}-${arch}-alpine-linux-musl.apk"
# apk-tools 3 (Alpine 3.24 and later) writes the package itself.
apk mkpkg --files "$root" --output "$out" \
  --info "name:rosier" --info "version:${tag#v}-r0" --info "arch:${arch}" \
  --info "description:Fast viewer for huge folders of pictures and videos" \
  --info "url:https://github.com/nao1215/rosier" --info "license:MIT" \
  --info "depends:${deps}mpv-libs"
echo "$out"
