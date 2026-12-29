use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use pulse_query::{parse_query, CompiledQuery, Diagnostic, EventView};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Semaphore};
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::ingest::{IngestError, IngestHandle, IpRateLimiter, StreamStats};
use crate::model::{
    AttrValue, ChaosMode, ErrorBody, HealthResponse, IngestEvent, Level, QueryRequest,
    TelemetryEvent,
};
use crate::query_runner::{assemble_trace, execute_query, QueryExecError};
use crate::simulator::ChaosController;
use crate::store::{current_unix_ms, TelemetryStore};

const MAX_INGEST_BODY_BYTES: usize = 1024 * 1024;
const MAX_INGEST_EVENTS: usize = 500;
const WS_FLUSH_INTERVAL_MS: u64 = 200;
const WS_MAX_EVENTS_PER_FRAME: usize = 100;
const WS_SEND_TIMEOUT_SECS: u64 = 5;
const WS_MAX_CONNECTIONS: usize = 128;

impl EventView for TelemetryEvent {
    fn field_str(&self, name: &str) -> Option<&str> {
        match name {
            "service" => Some(&self.service),
            "operation" => Some(&self.operation),
            "region" => Some(&self.region),
            "level" => Some(self.level.as_str()),
            "message" => Some(&self.message),
            "trace_id" => Some(&self.trace_id),
            "span_id" => Some(&self.span_id),
            _ => None,
        }
    }

    fn field_num(&self, name: &str) -> Option<f64> {
        match name {
            "duration_ms" => Some(self.duration_ms),
            "status_code" => self.status_code.map(f64::from),
            "timestamp_ms" => Some(self.timestamp_ms as f64),
            "seq_id" => Some(self.seq_id as f64),
            _ => None,
        }
    }

    fn attr_str(&self, key: &str) -> Option<String> {
        self.attributes.get(key).map(AttrValue::as_string)
    }

    fn attr_num(&self, key: &str) -> Option<f64> {
        self.attributes.get(key).and_then(AttrValue::as_num)
    }

    fn is_error(&self) -> bool {
        self.level == Level::Error || self.status_code.is_some_and(|c| c >= 500)
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<RwLock<TelemetryStore>>,
    pub ingest: IngestHandle,
    pub chaos: Arc<ChaosController>,
    pub ingest_limiter: Arc<IpRateLimiter>,
    pub chaos_limiter: Arc<IpRateLimiter>,
    pub shutdown: CancellationToken,
    pub trust_proxy: bool,
    pub ws_semaphore: Arc<Semaphore>,
    pub started_at: Instant,
}

impl AppState {
    pub fn new(
        store: Arc<RwLock<TelemetryStore>>,
        ingest: IngestHandle,
        chaos: Arc<ChaosController>,
        ingest_limiter: Arc<IpRateLimiter>,
        chaos_limiter: Arc<IpRateLimiter>,
        shutdown: CancellationToken,
        trust_proxy: bool,
    ) -> Self {
        Self {
            store,
            ingest,
            chaos,
            ingest_limiter,
            chaos_limiter,
            shutdown,
            trust_proxy,
            ws_semaphore: Arc::new(Semaphore::new(WS_MAX_CONNECTIONS)),
            started_at: Instant::now(),
        }
    }
}

pub fn build_router(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let ingest_route = Router::new()
        .route("/api/v1/ingest", post(post_ingest))
        .layer(DefaultBodyLimit::max(MAX_INGEST_BODY_BYTES));

    let api = Router::new()
        .route("/api/v1/health", get(get_health))
        .route("/api/v1/schema", get(get_schema))
        .route("/api/v1/query", post(post_query))
        .route("/api/v1/traces/{trace_id}", get(get_trace))
        .route("/api/v1/chaos", post(post_chaos))
        .route("/api/v1/stream", get(get_stream))
        .merge(ingest_route)
        .with_state(state)
        .layer(CorsLayer::permissive());

    if let Some(dir) = static_dir {
        if dir.exists() {
            let index = dir.join("index.html");
            return api.fallback_service(ServeDir::new(dir).not_found_service(ServeFile::new(index)));
        }
    }

    api
}

async fn get_health(State(state): State<AppState>) -> Json<HealthResponse> {
    let (stored_events, max_events) = {
        let guard = state.store.read().unwrap();
        (guard.len(), guard.capacity())
    };
    Json(HealthResponse {
        status: "ok".into(),
        uptime_secs: state.started_at.elapsed().as_secs(),
        server_time_ms: current_unix_ms(),
        stored_events,
        max_events,
        ingest_rate_eps: state.ingest.ingest_rate_eps(),
        chaos: state.chaos.current_state(),
    })
}

async fn get_schema(State(state): State<AppState>) -> impl IntoResponse {
    let schema = state.store.read().unwrap().schema();
    Json(schema)
}

async fn post_query(
    State(state): State<AppState>,
    Json(req): Json<QueryRequest>,
) -> Response {
    let result = {
        let guard = state.store.read().unwrap();
        execute_query(&guard, &req)
    };

    match result {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(QueryExecError::InvalidQuery {
            message,
            diagnostics,
        }) => (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: message,
                diagnostics,
            }),
        )
            .into_response(),
    }
}

