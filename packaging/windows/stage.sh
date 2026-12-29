#!/usr/bin/env bash
# Stage the payload shared by the portable ZIP and the Store MSIX.
set -euo pipefail
cd "$(dirname "$0")/../.."
dest=$1
mpv=$2
exe=$3
mkdir -p "$dest"
cp "$exe" "$dest/rosier.exe"
cp "$mpv/libmpv-2.dll" "$mpv/LIBMPV.txt" "$dest/"
cp "$mpv/vulkan-1.dll" "$mpv/VulkanRT-License.txt" "$dest/"
cp LICENSE CHANGELOG.md "$dest/"
[ -f README.md ] && cp README.md "$dest/"
cp -R third_party "$dest/third_party"
cp THIRD_PARTY_LICENSES.html "$dest/"
