#!/usr/bin/env bash
# Installs mpv with Homebrew on a macOS runner, or unpacks it from <archive> if
# that is there. Without it, it writes <archive> with the packages that came in,
# for the next run.
#
#   install-mpv-macos.sh <archive>
set -euo pipefail

archive=$1
prefix=$(brew --prefix)
if [ -f "${archive}" ]; then
  tar -xzf "${archive}" -C "${prefix}"
else
  before=$(brew list --formula)
  HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 brew install mpv
  # The libraries name each other by opt/<package>, a link into Cellar.
  cd "${prefix}"
  paths=()
  while IFS= read -r package; do
    paths+=("Cellar/${package}" "opt/${package}")
  done < <(comm -13 <(sort <<< "${before}") <(brew list --formula | sort))
  tar -czf "${archive}" "${paths[@]}" lib/libmpv*.dylib
fi
# rosier finds libmpv here. Loading it tells of a library that is missing.
python3 -c 'import ctypes, sys; ctypes.CDLL(sys.argv[1])' "${prefix}/lib/libmpv.dylib"
