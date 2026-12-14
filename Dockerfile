# ============================================================================
# PJBL (formerly MaoTan) Production Multi-Stage Dockerfile
# ============================================================================
# trixie (glibc 2.41 / GCC 14): the prebuilt ONNX Runtime static libs pulled by
# `ort` reference glibc 2.38+ (__isoc23_strtol) and GCC 13+ libstdc++ symbols,
# which fail to link on bookworm (glibc 2.36 / GCC 12).
FROM rust:1-trixie AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    ca-certificates \
    g++ \
    cmake \
    nasm \
    perl \
    && rm -rf /var/lib/apt/lists/*

# Keep peak memory bounded: this VPS also runs the production stack.
ENV CARGO_BUILD_JOBS=2
ENV CARGO_NET_RETRY=5

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY migrations ./migrations
COPY crates ./crates

RUN cargo build --release -p sousou-server --bin sousou

FROM debian:trixie-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3t64 \
    libstdc++6 \
    curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/release/sousou /usr/local/bin/sousou

RUN mkdir -p /app/data/tantivy_index /app/data/sessions
ENV TANTIVY_INDEX_DIR=/app/data/tantivy_index
ENV TG_SESSIONS_DIR=/app/data/sessions
ENV RUST_LOG=info,sousou=info

EXPOSE 8088
CMD ["/usr/local/bin/sousou"]
