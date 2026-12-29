use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use pulse_server::ingest::{IngestPipeline, IpRateLimiter};
use pulse_server::routes::{build_router, AppState};
use pulse_server::simulator::{generate_seed_events, spawn_simulator, ChaosController};
use pulse_server::store::{current_unix_ms, TelemetryStore};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::info;

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse::<T>().ok())
        .unwrap_or(default)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "pulse_server=info,tower_http=warn".into()),
        )
        .init();

    let port: u16 = env_parse("PORT", 8080);
    let max_events: usize = env_parse("PULSE_MAX_EVENTS", 250_000);
    let seed_events: usize = env_parse("PULSE_SEED_EVENTS", 15_000);
    let ingest_rpm: u32 = env_parse("PULSE_INGEST_RPM", 120);
    let chaos_ttl_secs: u64 = env_parse("PULSE_CHAOS_TTL_SECS", 60);
    let trust_proxy: bool = env_parse("PULSE_TRUST_PROXY", false);
    let static_dir = PathBuf::from(
        std::env::var("PULSE_STATIC_DIR").unwrap_or_else(|_| "./web/dist".to_string()),
    );

    info!(
        version = pulse_server::version(),
        port,
        max_events,
        seed_events,
        ingest_rpm,
        chaos_ttl_secs,
        trust_proxy,
        static_dir = %static_dir.display(),
        "Starting Pulse Observatory"
    );

    let mut store = TelemetryStore::new(max_events);
    let seed = generate_seed_events(seed_events, current_unix_ms());
    let seeded_count = seed.len();
    store.append_batch(seed);
    info!(seeded_count, "Pre-warmed telemetry ring buffer");

    let store = Arc::new(RwLock::new(store));
    let chaos = Arc::new(ChaosController::new(chaos_ttl_secs));
    let shutdown = CancellationToken::new();

    let ingest = IngestPipeline::start(store.clone(), chaos.clone(), shutdown.clone());
    spawn_simulator(ingest.clone(), chaos.clone(), shutdown.clone());

    let state = AppState::new(
        store,
        ingest,
        chaos,
        Arc::new(IpRateLimiter::new(ingest_rpm)),
        Arc::new(IpRateLimiter::new(30)),
        shutdown.clone(),
        trust_proxy,
    );

    let router = build_router(state, Some(static_dir));
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(addr)
        .await
        .expect("failed to bind TCP listener");
    info!(%addr, "Listening for HTTP & WebSocket traffic");

    let shutdown_signal = shutdown.clone();
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        wait_for_shutdown_signal().await;
        info!("Shutdown signal received, draining background tasks");
        shutdown_signal.cancel();
    })
    .await
    .expect("HTTP server failed");
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
