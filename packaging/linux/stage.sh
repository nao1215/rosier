#!/bin/sh
# Puts what every Linux package holds under <root>, which are rosier, its menu entry and
# icons, and the licenses. Each package adds its own changelog and metadata.
#
#   packaging/linux/stage.sh <root> <binary> [exec]
set -eu
root=$1
bin=$2
install -Dm0755 "$bin" "$root/usr/bin/rosier"
"$(dirname "$0")/desktop-files.sh" "$@"
doc="$root/usr/share/doc/rosier"
install -Dm0644 LICENSE "$doc/LICENSE"
install -Dm0644 THIRD_PARTY_LICENSES.html "$doc/THIRD_PARTY_LICENSES.html"
cp -R third_party "$doc/third_party"