async fn get_trace(
    State(state): State<AppState>,
    Path(trace_id): Path<String>,
) -> Response {
    let events = {
        let guard = state.store.read().unwrap();
        guard.get_trace_events(&trace_id)
    };

    if events.is_empty() {
        return (
            StatusCode::NOT_FOUND,
            Json(ErrorBody {
                error: format!("Trace `{trace_id}` not found or evicted"),
                diagnostics: Vec::new(),
            }),
        )
            .into_response();
    }

    let trace = assemble_trace(&trace_id, events);
    (StatusCode::OK, Json(trace)).into_response()
}

#[derive(Serialize)]
struct IngestAccepted {
    accepted: usize,
    first_seq_id: u64,
}

async fn post_ingest(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(events): Json<Vec<IngestEvent>>,
) -> Response {
    let ip = extract_client_ip(&headers, &extensions, state.trust_proxy);
    if !state.ingest_limiter.check(ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(ErrorBody {
                error: "Ingest rate limit exceeded".into(),
                diagnostics: Vec::new(),
            }),
        )
            .into_response();
    }

    if events.is_empty() || events.len() > MAX_INGEST_EVENTS {
        return (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: format!("Ingest batch must contain between 1 and {MAX_INGEST_EVENTS} events"),
                diagnostics: Vec::new(),
            }),
        )
            .into_response();
    }

    let accepted = events.len();
    match state.ingest.submit_external(events).await {
        Ok(first_seq_id) => (
            StatusCode::ACCEPTED,
            Json(IngestAccepted {
                accepted,
                first_seq_id,
            }),
        )
            .into_response(),
        Err(IngestError::QueueFull) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(ErrorBody {
                error: "Ingest queue saturated; retry shortly".into(),
                diagnostics: Vec::new(),
            }),
        )
            .into_response(),
        Err(IngestError::ChannelClosed) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorBody {
                error: "Server shutting down".into(),
                diagnostics: Vec::new(),
            }),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct ChaosRequest {
    mode: ChaosMode,
}

async fn post_chaos(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(req): Json<ChaosRequest>,
) -> Response {
    let ip = extract_client_ip(&headers, &extensions, state.trust_proxy);
    if !state.chaos_limiter.check(ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(ErrorBody {
                error: "Chaos control rate limit exceeded".into(),
                diagnostics: Vec::new(),
            }),
        )
            .into_response();
    }

    state.chaos.set_mode(req.mode);
    state.ingest.broadcast_chaos_update();
    let current = state.chaos.current_state();
    (StatusCode::OK, Json(current)).into_response()
}

#[derive(Deserialize)]
struct StreamParams {
    #[serde(default)]
    q: String,
}

#[derive(Serialize)]
struct WsBatchFrame {
    #[serde(rename = "type")]
    frame_type: &'static str,
    events: Vec<TelemetryEvent>,
    dropped_in_frame: usize,
    stats: StreamStats,
}

