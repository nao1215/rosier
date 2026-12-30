#!/bin/sh
# Builds Rosier.app on macOS: target/release/Rosier.app, ready to drag into
# Applications. Finder and Launchpad then list it with its icon; rosier
# itself registers nothing at run time on macOS.
#
#   packaging/macos/bundle.sh [--no-build] [--mpv] [-- cargo build args...]
#
#   --no-build  use the target/release/rosier that is already there.
#   --mpv       copy Homebrew's libmpv and every non-system library it needs
#               into Contents/Frameworks, rewritten to find each other there,
#               so the app plays video without Homebrew (brew install mpv).
#
# Without --mpv the app still runs; rosier then looks for libmpv in Homebrew's
# lib directories. The bundle is ad-hoc signed, not notarized.
set -eu
cd "$(dirname "$0")/../.."

build=1
mpv=0
while [ $# -gt 0 ]; do
  case $1 in
    --no-build) build=0 ;;
    --mpv) mpv=1 ;;
    --) shift; break ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [ "$build" = 1 ]; then
  cargo build --release "$@"
fi
app=target/release/Rosier.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/rosier "$app/Contents/MacOS/rosier"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp LICENSE "$app/Contents/Resources/LICENSE"
# Third-party licenses: the Rust crates (packaging/third-party-licenses.sh
# writes THIRD_PARTY_LICENSES.html) and libjpeg-turbo, built in statically.
cp -R third_party "$app/Contents/Resources/third_party"
if [ -f THIRD_PARTY_LICENSES.html ]; then
  cp THIRD_PARTY_LICENSES.html "$app/Contents/Resources/"
fi
# Icon: every size iconutil wants, from the 1024 px master.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
set_dir=$tmp/rosier.iconset
mkdir -p "$set_dir"
for s in 16 32 128 256 512; do
  sips -z $s $s crates/rosier/assets/rosier-1024.png --out "$set_dir/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d crates/rosier/assets/rosier-1024.png --out "$set_dir/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$app/Contents/Resources/rosier.icns"

