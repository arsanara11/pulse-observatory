import { describe, expect, it } from "vitest";
import { computeTraceLayout } from "../traceTree";
import type { TraceResponse } from "../types";

describe("computeTraceLayout", () => {
  it("computes proportional timeline offsets, widths, and preserves orphan roots", () => {
    const trace: TraceResponse = {
      trace_id: "abc123",
      root_start_ms: 1000,
      total_duration_ms: 200,
      span_count: 3,
      error_count: 1,
      spans: [
        {
          seq_id: 1,
          timestamp_ms: 1000,
          trace_id: "abc123",
          span_id: "root",
          parent_span_id: null,
          service: "api-gateway",
          operation: "POST /checkout",
          level: "INFO",
          status_code: 200,
          duration_ms: 200,
          region: "us-east",
          message: "ok",
          attributes: {},
          depth: 0,
          offset_ms: 0,
          self_time_ms: 50,
        },
        {
          seq_id: 2,
          timestamp_ms: 1050,
          trace_id: "abc123",
          span_id: "child",
          parent_span_id: "root",
          service: "postgres",
          operation: "SELECT orders",
          level: "ERROR",
          status_code: 504,
          duration_ms: 150,
          region: "us-east",
          message: "timeout",
          attributes: {},
          depth: 1,
          offset_ms: 50,
          self_time_ms: 150,
        },
        {
          seq_id: 3,
          timestamp_ms: 1100,
          trace_id: "abc123",
          span_id: "orphan",
          parent_span_id: "missing_parent",
          service: "payment",
          operation: "charge_card",
          level: "WARN",
          status_code: 200,
          duration_ms: 10,
          region: "us-east",
          message: "slow",
          attributes: {},
          depth: 0,
          offset_ms: 100,
          self_time_ms: 10,
        },
      ],
    };

    const rows = computeTraceLayout(trace);
    expect(rows).toHaveLength(3);
    expect(rows[0].offsetPct).toBeCloseTo(0, 2);
    expect(rows[0].widthPct).toBeCloseTo(100, 2);
    expect(rows[1].offsetPct).toBeCloseTo(25, 2);
    expect(rows[1].widthPct).toBeCloseTo(75, 2);
    expect(rows[1].isError).toBe(true);
    expect(rows[2].depth).toBe(0);
    expect(rows[2].offsetPct).toBeCloseTo(50, 2);
    expect(rows[2].widthPct).toBeCloseTo(5, 2);
  });
});