async fn get_stream(
    State(state): State<AppState>,
    Query(params): Query<StreamParams>,
    ws: WebSocketUpgrade,
) -> Response {
    let Ok(permit) = state.ws_semaphore.clone().try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorBody {
                error: "Maximum concurrent WebSocket stream connections reached".into(),
                diagnostics: Vec::new(),
            }),
        )
            .into_response();
    };

    let parsed = parse_query(&params.q);
    if !parsed.diagnostics.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: parsed
                    .diagnostics
                    .first()
                    .map(|d| d.message.clone())
                    .unwrap_or_else(|| "Invalid query".into()),
                diagnostics: parsed.diagnostics,
            }),
        )
            .into_response();
    }

    let compiled = match parsed.query.as_ref().map(CompiledQuery::compile) {
        Some(Ok(c)) => c,
        Some(Err(err)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorBody {
                    error: err.0.clone(),
                    diagnostics: vec![Diagnostic {
                        start_utf16: 0,
                        end_utf16: params.q.encode_utf16().count(),
                        message: err.0,
                    }],
                }),
            )
                .into_response();
        }
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorBody {
                    error: "Failed to parse query".into(),
                    diagnostics: Vec::new(),
                }),
            )
                .into_response();
        }
    };

    ws.on_upgrade(move |socket| async move {
        let _permit = permit;
        handle_ws_stream(socket, state, compiled).await;
    })
}

async fn handle_ws_stream(mut socket: WebSocket, state: AppState, compiled: CompiledQuery) {
    let mut rx = state.ingest.subscribe();
    let mut flush_tick = tokio::time::interval(Duration::from_millis(WS_FLUSH_INTERVAL_MS));
    let mut pending: VecDeque<TelemetryEvent> = VecDeque::with_capacity(WS_MAX_EVENTS_PER_FRAME);
    let mut dropped_in_frame: usize = 0;
    let mut latest_stats: Option<StreamStats> = None;

    loop {
        tokio::select! {
            _ = state.shutdown.cancelled() => {
                let _ = tokio::time::timeout(Duration::from_secs(1), socket.send(Message::Close(None))).await;
                break;
            }
            recv = rx.recv() => {
                match recv {
                    Ok(commit) => {
                        latest_stats = Some(commit.stats);
                        for ev in commit.events.iter() {
                            if compiled.matches(ev) {
                                // Retain newest WS_MAX_EVENTS_PER_FRAME events, dropping oldest first
                                if pending.len() >= WS_MAX_EVENTS_PER_FRAME {
                                    pending.pop_front();
                                    dropped_in_frame += 1;
                                }
                                pending.push_back(ev.clone());
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped_batches)) => {
                        dropped_in_frame = dropped_in_frame.saturating_add(skipped_batches as usize);
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = flush_tick.tick() => {
                let stats = match latest_stats.take() {
                    Some(s) => s,
                    None if !pending.is_empty() || dropped_in_frame > 0 => current_stats(&state),
                    None => continue,
                };
                let events: Vec<TelemetryEvent> = pending.drain(..).collect();
                let dropped = std::mem::take(&mut dropped_in_frame);
                let frame = WsBatchFrame {
                    frame_type: "batch",
                    events,
                    dropped_in_frame: dropped,
                    stats,
                };
                if let Ok(json) = serde_json::to_string(&frame) {
                    let send_res = tokio::time::timeout(
                        Duration::from_secs(WS_SEND_TIMEOUT_SECS),
                        socket.send(Message::Text(json.into())),
                    )
                    .await;
                    if !matches!(send_res, Ok(Ok(()))) {
                        break;
                    }
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        let pong_res = tokio::time::timeout(
                            Duration::from_secs(WS_SEND_TIMEOUT_SECS),
                            socket.send(Message::Pong(payload)),
                        )
                        .await;
                        if !matches!(pong_res, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}

fn current_stats(state: &AppState) -> StreamStats {
    let (stored_events, max_events) = {
        let guard = state.store.read().unwrap();
        (guard.len(), guard.capacity())
    };
    StreamStats {
        stored_events,
        max_events,
        ingest_rate_eps: state.ingest.ingest_rate_eps(),
        chaos: state.chaos.current_state(),
    }
}

fn extract_client_ip(headers: &HeaderMap, extensions: &Extensions, trust_proxy: bool) -> IpAddr {
    if trust_proxy {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            // Take the rightmost proxy-appended entry rather than client-spoofable leftmost entry
            if let Some(last) = xff.rsplit(',').find(|s| !s.trim().is_empty()) {
                if let Ok(ip) = last.trim().parse::<IpAddr>() {
                    return ip;
                }
            }
        }
    }
    if let Some(ConnectInfo(addr)) = extensions.get::<ConnectInfo<SocketAddr>>() {
        return addr.ip();
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}
