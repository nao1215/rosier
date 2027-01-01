#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

target=wasm32-unknown-unknown
if ! rustup target list --installed | grep -Fxq "$target"; then
    echo "Run rustup target add $target" >&2
    exit 1
fi

out=${CARGO_TARGET_DIR:-target}
version=0.2.131
bindgen=wasm-bindgen
if [[ $(wasm-bindgen --version 2>/dev/null) != "wasm-bindgen $version" ]]; then
    if [[ $(uname -sm) != "Linux x86_64" ]]; then
        echo "Run cargo install wasm-bindgen-cli --version $version --locked" >&2
        exit 1
    fi
    # Keep the matching CLI local to this build, including on CI.
    archive=wasm-bindgen-$version-x86_64-unknown-linux-musl
    sha256=98086fb6ceb07d67906c476c7d1ea86fa1a0c6b8ccf5d1023acdaf7088fec862
    mkdir -p "$out/tools"
    tarball="$out/tools/$archive.tar.gz"
    if [[ ! -f $tarball ]] || ! echo "$sha256  $tarball" | sha256sum --check --status; then
        curl -fsSL --retry 3 -o "$tarball" "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$archive.tar.gz"
        echo "$sha256  $tarball" | sha256sum --check
    fi
    tar -C "$out/tools" -xzf "$tarball" "$archive/wasm-bindgen"
    bindgen="$out/tools/$archive/wasm-bindgen"
fi

cargo build --release --locked -p rosier-web --target "$target"
"$bindgen" --target web --no-typescript --out-dir "$out/web" "$out/$target/release/rosier_web.wasm"
cp web/index.html crates/rosier-web/fonts/license.txt "$out/web/"
echo "Built $out/web/index.html, rosier_web.js and rosier_web_bg.wasm"
