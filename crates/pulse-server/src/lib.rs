//! Pulse server library — bounded telemetry store, simulator, query runner, and Axum router.

pub mod model;
pub mod query_runner;
pub mod store;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
