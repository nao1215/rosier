#!/bin/sh
# Writes rosier's menu entry and icons under <root>/usr/share, for a package
# installed to /usr: the same files `rosier install-desktop` writes for one
# user, with Exec pointing at the installed program.
#
#   packaging/linux/desktop-files.sh <root> [binary] [exec]
set -eu
root=$1
bin=${2:-target/release/rosier}
exe=${3:-/usr/bin/rosier}
share="$root/usr/share"
mkdir -p "$share"
# install-desktop writes to $XDG_DATA_HOME; nothing else is touched.
XDG_DATA_HOME="$share" "$bin" install-desktop > /dev/null
sed -i "s|^Exec=.*|Exec=$exe %F|" "$share/applications/rosier.desktop"
# Caches the desktop environment builds itself after installing.
rm -f "$share/applications/mimeinfo.cache" "$share/icons/hicolor/icon-theme.cache"
