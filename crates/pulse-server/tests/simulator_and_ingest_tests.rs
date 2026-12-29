use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use pulse_server::ingest::{IngestPipeline, IpRateLimiter};
use pulse_server::model::{ChaosMode, IngestEvent, Level};
use pulse_server::simulator::{generate_seed_events, generate_trace, ChaosController};
use pulse_server::store::TelemetryStore;
use rand::SeedableRng;
use tokio_util::sync::CancellationToken;

#[test]
fn test_generated_trace_parent_child_timing_invariant() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);
    let modes = [
        ChaosMode::Normal,
        ChaosMode::SlowDb,
        ChaosMode::Payment5xx,
        ChaosMode::CascadingFailure,
        ChaosMode::TrafficSurge,
    ];

    for mode in modes {
        for i in 0..10 {
            let spans = generate_trace(mode, 1_700_000_000_000 + i * 1000, &mut rng);
            assert!(spans.len() >= 4, "mode {mode:?} should generate multi-span trace");

            let trace_id = spans[0].trace_id.as_ref().expect("trace_id");
            let mut by_id: HashMap<&str, &IngestEvent> = HashMap::new();
            let mut roots = 0;

            for sp in &spans {
                assert_eq!(sp.trace_id.as_deref(), Some(trace_id.as_str()));
                let sid = sp.span_id.as_deref().expect("span_id");
                by_id.insert(sid, sp);
                if sp.parent_span_id.is_none() {
                    roots += 1;
                }
            }
            assert_eq!(roots, 1, "expected exactly 1 root span");

            for sp in &spans {
                if let Some(pid) = sp.parent_span_id.as_deref() {
                    let parent = by_id.get(pid).expect("parent span must exist");
                    let p_start = parent.timestamp_ms.unwrap() as f64;
                    let p_end = p_start + parent.duration_ms;
                    let c_start = sp.timestamp_ms.unwrap() as f64;
                    let c_end = c_start + sp.duration_ms;
                    assert!(
                        p_start <= c_start,
                        "parent start {p_start} > child start {c_start} in {mode:?}"
                    );
                    assert!(
                        p_end + 0.01 >= c_end,
                        "parent end {p_end} < child end {c_end} in {mode:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn test_seed_events_spans_five_minutes() {
    let now = 1_700_000_300_000i64;
    let events = generate_seed_events(1500, now);
    assert!(events.len() >= 1450 && events.len() <= 1550, "got {}", events.len());

    let min_ts = events.iter().filter_map(|e| e.timestamp_ms).min().unwrap();
    let max_ts = events.iter().filter_map(|e| e.timestamp_ms).max().unwrap();
    assert!(min_ts >= now - 305_000 && min_ts <= now - 250_000);
    assert!(max_ts <= now + 5_000 && max_ts >= now - 15_000);

    let services: HashSet<&str> = events.iter().map(|e| e.service.as_str()).collect();
    assert!(services.contains("api-gateway"));
    assert!(services.contains("checkout"));
    assert!(services.contains("postgres"));
}

#[tokio::test]
async fn test_chaos_ttl_auto_resets_to_normal() {
    let controller = ChaosController::new(1);
    assert_eq!(controller.active_mode(), ChaosMode::Normal);

    controller.set_mode(ChaosMode::SlowDb);
    let active = controller.current_state();
    assert_eq!(active.mode, ChaosMode::SlowDb);
    assert!(active.remaining_secs >= 1);

    tokio::time::sleep(Duration::from_millis(1150)).await;
    assert_eq!(controller.active_mode(), ChaosMode::Normal);
    assert_eq!(controller.current_state().remaining_secs, 0);
}

#[tokio::test]
async fn test_ingest_micro_batch_flushes_and_rate_limiter_enforces_rpm() {
    let store = Arc::new(RwLock::new(TelemetryStore::new(1000)));
    let chaos = Arc::new(ChaosController::new(60));
    let shutdown = CancellationToken::new();

    let handle = IngestPipeline::start(store.clone(), chaos, shutdown.clone());
    let mut rx = handle.subscribe();

    let ev = IngestEvent {
        timestamp_ms: None,
        trace_id: None,
        span_id: None,
        parent_span_id: None,
        service: "custom-app".into(),
        operation: "POST /test".into(),
        level: Level::Error,
        status_code: Some(500),
        duration_ms: 123.4,
        region: "us-east".into(),
        message: "boom".into(),
        attributes: Default::default(),
    };

    let first_seq = handle.submit_external(vec![ev]).await.expect("ingest succeeds");
    assert_eq!(first_seq, 1);

    let commit = tokio::time::timeout(Duration::from_millis(300), rx.recv())
        .await
        .expect("broadcast received")
        .expect("no lag");
    assert_eq!(commit.events.len(), 1);
    assert_eq!(commit.events[0].service, "custom-app");
    assert_eq!(store.read().unwrap().len(), 1);

    shutdown.cancel();

    // Rate limiter test
    let limiter = IpRateLimiter::new(2);
    let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    assert!(limiter.check(ip));
    assert!(limiter.check(ip));
    assert!(!limiter.check(ip));
}
