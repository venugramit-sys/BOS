# syntax=docker/dockerfile:1
# ==============================================================================
# BOS (Business Operating System) - Production Multi-Stage Container Image
# Architecture: Svelte 5 Frontend + Rust Axum Core Engine + QuickJS Sandbox
# ==============================================================================

# ------------------------------------------------------------------------------
# Stage 1: Build Svelte 5 Frontend UI
# ------------------------------------------------------------------------------
FROM node:22-bookworm-slim AS ui-builder
WORKDIR /app/ui

# Install dependencies with lockfile fidelity
COPY ui/package.json ui/package-lock.json ./
RUN npm ci --prefer-offline --no-audit

# Copy UI source files and build
COPY ui/ ./
RUN npm run build

# ------------------------------------------------------------------------------
# Stage 2: Build Rust Backend Binaries
# ------------------------------------------------------------------------------
FROM rust:1-bookworm AS rust-builder
WORKDIR /app

# Install build dependencies
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    cmake \
    clang \
    libclang-dev \
    && rm -rf /var/lib/apt/lists/*

# Copy workspace cargo files
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY packages/ packages/

# Build optimized release binaries (both lean bosd daemon and bosc admin CLI)
ARG CARGO_PROFILE_RELEASE_LTO=fat
ARG CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    CARGO_PROFILE_RELEASE_LTO=${CARGO_PROFILE_RELEASE_LTO} \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=${CARGO_PROFILE_RELEASE_CODEGEN_UNITS} \
    cargo build --release --bin bosd --bin bosc && \
    mkdir -p /app/out && \
    cp /app/target/release/bosd /app/target/release/bosc /app/out/

# ------------------------------------------------------------------------------
# Stage 3: Ultra-Lean Minimal Production Runtime
# ------------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

# Install production runtime dependencies & security tools
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    libssl3 \
    postgresql-client \
    tzdata \
    && rm -rf /var/lib/apt/lists/*

# Set timezone to Asia/Kolkata (Indian Standard Time: UTC+05:30)
ENV TZ=Asia/Kolkata
RUN ln -snf /usr/share/zoneinfo/$TZ /etc/localtime && echo $TZ > /etc/timezone

# Create non-root system user for security
RUN groupadd -g 10001 bos && \
    useradd -u 10001 -g bos -s /bin/bash -m bos

WORKDIR /home/bos/app

# Copy compiled Rust binaries (bosd production daemon + bosc CLI admin tool)
COPY --from=rust-builder /app/out/bosd /usr/local/bin/bosd
COPY --from=rust-builder /app/out/bosc /usr/local/bin/bosc

# Copy compiled Svelte 5 UI assets
COPY --from=ui-builder /app/ui/dist /home/bos/app/ui-dist

# Node config (bosd run is the lean production server daemon)
COPY --chown=bos:bos nodes/docker.toml /home/bos/app/config/bos-node.toml
COPY --chown=bos:bos nodes/docker-interactive.toml /home/bos/app/config/bos-node-interactive.toml
COPY --chown=bos:bos nodes/docker-nas.toml /home/bos/app/config/bos-node-nas.toml

# Copy core meta-object packages and first-boot bootstrap helper
COPY --chown=bos:bos packages/ /home/bos/app/packages/
COPY --chmod=0755 scripts/cloud/bos-bootstrap.sh /usr/local/bin/bos-bootstrap.sh

# Set up storage and log directories
RUN mkdir -p /home/bos/app/data /home/bos/app/logs && \
    chown -R bos:bos /home/bos/app

USER bos:bos

# Expose standard BOS HTTP API server port
EXPOSE 3000

# Default environment configuration
ENV PORT=3000 \
    BOS_ENV=production \
    RUST_LOG=info

# Health check probe against live Axum endpoint
HEALTHCHECK --interval=15s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://localhost:3000/api/health || exit 1

ENTRYPOINT ["/usr/local/bin/bosd"]
CMD ["run", "--config", "/home/bos/app/config/bos-node.toml"]
