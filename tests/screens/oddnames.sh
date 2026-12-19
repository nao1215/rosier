#!/usr/bin/env bash
# Builds a library of folders with hard names for the sidebar: 12 levels
# deep, long names, emoji, right-to-left text, combining marks and other
# scripts. Each folder gets one picture. The session opens the deepest one.
#   oddnames.sh <library dir> <picture> <session file>
set -euo pipefail
lib=$1 pic=$2 session=$3
put() { mkdir -p "$lib/$1"; cp "$pic" "$lib/$1/pic.jpg"; }
deep=""
for i in 01 02 03 04 05 06 07 08 09 10 11 12; do
  deep="${deep:+$deep/}level-$i"
  put "$deep"
done
put "A very long folder name that goes on and on past the edge of the sidebar 2026-12-19"
put "とても長い日本語のフォルダ名がサイドバーの幅を超えたときの表示を確かめる"
put "Averylongsinglewordwithnospacesthatcannotbreakanywhereatallinthesidebar"
put "👨‍👩‍👧‍👦 family 🇯🇵 🏳️‍🌈 👍🏽"
put "مرحبا hello שלום world"
# Combining marks, zero width space and no-break space as bytes: the bash
# of macOS (3.2) does not read \u in $'...'.
put "$(printf 'Cafe\314\201 Z̷̢͙a̴̘l̸̙g̵̱o̶̖ n\314\203')"
put "$(printf 'zero\342\200\213width no\302\240break')"
put "ＦＵＬＬＷＩＤＴＨ　全角　ﾊﾝｶｸ"
put "ภาษาไทย हिन्दी 한국어"
open="$lib/$deep"
# rosier on Windows keeps the path as Windows writes it.
if command -v cygpath > /dev/null; then open=$(cygpath -w "$open"); fi
printf 'scope-folder %s\n' "$open" > "$session"
