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
# Icon: every size iconutil wants, from the 1024 px master.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
set_dir=$tmp/rosier.iconset
mkdir -p "$set_dir"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/rosier-1024.png --out "$set_dir/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d assets/rosier-1024.png --out "$set_dir/icon_${s}x${s}@2x.png" >/dev/null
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
  # Frameworks/libmpv.2.dylib by path (src/mpv.rs), not through the linker.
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
