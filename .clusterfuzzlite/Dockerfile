# ClusterFuzzLite build image for the fuzz targets in fuzz/ (base-builder-rust:v1).
# It only compiles the fuzzers inside CI and is never run as a service:
# the OSS-Fuzz builder expects root, and a health check has nothing to watch.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:b8b9f2da8f7e1a987ab1360e952c0a15caf63e028aa5603a6c335acce298a406
COPY . $SRC/rosier
WORKDIR $SRC/rosier
COPY .clusterfuzzlite/build.sh $SRC/