if [ "$mpv" = 1 ]; then
  fw=$app/Contents/Frameworks
  mkdir -p "$fw"
  brew_prefix=$(brew --prefix)
  libmpv=$(brew --prefix mpv)/lib/libmpv.2.dylib
  if [ ! -f "$libmpv" ]; then
    echo "libmpv not found at $libmpv (brew install mpv)" >&2
    exit 1
  fi

  # Each line of $tmp/queue is "<bundled name> <original path>". Every
  # library lands flat in Frameworks/ and refers to the others through
  # @loader_path, so the copies only ever load each other. rosier opens
  # Frameworks/libmpv.2.dylib by path (crates/rosier-media/src/mpv.rs), not through the linker.
  queue=$tmp/queue
  seen=$tmp/seen
  : > "$seen"
  real=$(cd "$(dirname "$libmpv")" && pwd -P)/$(basename "$libmpv")
  real=$(readlink -f "$real" 2>/dev/null || printf '%s' "$real")
  printf '%s %s\n' libmpv.2.dylib "$real" > "$queue"
  echo libmpv.2.dylib >> "$seen"

  # Where a dependency reference points, for the library at $2 (original path).
  resolve() {
    ref=$1 from_dir=$(dirname "$2")
    case $ref in
      @loader_path/*|@executable_path/*)
        p=$from_dir/${ref#@*_path/}
        [ -f "$p" ] && { printf '%s\n' "$p"; return; } ;;
      @rpath/*)
        rel=${ref#@rpath/}
        for r in $(otool -l "$2" | awk '/cmd LC_RPATH/ {getline; getline; print $2}') \
          "$brew_prefix/lib"; do
          r=$(printf '%s' "$r" | sed "s|@loader_path|$from_dir|; s|@executable_path|$from_dir|")
          [ -f "$r/$rel" ] && { printf '%s\n' "$r/$rel"; return; }
        done ;;
      /*)
        [ -f "$ref" ] && { printf '%s\n' "$ref"; return; } ;;
    esac
    echo "cannot resolve $ref (needed by $2)" >&2
    return 1
  }

  i=1
  while line=$(sed -n "${i}p" "$queue") && [ -n "$line" ]; do
    name=${line%% *}
    orig=${line#* }
    dest=$fw/$name
    cp "$orig" "$dest"
    chmod u+w "$dest"
    install_name_tool -id "@loader_path/$name" "$dest" 2>/dev/null
    self=$(otool -D "$orig" | sed -n 2p)
    for ref in $(otool -L "$orig" | sed 1d | awk '{print $1}'); do
      case $ref in
        /usr/lib/*|/System/*) continue ;;
      esac
      [ "$ref" = "$self" ] && continue
      path=$(resolve "$ref" "$orig")
      path=$(readlink -f "$path" 2>/dev/null || printf '%s' "$path")
      # Keep the name the reference uses (libavcodec.62.dylib, not the
      # fully versioned file it links to).
      dep=$(basename "$ref")
      install_name_tool -change "$ref" "@loader_path/$dep" "$dest" 2>/dev/null
      if ! grep -qx "$dep" "$seen"; then
        echo "$dep" >> "$seen"
        printf '%s %s\n' "$dep" "$path" >> "$queue"
      fi
    done
    i=$((i + 1))
  done

  # Nothing bundled may still point outside the bundle or the OS.
  bad=0
  for f in "$fw"/*; do
    if otool -L "$f" | sed 1d | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/|@loader_path/)'; then
      echo "^ left in $f" >&2
      bad=1
    fi
  done
  [ "$bad" = 0 ] || exit 1
  echo "bundled $(wc -l < "$seen" | tr -d ' ') libraries into $fw"

  # Each bundled library comes from a Homebrew keg (Cellar/<formula>/<version>).
  # Its license files go to Resources/third_party/homebrew/<formula>/, and
  # LIBRARIES.txt lists every formula with its version, license and the
  # source it was built from; each of those links is checked to open. mpv and FFmpeg as Homebrew builds them are
  # GPL, so the GPL and LGPL texts sit in third_party/licenses/.
  hb=$app/Contents/Resources/third_party/homebrew
  mkdir -p "$hb"
  kegs=$tmp/kegs
  sed 's/^[^ ]* //' "$queue" | sed -n 's|^\(.*/Cellar/[^/]*/[^/]*\)/.*|\1|p' | sort -u > "$kegs"
  if [ ! -s "$kegs" ]; then
    echo "no Homebrew keg found for the bundled libraries" >&2
    exit 1
  fi
  while read -r keg; do
    formula=$(basename "$(dirname "$keg")")
    mkdir -p "$hb/$formula"
    for f in "$keg"/LICENSE* "$keg"/LICENCE* "$keg"/COPYING* "$keg"/COPYRIGHT* "$keg"/NOTICE* "$keg"/Copyright*; do
      [ -f "$f" ] && cp "$f" "$hb/$formula/"
    done
    printf '%s\n' "$formula" >> "$tmp/formulas"
  done < "$kegs"
  # shellcheck disable=SC2046
  brew info --json=v2 --formula $(cat "$tmp/formulas") > "$tmp/info.json"
  python3 - "$tmp/info.json" "$hb/LIBRARIES.txt" "$hb" <<'PY'
import json, os, sys
info = json.load(open(sys.argv[1]))["formulae"]
lines = [
    "The libraries in Contents/Frameworks are Homebrew builds of these projects.",
    "Each line: formula, version, license (SPDX), source the build was made from.",
    "License texts shipped with a build are in the folder named after it; the",
    "GPL and LGPL texts are in ../licenses/.",
    "",
]
missing = []
for f in sorted(info, key=lambda f: f["name"]):
    ver = (f.get("installed") or [{}])[0].get("version") or f["versions"]["stable"]
    lic = f.get("license") or "unknown"
    url = (f.get("urls", {}).get("stable") or {}).get("url") or f.get("homepage", "")
    lines.append(f"{f['name']} {ver}  {lic}  {url}")
    if lic == "unknown":
        missing.append(f["name"])
