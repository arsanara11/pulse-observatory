# syntax=docker/dockerfile:1.7

# ---------------------------------------------------------------------------
# Stage 1: Shared Rust base image
# ---------------------------------------------------------------------------
FROM rust:1.85-bookworm AS rust-base
WORKDIR /app

# ---------------------------------------------------------------------------
# Stage 2: Rust workspace unit & integration test runner
# Usage: docker build --target rust-test .
# ---------------------------------------------------------------------------
FROM rust-base AS rust-test
COPY Cargo.toml ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo test --workspace -- --nocapture

# ---------------------------------------------------------------------------
# Stage 3: Build pulse-query to WebAssembly (wasm-pack --target web)
# Usage: docker build --target wasm-builder -t pulse-wasm .
# ---------------------------------------------------------------------------
FROM rust-base AS wasm-builder
RUN rustup target add wasm32-unknown-unknown \
    && ARCH=$(uname -m) \
    && curl -fsSL "https://github.com/rustwasm/wasm-pack/releases/download/v0.13.1/wasm-pack-v0.13.1-${ARCH}-unknown-linux-musl.tar.gz" \
       | tar -xz -C /usr/local/bin --strip-components=1 "wasm-pack-v0.13.1-${ARCH}-unknown-linux-musl/wasm-pack"
COPY Cargo.toml ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    wasm-pack build crates/pulse-query \
    --target web \
    --out-dir /app/wasm-out \
    -- --features wasm

# ---------------------------------------------------------------------------
# Stage 4: Build React + TypeScript frontend with compiled WASM bindings
# ---------------------------------------------------------------------------
FROM node:22-bookworm-slim AS web-builder
WORKDIR /app/web
ENV NODE_OPTIONS="--dns-result-order=ipv4first"
COPY web/package.json web/package-lock.json* ./
RUN --mount=type=cache,target=/root/.npm \
    npm config set fetch-retries 5 \
    && npm config set fetch-retry-mintimeout 20000 \
    && npm config set fetch-retry-maxtimeout 120000 \
    && if [ -f package-lock.json ]; then npm ci --no-audit --no-fund; else npm install --no-audit --no-fund; fi
COPY web/ ./
COPY --from=wasm-builder /app/wasm-out ./src/wasm
RUN npm run build

# ---------------------------------------------------------------------------
# Stage 5: Build optimized pulse-server release binary
# ---------------------------------------------------------------------------
FROM rust-base AS server-builder
COPY Cargo.toml ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --bin pulse-server \
    && cp /app/target/release/pulse-server /app/pulse-server

# ---------------------------------------------------------------------------
# Stage 6: Minimal single-container runtime
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=server-builder /app/pulse-server /usr/local/bin/pulse-server
COPY --from=web-builder /app/web/dist /app/web/dist

ENV PORT=8080 \
    PULSE_MAX_EVENTS=250000 \
    PULSE_SEED_EVENTS=15000 \
    PULSE_STATIC_DIR=/app/web/dist \
    PULSE_INGEST_RPM=120 \
    PULSE_CHAOS_TTL_SECS=60

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:${PORT}/api/v1/health || exit 1

CMD ["pulse-server"]
