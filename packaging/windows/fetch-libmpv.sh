#!/usr/bin/env bash
# Downloads libmpv-2.dll from shinchiro/mpv-winbuild-cmake (the "mpv-dev-x86_64"
# build, not the x86-64-v3 one, so it runs on every x86_64 CPU) into <outdir>,
# with LIBMPV.txt naming the build and its SHA-256.
#
#   GH_TOKEN=... packaging/windows/fetch-libmpv.sh <outdir> [release-tag]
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

if [ -z "$tag" ]; then
  tag=$(gh release view --repo "$repo" --json tagName --jq .tagName)
fi
# 7z is a native Windows program: hand it Windows paths.
winpath() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

asset='' digest=''
read -r asset digest < <(
  gh release view "$tag" --repo "$repo" --json assets \
    --jq '.assets[] | select(.name | test("^mpv-dev-x86_64-[0-9]{8}-git-[0-9a-f]+\\.7z$")) | "\(.name) \(.digest)"'
) || true
if [ -z "$asset" ] || [[ "$digest" != sha256:* ]]; then
  echo "no mpv-dev-x86_64 asset with a SHA-256 digest in $repo $tag" >&2
  exit 1
fi
want=${digest#sha256:}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$repo" --pattern "$asset" --dir "$work"
got=$(sha256sum "$work/$asset" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "SHA-256 mismatch for $asset: got $got, GitHub lists $want" >&2
  exit 1
fi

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

mpv is licensed under the GNU GPL v2 or later (LGPL v2.1 or later when built
without GPL parts); see https://github.com/mpv-player/mpv/blob/master/Copyright.
The source of this build is the mpv commit named in the archive name, with
the dependencies listed by https://github.com/$repo.
EOF
echo "libmpv-2.dll from $repo $tag ($asset)"