open(sys.argv[2], "w").write("\n".join(lines) + "\n")
for name in missing:
    print(f"::warning::{name} has no license in Homebrew; check it by hand")
# Every source link must open now, or the bundle fails here. Mirrors time
# out now and then (ftpmirror.gnu.org did, failing a build on main), so
# each link gets 5 tries, 5, 10, 20 and 40 s apart, before it counts.
import time, urllib.error, urllib.request
def open_one(url):
    headers = {"User-Agent": "rosier-release-check"}
    try:
        urllib.request.urlopen(urllib.request.Request(url, method="HEAD", headers=headers), timeout=30).close()
    except Exception:
        # Some hosts refuse HEAD; a plain GET decides.
        urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30).close()
GNU_MIRROR = "https://ftpmirror.gnu.org/"
def opens(url):
    try:
        open_one(url)
    except Exception:
        # ftpmirror.gnu.org redirects to a mirror near the runner, and one of
        # those served a certificate chain Python could not verify, failing
        # every try on main. The same file on ftp.gnu.org, the origin the
        # mirrors copy, settles whether the link is good.
        if not url.startswith(GNU_MIRROR):
            raise
        open_one("https://ftp.gnu.org/gnu/" + url[len(GNU_MIRROR):])
bad = []
unreachable = []
for f in info:
    url = (f.get("urls", {}).get("stable") or {}).get("url")
    if not url or not url.startswith("http"):
        # Formulas built from git name a repository, checked as is.
        url = f.get("homepage", "")
    wait = 5
    for attempt in range(5):
        try:
            opens(url)
            break
        except Exception as e:
            if attempt == 4:
                # An HTTP answer (404, 410...) means the link is broken. No
                # answer at all for 5 tries means the host is down: gnu.org
                # and its mirrors timed out for 10 minutes once, failing a
                # release on main with a link that was good.
                if isinstance(e, urllib.error.HTTPError):
                    bad.append(f"{f['name']}: {url} ({e})")
                else:
                    unreachable.append(f"{f['name']}: {url} ({e})")
            else:
                print(f"{f['name']}: {url} did not open ({e}), again in {wait}s", file=sys.stderr)
                time.sleep(wait)
                wait *= 2
for line in unreachable:
    print(f"::warning::host did not answer, link not checked: {line}")
if bad:
    sys.exit("source links that do not open:\n" + "\n".join(bad))
PY
  echo "wrote $hb/LIBRARIES.txt"

  # Homebrew's bottles are built for the runner's macOS, so the app can need
  # a newer macOS than Info.plist's default: raise LSMinimumSystemVersion to
  # the newest minos among the bundled libraries.
  minos=$(for f in "$fw"/*; do
    otool -l "$f" | awk '/cmd LC_BUILD_VERSION/ {b = 1} b && $1 == "minos" {print $2; exit}'
  done | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)
  plist_min=$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$app/Contents/Info.plist")
  if [ -n "$minos" ] && [ "$(printf '%s\n%s\n' "$plist_min" "$minos" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)" != "$plist_min" ]; then
    /usr/libexec/PlistBuddy -c "Set :LSMinimumSystemVersion $minos" "$app/Contents/Info.plist"
    echo "LSMinimumSystemVersion raised to $minos for the bundled libraries"
  fi

  # install_name_tool breaks the signatures, and arm64 refuses to load an
  # unsigned library: sign each one ad hoc, then the app.
  for f in "$fw"/*; do
    codesign --force --sign - "$f"
  done
fi

codesign --force --sign - "$app"
echo "built $app"
