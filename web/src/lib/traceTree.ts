import type { TraceResponse, TraceSpanNode } from "./types";

export interface TraceLayoutRow extends TraceSpanNode {
  offsetPct: number;
  widthPct: number;
  isError: boolean;
}

export function computeTraceLayout(trace: TraceResponse): TraceLayoutRow[] {
  const total = Math.max(0.01, trace.total_duration_ms);
  return trace.spans.map((span) => {
    const offsetPct = Math.max(0, Math.min(100, (span.offset_ms / total) * 100));
    const rawWidthPct = (Math.max(0, span.duration_ms) / total) * 100;
    const widthPct = Math.max(0, Math.min(100 - offsetPct, rawWidthPct));
    const isError =
      span.level === "ERROR" ||
      (span.status_code !== null && span.status_code >= 500);
    return {
      ...span,
      offsetPct,
      widthPct,
      isError,
    };
  });
}
