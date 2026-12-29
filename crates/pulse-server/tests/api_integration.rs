use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use pulse_server::ingest::{IngestPipeline, IpRateLimiter};
use pulse_server::model::{HealthResponse, QueryResponse, SchemaResponse, TraceResponse};
use pulse_server::routes::{build_router, AppState};
use pulse_server::simulator::{generate_seed_events, ChaosController};
use pulse_server::store::{current_unix_ms, TelemetryStore};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

fn test_state_with_proxy(ingest_rpm: u32, trust_proxy: bool) -> (AppState, CancellationToken) {
    let mut store = TelemetryStore::new(50_000);
    let now = current_unix_ms();
    store.append_batch(generate_seed_events(300, now));
    let store = Arc::new(RwLock::new(store));
    let chaos = Arc::new(ChaosController::new(60));
    let shutdown = CancellationToken::new();
    let ingest = IngestPipeline::start(store.clone(), chaos.clone(), shutdown.clone());
    let state = AppState::new(
        store,
        ingest,
        chaos,
        Arc::new(IpRateLimiter::new(ingest_rpm)),
        Arc::new(IpRateLimiter::new(30)),
        shutdown.clone(),
        trust_proxy,
    );
    (state, shutdown)
}

fn test_state(ingest_rpm: u32) -> (AppState, CancellationToken) {
    test_state_with_proxy(ingest_rpm, false)
}

