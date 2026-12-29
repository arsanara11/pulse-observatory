# Pulse — Real-Time Log & Distributed Trace Observatory

Real-time log explorer and distributed trace observatory built with **React + TypeScript** and **Rust** (`Axum` + `Tokio` + shared `wasm-bindgen` query core), packaged as a single self-contained Docker container.

## Architecture

- **`crates/pulse-query`**: Pure-Rust custom query language (PQL) lexer, parser, AST, evaluator, aggregator, and autocomplete — compiled natively for the server and to **WebAssembly** for zero-latency client-side syntax highlighting, diagnostics, and autocomplete.
- **`crates/pulse-server`**: Bounded in-memory telemetry ring buffer (`250k` events), string interner, lockstep trace index, correlated 6-service Chaos & Traffic simulator, micro-batch ingestion, and Axum HTTP/WebSocket API.
- **`web/`**: High-contrast dark React/TS observatory workspace with virtualized 60fps log streaming, brush-zoom latency charts, contextual aggregation tables, and interactive distributed trace waterfalls.

## Documentation

- Product & Technical Spec: [`docs/superpowers/specs/2026-12-29-pulse-prd.md`](docs/superpowers/specs/2026-12-29-pulse-prd.md)
- Implementation Plan: [`docs/superpowers/plans/2026-12-29-pulse-v1.md`](docs/superpowers/plans/2026-12-29-pulse-v1.md)

## Quick Start (Docker)

```bash
# Run Rust workspace tests in Docker
docker build --target rust-test -t pulse-test .

# Build & run full stack on http://localhost:8080 (once web/ is implemented)
docker compose up -d --build
```
