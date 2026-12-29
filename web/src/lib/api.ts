import type {
  ChaosMode,
  ChaosState,
  HealthResponse,
  QueryRequest,
  QueryResponse,
  SchemaResponse,
  TraceResponse,
} from "./types";

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

async function fetchJson<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init);
  if (!res.ok) {
    let msg = `HTTP ${res.status}`;
    try {
      const body = await res.json();
      if (body?.error) msg = body.error;
    } catch {
      // ignore non-json error body
    }
    throw new ApiError(res.status, msg);
  }
  return (await res.json()) as T;
}

export function fetchHealth(): Promise<HealthResponse> {
  return fetchJson<HealthResponse>("/api/v1/health");
}

export function fetchSchema(): Promise<SchemaResponse> {
  return fetchJson<SchemaResponse>("/api/v1/schema");
}

export function runQuery(req: QueryRequest): Promise<QueryResponse> {
  return fetchJson<QueryResponse>("/api/v1/query", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
}

export function fetchTrace(traceId: string): Promise<TraceResponse> {
  return fetchJson<TraceResponse>(`/api/v1/traces/${encodeURIComponent(traceId)}`);
}

export function setChaosMode(mode: ChaosMode): Promise<ChaosState> {
  return fetchJson<ChaosState>("/api/v1/chaos", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ mode }),
  });
}

export function ingestEvents(
  events: Array<{
    service: string;
    level: string;
    operation: string;
    duration_ms: number;
    status_code?: number;
    region?: string;
    message: string;
    attributes?: Record<string, string | number | boolean>;
  }>
): Promise<{ accepted: number; first_seq_id: number }> {
  return fetchJson("/api/v1/ingest", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(events),
  });
}

export function buildStreamWsUrl(query: string): string {
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  const encoded = encodeURIComponent(query);
  return `${proto}//${window.location.host}/api/v1/stream?q=${encoded}`;
}
