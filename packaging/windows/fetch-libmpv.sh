#!/usr/bin/env bash
# Downloads libmpv-2.dll from shinchiro/mpv-winbuild-cmake (the "mpv-dev-x86_64"
# build, not the x86-64-v3 one, so it runs on every x86_64 CPU) into <outdir>,
# with LIBMPV.txt naming the build and its SHA-256.
#
#   GH_TOKEN=... packaging/windows/fetch-libmpv.sh <outdir> [release-tag]
#
# MPV_ARCH picks the build: x86_64 (the default) or aarch64.
#
# Without a release tag it takes the latest release. shinchiro keeps only
# about the last 30 daily builds, so a fixed tag stops resolving within weeks;
# the archive is instead checked against the SHA-256 GitHub records for the
# release asset, and LIBMPV.txt keeps which build went into the zip.
# Needs gh, 7z and sha256sum (all present on the GitHub Windows runners).
set -euo pipefail

out=$1
tag=${2:-}
repo=shinchiro/mpv-winbuild-cmake
arch=${MPV_ARCH:-x86_64}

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

if [ -z "$tag" ]; then
  tag=$(retry gh release view --repo "$repo" --json tagName --jq .tagName)
fi
# 7z is a native Windows program: hand it Windows paths.
winpath() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

asset='' digest=''
read -r asset digest < <(
  retry gh release view "$tag" --repo "$repo" --json assets --jq '.assets[] | "\(.name) \(.digest)"' |
    grep -E "^mpv-dev-${arch}-[0-9]{8}-git-[0-9a-f]+\.7z "
) || true
if [ -z "$asset" ] || [[ "$digest" != sha256:* ]]; then
  echo "no mpv-dev-${arch} asset with a SHA-256 digest in $repo $tag" >&2
  exit 1
fi
want=${digest#sha256:}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
retry gh release download "$tag" --repo "$repo" --pattern "$asset" --dir "$work"
got=$(sha256sum "$work/$asset" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "SHA-256 mismatch for $asset: got $got, GitHub lists $want" >&2
  exit 1
fi

# Where the source of this build is: mpv and FFmpeg at the commits the
# archive names carry, and the build scripts as they were on the release
# date (they name every other library and its version). Commit links are
# used because shinchiro's releases are deleted after a few weeks.
mpv_commit=${asset##*-git-}
mpv_commit=${mpv_commit%.7z}
ffmpeg_commit=$(retry gh release view "$tag" --repo "$repo" --json assets \
  --jq '.assets[].name | select(test("^ffmpeg-x86_64-git-[0-9a-f]+\\.7z$")) | sub("^ffmpeg-x86_64-git-"; "") | sub("\\.7z$"; "")' | head -n 1)
published=$(retry gh release view "$tag" --repo "$repo" --json publishedAt --jq .publishedAt)
scripts_commit=$(retry gh api "repos/$repo/commits?until=$published&per_page=1" --jq '.[0].sha')
sources="https://github.com/mpv-player/mpv/tree/$mpv_commit
https://github.com/FFmpeg/FFmpeg/tree/$ffmpeg_commit
https://github.com/$repo/tree/$scripts_commit"
if [ -z "$ffmpeg_commit" ] || [ -z "$scripts_commit" ]; then
  echo "cannot tell which FFmpeg or build scripts $repo $tag used" >&2
  exit 1
fi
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
https://github.com/$repo.

Release: $tag
Archive: $asset
SHA-256 of the archive: $want

This build of mpv and FFmpeg is licensed under the GNU GPL v2 or later (the
texts are in third_party/licenses/). Its source:

$sources

The first two are mpv and FFmpeg at the commits this build was made from;
the third is the build scripts, which name every other library it contains
and where its source is.
EOF
echo "libmpv-2.dll from $repo $tag ($asset)"
