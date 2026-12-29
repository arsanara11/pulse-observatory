//! Pulse server library — bounded telemetry store, simulator, query runner, and Axum router.

pub mod ingest;
pub mod model;
pub mod query_runner;
pub mod routes;
pub mod simulator;
pub mod store;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
