#!/bin/sh
# Writes THIRD_PARTY_LICENSES.html: the license texts of every Rust crate
# compiled into the release binary (about.toml, about.hbs). The packaging
# scripts copy it into each archive next to third_party/.
#
#   packaging/third-party-licenses.sh [out]
#
# Installs cargo-about 0.9.2 when it is missing. --fail stops on a crate
# whose license about.toml does not accept.
set -eu
cd "$(dirname "$0")/.."
out=${1:-THIRD_PARTY_LICENSES.html}
if ! cargo about --version 2>/dev/null | grep -q '^cargo-about 0\.9\.2$'; then
  cargo install cargo-about --version 0.9.2 --locked --features cli
fi
cargo about generate --manifest-path crates/rosier/Cargo.toml --locked --fail --features vendored-turbojpeg about.hbs -o "$out"
test -s "$out"
echo "$out"
