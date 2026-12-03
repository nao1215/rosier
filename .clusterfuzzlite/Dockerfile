# ClusterFuzzLite build image for the fuzz targets in fuzz/ (base-builder-rust:v1).
# It only compiles the fuzzers inside CI and is never run as a service:
# the OSS-Fuzz builder expects root, and a health check has nothing to watch.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:c331365fe4b5dd592f12b1401077e66f6cd6bd867f47040a5cdf6206ca2d33ae
COPY . $SRC/rosier
WORKDIR $SRC/rosier
COPY .clusterfuzzlite/build.sh $SRC/