#[tokio::test]
async fn test_health_schema_query_and_trace_endpoints() {
    let (state, shutdown) = test_state(120);
    let app = build_router(state, None);

    // 1. Health
    let res = app
        .clone()
        .oneshot(Request::get("/api/v1/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let health: HealthResponse = serde_json::from_slice(&body).unwrap();
    assert_eq!(health.status, "ok");
    assert!(health.stored_events >= 250);

    // 2. Schema
    let res = app
        .clone()
        .oneshot(Request::get("/api/v1/schema").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let schema: SchemaResponse = serde_json::from_slice(&body).unwrap();
    assert!(schema.services.contains(&"checkout".to_string()));

    // 3. Valid Query
    let now = current_unix_ms();
    let q_req = serde_json::json!({
        "query": "service:checkout | count(), p95(duration_ms) by region",
        "from_ms": now - 360_000,
        "to_ms": now + 10_000,
        "limit": 20,
        "buckets": 30
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/query")
                .header("content-type", "application/json")
                .body(Body::from(q_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let q_res: QueryResponse = serde_json::from_slice(&body).unwrap();
    assert!(q_res.total_matched > 0);
    assert_eq!(q_res.histogram.len(), 30);
    assert!(q_res.aggregation.is_some());

    // 4. Invalid PQL -> 400
    let bad_req = serde_json::json!({
        "query": "duration_ms >",
        "from_ms": now - 60_000,
        "to_ms": now
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/query")
                .header("content-type", "application/json")
                .body(Body::from(bad_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 5. Trace lookup (found + 404)
    let trace_id = q_res.events[0].trace_id.clone();
    let res = app
        .clone()
        .oneshot(
            Request::get(format!("/api/v1/traces/{trace_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let trace: TraceResponse = serde_json::from_slice(&body).unwrap();
    assert!(trace.span_count >= 4);

    let res_missing = app
        .oneshot(
            Request::get("/api/v1/traces/does_not_exist_1234")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_missing.status(), StatusCode::NOT_FOUND);

    shutdown.cancel();
}

#[tokio::test]
async fn test_ingest_validation_limits_and_queryability() {
    let (state, shutdown) = test_state_with_proxy(2, true); // 2 RPM limit with trusted proxy XFF
    let app = build_router(state, None);

    // Empty array -> 400 (from IP 10.1.1.1)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "10.1.1.1")
                .body(Body::from("[]"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Over 1MB body -> 413
    let huge = format!(r#"[{{"service":"big","level":"INFO","message":"{}"}}]"#, "x".repeat(1_100_000));
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "10.1.1.1")
                .body(Body::from(huge))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Valid minimal event from IP 10.2.2.2 -> 202 Accepted (consumes quota #1 of 2)
    let payload = serde_json::json!([{
        "service": "my-custom-app",
        "level": "ERROR",
        "operation": "POST /orders",
        "duration_ms": 512.4,
        "status_code": 500,
        "message": "Upstream timeout",
        "attributes": { "env": "demo" }
    }]);
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "10.2.2.2")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);

    // Immediately queryable
    let now = current_unix_ms();
    let q_req = serde_json::json!({
        "query": "service:my-custom-app",
        "from_ms": now - 60_000,
        "to_ms": now + 60_000
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/query")
                .header("content-type", "application/json")
                .body(Body::from(q_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let q_res: QueryResponse = serde_json::from_slice(&body).unwrap();
    assert_eq!(q_res.total_matched, 1);

    // Second request from 10.2.2.2 OK (quota #2 of 2), third -> 429
    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "10.2.2.2")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::ACCEPTED);

    let res3 = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "10.2.2.2")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res3.status(), StatusCode::TOO_MANY_REQUESTS);

    shutdown.cancel();
}

#[tokio::test]
async fn test_chaos_endpoint_updates_health() {
    let (state, shutdown) = test_state(120);
    let app = build_router(state, None);

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/chaos")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"mode":"slow_db"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .oneshot(Request::get("/api/v1/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let health: HealthResponse = serde_json::from_slice(&body).unwrap();
    assert_eq!(format!("{:?}", health.chaos.mode), "SlowDb");
    assert!(health.chaos.remaining_secs > 0);

    shutdown.cancel();
}

#[tokio::test]
async fn test_ws_rejects_invalid_and_overlong_query_and_streams_batches() {
    let (state, shutdown) = test_state(120);
    let ingest = state.ingest.clone();
    let app = build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_shutdown = shutdown.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { server_shutdown.cancelled().await })
            .await
            .unwrap();
    });

    // Invalid PQL rejected before WS upgrade
    let bad_url = format!("ws://{addr}/api/v1/stream?q=duration_ms%20%3E");
    assert!(tokio_tungstenite::connect_async(&bad_url).await.is_err());

    // Overlong query rejected
    let long_url = format!("ws://{addr}/api/v1/stream?q={}", "a".repeat(1025));
    assert!(tokio_tungstenite::connect_async(&long_url).await.is_err());

    // Valid WS stream with >100 matching events caps frame at 100 and reports dropped_in_frame
    let ok_url = format!("ws://{addr}/api/v1/stream?q=service:ws-test");
    let (mut ws, _) = tokio_tungstenite::connect_async(&ok_url)
        .await
        .expect("ws connects");

    let events: Vec<pulse_server::model::IngestEvent> = (0..150)
        .map(|i| pulse_server::model::IngestEvent {
            timestamp_ms: None,
            trace_id: None,
            span_id: None,
            parent_span_id: None,
            service: "ws-test".into(),
            operation: "op".into(),
            level: pulse_server::model::Level::Info,
            status_code: Some(200),
            duration_ms: i as f64,
            region: "us-east".into(),
            message: format!("msg {i}"),
            attributes: Default::default(),
        })
        .collect();
    ingest.submit_external(events).await.unwrap();

    let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("received frame")
        .expect("stream item")
        .expect("ws ok");
    let text = msg.into_text().unwrap();
    let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(frame["type"], "batch");
    assert_eq!(frame["events"].as_array().unwrap().len(), 100);
    assert_eq!(frame["dropped_in_frame"].as_u64().unwrap(), 50);

    shutdown.cancel();
}

#[tokio::test]
async fn test_xff_ignored_when_trust_proxy_disabled_and_ws_closes_on_shutdown() {
    let (state, shutdown) = test_state(1); // 1 RPM; trust_proxy=false by default
    let app = build_router(state.clone(), None);

    let payload = serde_json::json!([{
        "service": "spoof-test",
        "level": "INFO",
        "message": "ping"
    }]);

    // Two requests with different forged X-Forwarded-For headers must share the same fallback IP bucket when trust_proxy=false
    let r1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "1.1.1.1")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::ACCEPTED);

    let r2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "2.2.2.2")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r2.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "forged X-Forwarded-For must not bypass rate limit when trust_proxy=false"
    );

    // WS handler must close promptly when shutdown CancellationToken fires
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_shutdown = shutdown.clone();
    let server_task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { server_shutdown.cancelled().await })
            .await
            .unwrap();
    });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/stream?q="))
        .await
        .unwrap();
    shutdown.cancel();

    // Expect server task to exit cleanly within 2 seconds (no WS hang)
    tokio::time::timeout(Duration::from_secs(2), server_task)
        .await
        .expect("server must not hang on shutdown with active WS client")
        .unwrap();
    let _ = ws.close(None).await;
}
