export type Level = "DEBUG" | "INFO" | "WARN" | "ERROR";

export type AttrValue = string | number | boolean;

export interface TelemetryEvent {
  seq_id: number;
  timestamp_ms: number;
  trace_id: string;
  span_id: string;
  parent_span_id: string | null;
  service: string;
  operation: string;
  level: Level;
  status_code: number | null;
  duration_ms: number;
  region: string;
  message: string;
  attributes: Record<string, AttrValue>;
}

export interface HistogramBucket {
  bucket_start_ms: number;
  count: number;
  error_count: number;
  p50: number;
  p95: number;
  p99: number;
}

export interface AggregationTable {
  columns: string[];
  rows: (string | number)[][];
}

export interface QueryRequest {
  query: string;
  from_ms: number;
  to_ms: number;
  limit?: number;
  cursor_seq_id?: number | null;
  buckets?: number;
}

export interface QueryResponse {
  events: TelemetryEvent[];
  next_cursor_seq_id: number | null;
  total_matched: number;
  scanned_events: number;
  execution_time_us: number;
  server_time_ms: number;
  histogram: HistogramBucket[];
  aggregation: AggregationTable | null;
}

export interface TraceSpanNode extends TelemetryEvent {
  depth: number;
  offset_ms: number;
  self_time_ms: number;
}

export interface TraceResponse {
  trace_id: string;
  root_start_ms: number;
  total_duration_ms: number;
  span_count: number;
  error_count: number;
  spans: TraceSpanNode[];
}

export interface SchemaResponse {
  services: string[];
  regions: string[];
  levels: string[];
  operations: string[];
  attribute_keys: string[];
}

export type ChaosMode =
  | "normal"
  | "slow_db"
  | "payment_5xx"
  | "cascading_failure"
  | "traffic_surge";

export interface ChaosState {
  mode: ChaosMode;
  remaining_secs: number;
}

export interface HealthResponse {
  status: string;
  uptime_secs: number;
  server_time_ms: number;
  stored_events: number;
  max_events: number;
  ingest_rate_eps: number;
  chaos: ChaosState;
}

export interface StreamStats {
  stored_events: number;
  max_events: number;
  ingest_rate_eps: number;
  chaos: ChaosState;
}

export interface WsBatchFrame {
  type: "batch";
  events: TelemetryEvent[];
  dropped_in_frame: number;
  stats: StreamStats;
}

export type TokenKind =
  | "field"
  | "operator"
  | "value"
  | "keyword"
  | "pipe"
  | "func"
  | "string"
  | "number"
  | "error";

export interface TokenSpan {
  start: number;
  end: number;
  kind: TokenKind;
}

export interface Diagnostic {
  start: number;
  end: number;
  message: string;
}

export interface AnalysisOutput {
  tokens: TokenSpan[];
  diagnostics: Diagnostic[];
  has_pipeline: boolean;
  parse_time_us: number;
}

export interface Suggestion {
  label: string;
  insert_text: string;
  kind: "field" | "operator" | "value" | "function" | "keyword";
  detail: string;
  replace_start: number;
  replace_end: number;
}
