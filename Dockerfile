# syntax=docker/dockerfile:1
# ── Base: chef + build deps ───────────────────────────────────────────────────
FROM rust:1.100.0-slim-bookworm AS chef
RUN cargo install cargo-chef --locked
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev libsqlite3-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build

# ── Planner: capture the full dependency graph ────────────────────────────────
FROM chef AS planner
COPY . .
RUN --mount=type=cache,id=shared-cargo-git,target=/usr/local/cargo/git,sharing=private \
    --mount=type=cache,id=shared-cargo-registry,target=/usr/local/cargo/registry,sharing=private \
    cargo chef prepare --recipe-path recipe.json

# ── Builder ───────────────────────────────────────────────────────────────────
FROM chef AS builder
# Cargo only locks its registry/git caches within one container, so builds
# running in parallel (build-bots.sh -j) get private copies of those caches
# instead of racing while unpacking crates. sccache stays shared.
COPY --from=planner /build/recipe.json recipe.json

RUN --mount=type=cache,id=shared-cargo-git,target=/usr/local/cargo/git,sharing=private \
    --mount=type=cache,id=shared-cargo-registry,target=/usr/local/cargo/registry,sharing=private \
    --mount=type=cache,id=transcribe-bot-target,target=/build/target \
    cargo chef cook --release --recipe-path recipe.json

COPY . .
RUN --mount=type=cache,id=shared-cargo-git,target=/usr/local/cargo/git,sharing=private \
    --mount=type=cache,id=shared-cargo-registry,target=/usr/local/cargo/registry,sharing=private \
    --mount=type=cache,id=transcribe-bot-target,target=/build/target \
    cargo build --release && \
    cp target/release/transcribe-bot /transcribe-bot

# ── Runtime ───────────────────────────────────────────────────────────────────
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libsqlite3-0 \
    ffmpeg \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /transcribe-bot /usr/local/bin/transcribe-bot

VOLUME /app/store
VOLUME /app/config
WORKDIR /app
CMD ["transcribe-bot", "/app/config/config.toml"]
