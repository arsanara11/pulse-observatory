use std::collections::BTreeMap;

use pulse_query::{AggregationTable, Diagnostic};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(&self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AttrValue {
    Bool(bool),
    Num(f64),
    Str(String),
}

impl AttrValue {
    pub fn as_string(&self) -> String {
        match self {
            AttrValue::Bool(b) => b.to_string(),
            AttrValue::Num(n) => n.to_string(),
            AttrValue::Str(s) => s.clone(),
        }
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            AttrValue::Num(n) => Some(*n),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub seq_id: u64,
    pub timestamp_ms: i64,
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub service: String,
    pub operation: String,
    pub level: Level,
    pub status_code: Option<u16>,
    pub duration_ms: f64,
    pub region: String,
    pub message: String,
    pub attributes: BTreeMap<String, AttrValue>,
}

fn default_operation() -> String {
    "log".to_string()
}

fn default_region() -> String {
    "us-east".to_string()
}

fn default_level() -> Level {
    Level::Info
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IngestEvent {
    #[serde(default)]
    pub timestamp_ms: Option<i64>,
    #[serde(default)]
    pub trace_id: Option<String>,
    #[serde(default)]
    pub span_id: Option<String>,
    #[serde(default)]
    pub parent_span_id: Option<String>,
    pub service: String,
    #[serde(default = "default_operation")]
    pub operation: String,
    #[serde(default = "default_level")]
    pub level: Level,
    #[serde(default)]
    pub status_code: Option<u16>,
    #[serde(default)]
    pub duration_ms: f64,
    #[serde(default = "default_region")]
    pub region: String,
    pub message: String,
    #[serde(default)]
    pub attributes: BTreeMap<String, AttrValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRequest {
    #[serde(default)]
    pub query: String,
    pub from_ms: i64,
    pub to_ms: i64,
    pub limit: Option<usize>,
    pub cursor_seq_id: Option<u64>,
    pub buckets: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistogramBucket {
    pub bucket_start_ms: i64,
    pub count: u64,
    pub error_count: u64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryResponse {
    pub events: Vec<TelemetryEvent>,
    pub next_cursor_seq_id: Option<u64>,
    pub total_matched: u64,
    pub scanned_events: u64,
    pub execution_time_us: u64,
    pub server_time_ms: i64,
    pub histogram: Vec<HistogramBucket>,
    pub aggregation: Option<AggregationTable>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceSpanNode {
    #[serde(flatten)]
    pub event: TelemetryEvent,
    pub depth: usize,
    pub offset_ms: f64,
    pub self_time_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceResponse {
    pub trace_id: String,
    pub root_start_ms: i64,
    pub total_duration_ms: f64,
    pub span_count: usize,
    pub error_count: usize,
    pub spans: Vec<TraceSpanNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaResponse {
    pub services: Vec<String>,
    pub regions: Vec<String>,
    pub levels: Vec<String>,
    pub operations: Vec<String>,
    pub attribute_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChaosMode {
    Normal,
    SlowDb,
    Payment5xx,
    CascadingFailure,
    TrafficSurge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChaosState {
    pub mode: ChaosMode,
    pub remaining_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub uptime_secs: u64,
    pub server_time_ms: i64,
    pub stored_events: usize,
    pub max_events: usize,
    pub ingest_rate_eps: f64,
    pub chaos: ChaosState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub diagnostics: Vec<Diagnostic>,
}
