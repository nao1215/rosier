#!/usr/bin/env bash
# Run on Linux with the locked packages already in Cargo's cache.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $(uname -s) != Linux ]]; then
    echo "The boundaries test runs on Linux." >&2
    exit 1
fi

export CARGO_NET_OFFLINE=true
cargo fmt --all -- --check
cargo clippy --release --workspace --locked --offline --all-targets -- -D warnings
cargo test --release --locked --offline -p rosier --test boundaries
