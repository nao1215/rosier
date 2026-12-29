#!/usr/bin/env bash
# Puts LunarG's redistributable Vulkan loader in <dir>, beside libmpv-2.dll.
#
#   packaging/windows/fetch-vulkan-loader.sh <x86_64|aarch64> <dir>
#
# libmpv-2.dll imports vulkan-1.dll even with a renderer that is not Vulkan's, and does
# not load without it. Windows has none of its own, only what a graphics driver brings.
set -euo pipefail
out=$2
version=1.4.363.0
# Archive digests from https://vulkan.lunarg.com/sdk/files.json
case "$1" in
  x86_64)
    platform=windows
    archive="VulkanRT-X64-${version}-Components"
    subdir=x64/
    sha=a25a927aa8b9f0371048f1861cf88ac3b9bc9b1fb332c42d897c8ab32695769a ;;
  aarch64)
    platform=warm
    archive="VulkanRT-ARM64-${version}-Components"
    subdir=
    sha=fede2cc8b62e55d3b0607019e1f8ca612bc663ae9301be5de10a52329a552271 ;;
  *) echo "Unsupported Vulkan loader architecture: $1" >&2; exit 1 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 4 --retry-all-errors -o "$work/runtime.zip" \
  "https://sdk.lunarg.com/sdk/download/$version/$platform/$archive.zip"
echo "$sha  $work/runtime.zip" | sha256sum --check
mkdir -p "$out"
(cd "$work" && 7z e -so runtime.zip "$archive/${subdir}vulkan-1.dll") > "$out/vulkan-1.dll"
(cd "$work" && 7z e -so runtime.zip "$archive/VulkanRT-License.txt") > "$out/VulkanRT-License.txt"
test -s "$out/vulkan-1.dll" && test -s "$out/VulkanRT-License.txt"
