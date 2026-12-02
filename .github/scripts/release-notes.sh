#!/bin/sh
# Prints the CHANGELOG.md section for one version, without its heading, as
# the body of the GitHub Release.
#
#   .github/scripts/release-notes.sh <version> [CHANGELOG.md]
#
# <version> is 0.1.0 (a leading v is dropped) or Unreleased. The heading may be
# "## [0.1.0]", "## [0.1.0] - 2026-12-24", "## 0.1.0" or "## v0.1.0".
# Fails when the section is missing or empty, so a tag cannot be released
# without its notes.
set -eu
version=${1#v}
file=${2:-CHANGELOG.md}

notes=$(awk -v want="$version" '
  /^## / {
    if (found) exit
    h = substr($0, 4)
    sub(/ - .*$/, "", h)
    gsub(/[][]/, "", h)
    sub(/^v/, "", h)
    sub(/[ \t]+$/, "", h)
    if (h == want) found = 1
    next
  }
  # Link reference definitions ("[0.1.0]: https://...") end the last section.
  found && /^\[[^]]+\]: / { exit }
  found { print }
' "$file" | sed -e '/./,$!d')
# Trailing blank lines: $(...) already dropped them.

if [ -z "$notes" ]; then
  echo "no notes for $version in $file (add a \"## [$version]\" section)" >&2
  exit 1
fi
printf '%s\n' "$notes"
