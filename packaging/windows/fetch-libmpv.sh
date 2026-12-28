#!/usr/bin/env bash
# Puts the libmpv-2.dll of one fixed build into <outdir>, with LIBMPV.txt naming
# the build, its SHA-256 and its source.
#
#   GH_TOKEN=... packaging/windows/fetch-libmpv.sh <outdir>
#
# MPV_ARCH picks the build: x86_64 (the default) or aarch64.
#
# The build is from shinchiro/mpv-winbuild-cmake (the "mpv-dev-x86_64" one, not
# x86-64-v3, so it runs on every x86_64 CPU). Its releases are deleted after a
# few weeks, so a copy is kept in the release libmpv-<build> of this repository.
#
# To move to a newer build, make a release libmpv-<build> with the two archives
# (gh release create --latest=false), then change the values below. The FFmpeg
# commit is in the name of the ffmpeg-x86_64 archive beside them, and the
# scripts commit is the last one before that release was published.
# Needs gh, 7z and sha256sum (all present on the GitHub Windows runners).
set -euo pipefail

build=20261210
mpv_commit=afd386480c
ffmpeg_commit=a08586ab6
scripts_commit=75033c1e5b207aee88d0c44a5839331ba64dfb5d

out=$1
upstream=shinchiro/mpv-winbuild-cmake
copies=nao1215/rosier
arch=${MPV_ARCH:-x86_64}
case "$arch" in
  x86_64) want=9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5 ;;
  aarch64) want=2d6c2be4386b90a7f93340df0382272b16769849e1002a055a85dbc7a31786d9 ;;
  *) echo "no libmpv build for $arch" >&2; exit 1 ;;
esac
asset=mpv-dev-$arch-$build-git-$mpv_commit.7z

# Runs a network command up to 5 times, waiting 5, 10, 20 and 40 s between
# tries: GitHub's API and the source hosts time out now and then, and one
# such blip used to fail the whole release.
retry() {
  local n=1 wait=5
  until "$@"; do
    if [ "$n" -ge 5 ]; then
      echo "gave up after $n tries: $*" >&2
      return 1
    fi
    echo "try $n failed, again in ${wait}s: $*" >&2
    sleep "$wait"
    n=$((n + 1))
    wait=$((wait * 2))
  done
}

# 7z is a native Windows program: hand it Windows paths.
winpath() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
retry gh release download "libmpv-$build" --repo "$copies" --pattern "$asset" --dir "$work"
got=$(sha256sum "$work/$asset" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "SHA-256 mismatch for $asset: got $got, expected $want" >&2
  exit 1
fi

# Where the source of this build is: mpv and FFmpeg at the commits it was made
# from, and the build scripts as they were on the release date (they name every
# other library and its version).
sources="https://github.com/mpv-player/mpv/tree/$mpv_commit
https://github.com/FFmpeg/FFmpeg/tree/$ffmpeg_commit
https://github.com/$upstream/tree/$scripts_commit"
# Every source link must open now, or the release stops here.
for url in $sources; do
  code=$(curl -sSL --retry 4 --retry-all-errors --retry-delay 5 -o /dev/null -w '%{http_code}' "$url")
  if [ "$code" != 200 ]; then
    echo "source link $url answers $code" >&2
    exit 1
  fi
done

7z e -y -o"$(winpath "$work/x")" "$(winpath "$work/$asset")" libmpv-2.dll >/dev/null
mkdir -p "$out"
cp "$work/x/libmpv-2.dll" "$out/libmpv-2.dll"
cat > "$out/LIBMPV.txt" <<EOF
libmpv-2.dll is libmpv from the mpv project (https://mpv.io/,
source: https://github.com/mpv-player/mpv), as built by
https://github.com/$upstream.

Release: $build
Archive: $asset
SHA-256 of the archive: $want
Copy: https://github.com/$copies/releases/tag/libmpv-$build

This build of mpv and FFmpeg is licensed under the GNU GPL v2 or later (the
texts are in third_party/licenses/). Its source:

$sources

The first two are mpv and FFmpeg at the commits this build was made from;
the third is the build scripts, which name every other library it contains
and where its source is.
EOF
echo "libmpv-2.dll from $asset"
