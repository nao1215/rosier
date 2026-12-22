#!/bin/bash -eu
# Builds the fuzz targets in fuzz/ with cargo fuzz and hands them to
# ClusterFuzzLite.
cd "$SRC/rosier/fuzz"
cargo fuzz build -O
for target in psd raw_preview icc heif exif pictures query; do
  cp "target/x86_64-unknown-linux-gnu/release/$target" "$OUT/"
done
