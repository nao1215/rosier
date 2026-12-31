# Lean, which checks the proofs. It runs in here alone, and scripts/proofs.py starts it without a
# network and with nothing of the computer but the proofs, which it may only read.
# It runs once and ends, so a health check has nothing to watch.
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS fetch
ARG LEAN=4.37.1
ARG SHA256=dd354d8f12414de3ca9c53290c70c38f4272bd6d6c9b659da24fd3438873bea1
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl zstd
RUN curl -fsSL --retry 3 -o /lean.tar.zst \
      "https://github.com/leanprover/lean4/releases/download/v${LEAN}/lean-${LEAN}-linux.tar.zst" \
 && echo "${SHA256}  /lean.tar.zst" | sha256sum -c - \
 && mkdir /lean && tar --zstd -xf /lean.tar.zst -C /lean --strip-components=1
# What the proofs need of it. The rest is a compiler for C, sources and Lake.
WORKDIR /lean
RUN mkdir /slim && cp --parents bin/lean /slim \
 && find lib/lean \( -name '*.so' -o -path 'lib/lean/Init*.olean*' -o -path 'lib/lean/Init*.ir*' \) \
      -exec cp --parents -t /slim {} +

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
COPY --from=fetch /slim /lean
USER nobody
ENTRYPOINT ["/lean/bin/lean"]
