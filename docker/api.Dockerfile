# The HomeCloud API: the Rust server, plus the optional tools it finds at
# runtime — FFmpeg for video posters, Tesseract for reading text in
# pictures, ONNX Runtime and the YOLOX-s model for recognising what is in
# photos. All of them are switched off until the library owner turns them
# on, so carrying them costs disk space and nothing else.
#
# Build from the repository root:
#   docker build -f docker/api.Dockerfile -t homecloud-api .

# Matches rust-toolchain.toml. That file is not copied in: it would have
# rustup fetch clippy and rustfmt, which a release build does not use.
ARG RUST_VERSION=1.94.1
ARG DEBIAN_RELEASE=trixie

# --- Build the server ------------------------------------------------------
FROM rust:${RUST_VERSION}-slim-${DEBIAN_RELEASE} AS build

# OpenSSL is needed by the passkey (WebAuthn) library.
RUN apt-get update \
 && apt-get install -y --no-install-recommends pkg-config libssl-dev \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations

# Migrations are embedded at compile time, so the binary carries its own
# schema and applies it on start.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin homecloud-api \
 && cp target/release/homecloud-api /usr/local/bin/homecloud-api

# --- Fetch the AI runtime and default model, checksums pinned ---------------
FROM debian:${DEBIAN_RELEASE}-slim AS models

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl unzip \
 && rm -rf /var/lib/apt/lists/*

# ONNX Runtime, taken from the official Python package, which ships the
# same shared library as the release archive. Only the library is kept.
ARG ONNXRUNTIME_VERSION=1.32.0
ARG ONNXRUNTIME_WHEEL=https://files.pythonhosted.org/packages/92/74/1f7c51522822e93aa91f633ebcd75688e2deebeca5901b2e6da8a8c5ad7c/onnxruntime-1.32.0-cp313-cp313-manylinux_2_28_x86_64.whl
ARG ONNXRUNTIME_SHA256=02ea12a28c069ea8510093d95a7f6ff8126bfd9fc5c0d3381c03b80fb2b424ba

# YOLOX-s (Apache-2.0), the balanced default of ADR 0006. A D-FINE model
# can be mounted in its place; see deploy/README.md.
ARG YOLOX_URL=https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_s.onnx
ARG YOLOX_SHA256=c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063

WORKDIR /fetch
RUN curl -fsSL -o ort.whl "${ONNXRUNTIME_WHEEL}" \
 && echo "${ONNXRUNTIME_SHA256}  ort.whl" | sha256sum -c - \
 && unzip -q ort.whl "onnxruntime/capi/libonnxruntime.so.${ONNXRUNTIME_VERSION}" \
 && mkdir -p /out/lib /out/models \
 && mv "onnxruntime/capi/libonnxruntime.so.${ONNXRUNTIME_VERSION}" /out/lib/libonnxruntime.so \
 && curl -fsSL -o /out/models/yolox_s.onnx "${YOLOX_URL}" \
 && echo "${YOLOX_SHA256}  /out/models/yolox_s.onnx" | sha256sum -c -

# --- Runtime -----------------------------------------------------------------
FROM debian:${DEBIAN_RELEASE}-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl libssl3t64 \
      ffmpeg tesseract-ocr tesseract-ocr-eng \
 && rm -rf /var/lib/apt/lists/*

COPY --from=build /usr/local/bin/homecloud-api /usr/local/bin/homecloud-api
COPY --from=models /out/lib/ /opt/homecloud/lib/
COPY --from=models /out/models/ /opt/homecloud/models/

# Not root. The compose file runs it as the user who owns the library
# folder on the host, so files it writes are that person's files.
RUN useradd --system --uid 1000 --home-dir /nonexistent --shell /usr/sbin/nologin homecloud \
 && mkdir -p /library && chown homecloud /library
USER homecloud

ENV HOMECLOUD_LISTEN_ADDR=0.0.0.0:8080 \
    HOMECLOUD_STORAGE_ROOT=/library \
    HOMECLOUD_ENV=production \
    HOMECLOUD_ONNXRUNTIME=/opt/homecloud/lib/libonnxruntime.so \
    HOMECLOUD_OBJECT_MODEL=/opt/homecloud/models/yolox_s.onnx \
    RUST_LOG=info

EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --retries=5 \
  CMD curl -fsS http://127.0.0.1:8080/health/ready || exit 1

ENTRYPOINT ["/usr/local/bin/homecloud-api"]
