#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

command -v cargo >/dev/null || { echo "Install Rust with rustup." >&2; exit 1; }
cargo build --locked -p rosier-server
server="${CARGO_TARGET_DIR:-target}/debug/rosier-server"
echo "Built $server"
"$server"
