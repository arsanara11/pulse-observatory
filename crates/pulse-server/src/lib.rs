//! Pulse server library — bounded telemetry store, simulator, query runner, and Axum router.

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
