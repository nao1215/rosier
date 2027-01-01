#!/usr/bin/env bash
# Run on Linux x86_64 with the same three targets as the remote hosts.
set -euo pipefail
cd "$(dirname "$0")/.."
base=$(git rev-parse --verify "${1:-origin/main}^{commit}")
contract=docs/api/v1/openapi.json

# The desktop job skips changes confined to the API, so lint the crate here.
cargo fmt --check -p rosier-api
cargo clippy --locked -p rosier-api --all-targets -- -D warnings
cargo test --locked -p rosier-api
python3 scripts/api_compat.py --self-test
cargo build --locked -p rosier-api --target wasm32-unknown-unknown \
    --target aarch64-linux-android --target x86_64-linux-android

version=1.47.0
sha256=fdc0315e3983e7ad5f2739ea76afe670075740bc5ccad76689aa8a9fe80a3601
out="${CARGO_TARGET_DIR:-target}/tools/oasdiff-$version"
mkdir -p "$out"
archive="$out/oasdiff.tar.gz"
if [[ ! -f $archive ]] || ! echo "$sha256  $archive" | sha256sum --check --status; then
    curl -fsSL --retry 3 -o "$archive" \
        "https://github.com/oasdiff/oasdiff/releases/download/v$version/oasdiff_${version}_linux_amd64.tar.gz"
    echo "$sha256  $archive" | sha256sum --check
fi
tar -C "$out" -xzf "$archive" oasdiff
"$out/oasdiff" validate --allow-external-refs=false --fail-on WARN "$contract"

# Resolve both rulesets locally. npm ci verifies the locked tarballs, including
# transitive dependencies, and can reuse the npm cache on subsequent runs.
spectral="${CARGO_TARGET_DIR:-target}/tools/spectral"
mkdir -p "$spectral"
cp scripts/spectral/package{,-lock}.json .spectral.yaml "$spectral/"
npm ci --prefix "$spectral" --ignore-scripts --no-audit --no-fund --prefer-offline
"$spectral/node_modules/.bin/spectral" lint --ruleset "$spectral/.spectral.yaml" --fail-severity error "$contract"

# Only the first introduction of v1 has no previous contract. Fail on Git errors.
previous=$(git ls-tree --name-only "$base" -- "$contract")
if [[ -n $previous ]]; then
    git show "$base:$contract" > "$out/base.json"
    "$out/oasdiff" breaking --allow-external-refs=false --fail-on WARN "$out/base.json" "$contract"
    python3 scripts/api_compat.py "$out/base.json" "$contract"
else
    echo "No v1 contract in $base yet."
fi
