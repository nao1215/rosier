# ClusterFuzzLite build image for the fuzz targets in fuzz/ (base-builder-rust:v1).
# It only compiles the fuzzers inside CI and is never run as a service:
# the OSS-Fuzz builder expects root, and a health check has nothing to watch.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:d1be371c4cfc63cb13da67c661c551f84817db1e0dca6508818edd180843de60
COPY . $SRC/rosier
WORKDIR $SRC/rosier
COPY .clusterfuzzlite/build.sh $SRC/
