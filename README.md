# Pulse — Real-Time Log & Distributed Trace Observatory

A high-performance, zero-login real-time log explorer and distributed trace observatory built with **React + TypeScript** and **Rust** (`Axum` + `Tokio` + shared `wasm-bindgen` query core), packaged as a single self-contained Docker container ready for 24/7 deployment.

## Highlights

- **Shared Rust Core (Native + WebAssembly):** `crates/pulse-query` implements a hand-written lexer, recursive-descent parser, AST, linear-time regex evaluator, percentile aggregator, and context-aware autocomplete engine. The exact same Rust crate runs natively on the backend and compiles to **WASM** (`wasm-pack`) for zero-latency client-side syntax highlighting, diagnostics, and autocomplete.
- **Custom Bounded In-Memory Telemetry Engine:** `crates/pulse-server` stores unified log + trace span records in a fixed-capacity ring buffer (`250,000` events default) with string interning and lockstep secondary `trace_id` eviction so memory remains strictly flat 24/7.
- **Interactive Chaos Engineering Simulator:** Built-in background microservice simulator (`api-gateway → auth → checkout → inventory / payment / postgres`) with one-click Chaos modes (`DB Slowdown`, `Payment 5xx`, `Cascading Failure`, `Traffic Surge 5×`) and 60-second auto-reset TTL.
- **Real External Ingestion (`POST /api/v1/ingest`):** Accepts 1–500 JSON events per batch (up to `1MB`, per-IP rate-limited) with an interactive in-app **"Send Real Data"** modal.
- **60fps Observatory UI:** Virtualized event stream (`@tanstack/react-virtual`), interactive brush-to-zoom Latency (`p50`/`p95`/`p99`) & Error Volume chart, contextual pipeline aggregation table, hierarchical **Distributed Trace Waterfall** with self-time vs. total-time breakdown, and full keyboard navigation (`/`, `Space`, `j`/`k`, `Enter`, `Esc`).

## Measured Local Docker Benchmarks

- **Backend PQL Query + 60-bucket Histogram + Grouped `p95` Aggregation:** `~1.35ms` (`1,354 µs`) in release mode across ~18k events (`< 25ms` target at 250k events).
- **Single-Container Memory Footprint (`docker stats`):** `~35.3 MiB` RSS running live at `120 ev/s` with `15,000+` pre-warmed events (`0.57%` CPU).
- **WASM Client Bundle:** `486 kB` gzipped (`pulse_query_bg.wasm`), zero network round-trips for syntax diagnostics & autocomplete.

## Architecture

```text
Browser (React 19 + TS + Tailwind v4 + @tanstack/react-virtual)
  ├── pulse-query (WASM): 0ms syntax highlighting, diagnostics, autocomplete
  └── HTTP JSON + WebSocket (200ms batched frames, backpressure-safe)
          │
          ▼
Single Docker Container (pulse-server · Rust Axum/Tokio)
  ├── Static SPA Server (compiled React + WASM bundle)
  ├── pulse-query (Native): zero-alloc predicate eval + nearest-rank p50/p95/p99
  ├── Bounded Ring Store (250k events) + StringInterner + Lockstep Trace Index
  ├── Micro-Batch Ingest Pipeline (mpsc 10k -> 50ms/500 flush -> broadcast)
  └── Correlated 6-Service Chaos & Traffic Simulator (15k startup pre-warm)
```

## Quick Start (Docker)

```bash
# Build and run the full stack (default http://localhost:8088)
docker compose up -d --build

# Override host port if 8080 is free on your machine
PULSE_HOST_PORT=8080 docker compose up -d

# Run full Rust workspace unit & integration tests inside Docker
docker build --target rust-test -t pulse-test .
```

## Pulse Query Language (PQL) Cheat Sheet

```text
# Filter by service, level, and numeric comparison
service:checkout AND duration_ms > 200

# Boolean precedence (NOT > AND > OR; implicit AND supported)
(status_code >= 500 OR level:ERROR) NOT region:eu-west

# Linear-time regex & structured attribute lookup
message ~ "timeout.*orders" AND attr.error_type = "Deadlock"

# Pipeline aggregations with grouping
duration_ms > 50 | count(), error_rate(), p50(duration_ms), p95(duration_ms), p99(duration_ms) by service
```

## Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `PORT` | `8080` | Internal HTTP/WS listen port |
| `PULSE_MAX_EVENTS` | `250000` | Ring buffer maximum event capacity |
| `PULSE_SEED_EVENTS` | `15000` | Startup pre-warm event count (5-min window) |
| `PULSE_STATIC_DIR` | `/app/web/dist` | Static React bundle directory |
| `PULSE_INGEST_RPM` | `120` | Per-IP requests/min limit on `/api/v1/ingest` |
| `PULSE_CHAOS_TTL_SECS` | `60` | Auto-reset TTL for non-normal Chaos scenarios |

## Deploying Live 24/7 (Fly.io / Railway / Render)

Pulse ships as a single stateless-ready `Dockerfile` with zero external database dependencies and a built-in `HEALTHCHECK` on `/api/v1/health`:

- **Railway / Render:** Connect this GitHub repo, select `Dockerfile`, set memory limit to `512MB`, and deploy.
- **Fly.io:** Run `fly launch --dockerfile Dockerfile --vm-memory 512` and `fly deploy`.

## Specs & Plans

- Product & Technical Design: [`docs/superpowers/specs/2026-12-29-pulse-prd.md`](docs/superpowers/specs/2026-12-29-pulse-prd.md)
- Implementation Plan: [`docs/superpowers/plans/2026-12-29-pulse-v1.md`](docs/superpowers/plans/2026-12-29-pulse-v1.md)
