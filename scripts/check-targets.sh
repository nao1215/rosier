#!/usr/bin/env bash
# Check the Rust packages independently. Packaging and linking use the build scripts.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo check --locked -p rosier
cargo check --locked -p rosier-server
cargo check --locked -p rosier-web --target wasm32-unknown-unknown
cargo check --locked -p rosier-android --target aarch64-linux-android
cargo check --locked -p rosier-android --target x86_64-linux-android
