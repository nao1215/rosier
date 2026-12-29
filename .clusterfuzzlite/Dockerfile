# ClusterFuzzLite build image for the fuzz targets in fuzz/ (base-builder-rust:v1).
# It only compiles the fuzzers inside CI and is never run as a service:
# the OSS-Fuzz builder expects root, and a health check has nothing to watch.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:a7dbc7e68e33c4cc6b5fb4457cfbd0403fa9817306903e4fb1e15fed5bf3cf93
COPY . $SRC/rosier
WORKDIR $SRC/rosier
COPY .clusterfuzzlite/build.sh $SRC/
