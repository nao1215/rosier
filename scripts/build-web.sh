#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

target=wasm32-unknown-unknown
if ! rustup target list --installed | grep -Fxq "$target"; then
    echo "Run rustup target add $target" >&2
    exit 1
fi

cargo build --locked -p rosier-web --target "$target"
out=${CARGO_TARGET_DIR:-target}
mkdir -p "$out/web"
cp web/index.html "$out/$target/debug/rosier_web.wasm" "$out/web/"
echo "Built $out/web/index.html and $out/web/rosier_web.wasm"
