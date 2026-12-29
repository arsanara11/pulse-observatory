import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AggregationPanel } from "./components/AggregationPanel";
import { ChaosBar } from "./components/ChaosBar";
import { LogStream } from "./components/LogStream";
import { MetricsChart } from "./components/MetricsChart";
import { QueryBar } from "./components/QueryBar";
import { SendDataModal } from "./components/SendDataModal";
import { TraceWaterfall } from "./components/TraceWaterfall";
import { useKeyboardNav } from "./hooks/useKeyboardNav";
import { useLiveStream } from "./hooks/useLiveStream";
import {
  fetchHealth,
  fetchSchema,
  fetchTrace,
  runQuery,
  setChaosMode,
} from "./lib/api";
import { analyzePqlSync, ensurePqlWasm } from "./lib/pqlWasm";
import type {
  AggregationTable,
  ChaosMode,
  HistogramBucket,
  SchemaResponse,
  StreamStats,
  TelemetryEvent,
  TraceResponse,
  WsBatchFrame,
} from "./lib/types";

const MAX_LIVE_ROWS = 10_000;

const EMPTY_SCHEMA: SchemaResponse = {
  services: [],
  regions: [],
  levels: ["DEBUG", "INFO", "WARN", "ERROR"],
  operations: [],
  attribute_keys: [],
};

const INITIAL_STATS: StreamStats = {
  stored_events: 0,
  max_events: 250_000,
  ingest_rate_eps: 0,
  chaos: { mode: "normal", remaining_secs: 0 },
};

export function App() {
  const queryInputRef = useRef<HTMLInputElement | null>(null);
  const querySeqRef = useRef(0);
  const clockOffsetRef = useRef(0);

  const [wasmReady, setWasmReady] = useState(false);
  const [schema, setSchema] = useState<SchemaResponse>(EMPTY_SCHEMA);
  const [stats, setStats] = useState<StreamStats>(INITIAL_STATS);

  const [draftQuery, setDraftQuery] = useState("");
  const [activeQuery, setActiveQuery] = useState("");
  const [windowMs, setWindowMs] = useState(300_000);
  const [zoomRange, setZoomRange] = useState<{ from: number; to: number } | null>(
    null
  );
  const [isLive, setIsLive] = useState(true);

  const [events, setEvents] = useState<TelemetryEvent[]>([]);
  const [totalMatched, setTotalMatched] = useState(0);
  const [scannedEvents, setScannedEvents] = useState(0);
  const [rustQueryUs, setRustQueryUs] = useState(0);
  const [nextCursorSeqId, setNextCursorSeqId] = useState<number | null>(null);
  const [histogram, setHistogram] = useState<HistogramBucket[]>([]);
  const [aggregation, setAggregation] = useState<AggregationTable | null>(null);
  const [rangeBounds, setRangeBounds] = useState(() => {
    const now = Date.now();
    return { from: now - 300_000, to: now };
  });

  const [loadingQuery, setLoadingQuery] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [queryError, setQueryError] = useState<string | null>(null);
  const [chaosBusy, setChaosBusy] = useState(false);

  const [selectedIndex, setSelectedIndex] = useState(-1);
  const [openTraceId, setOpenTraceId] = useState<string | null>(null);
  const [openSpanId, setOpenSpanId] = useState<string | null>(null);
  const [traceData, setTraceData] = useState<TraceResponse | null>(null);
  const [traceLoading, setTraceLoading] = useState(false);
  const [traceError, setTraceError] = useState<string | null>(null);
  const [sendModalOpen, setSendModalOpen] = useState(false);

  // Initialize shared Rust/WASM query core on mount
  useEffect(() => {
    ensurePqlWasm()
      .then(() => setWasmReady(true))
      .catch((err) => console.error("Failed to initialize PQL WASM:", err));
  }, []);

  // Load schema and initial health stats
  useEffect(() => {
    fetchSchema()
      .then(setSchema)
      .catch(() => {});
    fetchHealth()
      .then((h) => {
        if (typeof h.server_time_ms === "number" && h.server_time_ms > 0) {
          clockOffsetRef.current = h.server_time_ms - Date.now();
        }
        setStats({
          stored_events: h.stored_events,
          max_events: h.max_events,
          ingest_rate_eps: h.ingest_rate_eps,
          chaos: h.chaos,
        });
      })
      .catch(() => {});
  }, []);

  // Synchronous 0ms Rust/WASM analysis on every keystroke
  const analysis = useMemo(
    () => analyzePqlSync(draftQuery),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [draftQuery, wasmReady]
  );

  const executeQueryNow = useCallback(
    async (
      queryText: string,
      opts?: {
        customRange?: { from: number; to: number } | null;
        winMs?: number;
        backgroundRefresh?: boolean;
      }
    ) => {
      const effectiveRange =
        opts?.customRange !== undefined ? opts.customRange : zoomRange;
      const effectiveWin = opts?.winMs ?? windowMs;
      const serverNow = Date.now() + clockOffsetRef.current;
      const from = effectiveRange ? effectiveRange.from : serverNow - effectiveWin;
      const to = effectiveRange ? effectiveRange.to : serverNow + 2_000;

      const reqSeq = ++querySeqRef.current;

      if (!opts?.backgroundRefresh) {
        setLoadingQuery(true);
        setQueryError(null);
      }

      try {
        const res = await runQuery({
          query: queryText,
          from_ms: from,
          to_ms: to,
          limit: 250,
          cursor_seq_id: null,
          buckets: 60,
        });

        // Discard stale out-of-order responses
        if (reqSeq !== querySeqRef.current) return;

        if (typeof res.server_time_ms === "number" && res.server_time_ms > 0) {
          clockOffsetRef.current = res.server_time_ms - Date.now();
        }

        setRangeBounds({ from, to });
        setHistogram(res.histogram);
        setAggregation(res.aggregation);
        setTotalMatched(res.total_matched);
        setScannedEvents(res.scanned_events);
        setRustQueryUs(res.execution_time_us);

        if (!opts?.backgroundRefresh) {
          setEvents(res.events);
          setNextCursorSeqId(res.next_cursor_seq_id);
          setSelectedIndex(-1);
        }
      } catch (err) {
        if (reqSeq !== querySeqRef.current) return;
        if (!opts?.backgroundRefresh) {
          setQueryError(err instanceof Error ? err.message : "Query failed");
        }
      } finally {
        if (!opts?.backgroundRefresh && reqSeq === querySeqRef.current) {
          setLoadingQuery(false);
        }
      }
    },
    [windowMs, zoomRange]
  );

  // Initial query on load
  useEffect(() => {
    executeQueryNow("");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Periodic live refresh of histogram & aggregations every 2s while Live
  useEffect(() => {
    if (!isLive || zoomRange !== null) return;
    const id = window.setInterval(() => {
      executeQueryNow(activeQuery, { backgroundRefresh: true });
    }, 2000);
    return () => window.clearInterval(id);
  }, [isLive, zoomRange, activeQuery, executeQueryNow]);

  // WebSocket live event stream
  const handleWsBatch = useCallback((frame: WsBatchFrame) => {
    setStats(frame.stats);
    if (frame.events.length > 0) {
      const incoming = [...frame.events].reverse(); // newest first
      setEvents((prev) => {
        const seen = new Set(prev.slice(0, 200).map((e) => e.seq_id));
        const fresh = incoming.filter((e) => !seen.has(e.seq_id));
        if (fresh.length === 0) return prev;
        const merged = [...fresh, ...prev];
        return merged.length > MAX_LIVE_ROWS
          ? merged.slice(0, MAX_LIVE_ROWS)
          : merged;
      });
      setTotalMatched((prev) => prev + frame.events.length);
    }
  }, []);

  const { connected: wsConnected } = useLiveStream({
    query: activeQuery,
    enabled: isLive && zoomRange === null,
    onBatch: handleWsBatch,
  });

  // Load trace waterfall when openTraceId changes
  useEffect(() => {
    if (!openTraceId) {
      setTraceData(null);
      setTraceError(null);
      return;
    }
    let cancelled = false;
    setTraceLoading(true);
    setTraceError(null);
    fetchTrace(openTraceId)
      .then((data) => {
        if (!cancelled) setTraceData(data);
      })
      .catch((err) => {
        if (!cancelled) {
          setTraceError(err instanceof Error ? err.message : "Trace unavailable");
          setTraceData(null);
        }
      })
      .finally(() => {
        if (!cancelled) setTraceLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [openTraceId]);

  const handleSubmitQuery = (q: string) => {
    setActiveQuery(q);
    executeQueryNow(q);
  };

  const handleWindowChange = (ms: number) => {
    setWindowMs(ms);
    setZoomRange(null);
    executeQueryNow(activeQuery, { customRange: null, winMs: ms });
  };

  const handleBrushZoom = (from: number, to: number) => {
    setIsLive(false);
    setZoomRange({ from, to });
    executeQueryNow(activeQuery, { customRange: { from, to } });
  };

  const handleReturnToLive = () => {
    setZoomRange(null);
    setIsLive(true);
    executeQueryNow(activeQuery, { customRange: null });
  };

  const handleSelectChaos = async (mode: ChaosMode) => {
    setChaosBusy(true);
    try {
      const nextChaos = await setChaosMode(mode);
      setStats((prev) => ({ ...prev, chaos: nextChaos }));
    } finally {
      setChaosBusy(false);
    }
  };

  const handleLoadMore = async () => {
    if (!nextCursorSeqId || loadingMore) return;
    setLoadingMore(true);
    try {
      const res = await runQuery({
        query: activeQuery,
        from_ms: rangeBounds.from,
        to_ms: rangeBounds.to,
        limit: 250,
        cursor_seq_id: nextCursorSeqId,
        buckets: 60,
      });
      setEvents((prev) => [...prev, ...res.events]);
      setNextCursorSeqId(res.next_cursor_seq_id);
    } finally {
      setLoadingMore(false);
    }
  };

  const handleSelectRow = (index: number, ev: TelemetryEvent) => {
    setSelectedIndex(index);
    setOpenTraceId(ev.trace_id);
    setOpenSpanId(ev.span_id);
  };

  useKeyboardNav({
    rowCount: events.length,
    selectedIndex,
    onSelectIndex: (next) => {
      setSelectedIndex(next);
      if (openTraceId && events[next]) {
        setOpenTraceId(events[next].trace_id);
        setOpenSpanId(events[next].span_id);
      }
    },
    onOpenSelected: () => {
      if (selectedIndex >= 0 && events[selectedIndex]) {
        setOpenTraceId(events[selectedIndex].trace_id);
        setOpenSpanId(events[selectedIndex].span_id);
      }
    },
    onToggleLive: () => {
      if (zoomRange) {
        handleReturnToLive();
      } else {
        setIsLive((prev) => !prev);
      }
    },
    onFocusQuery: () => queryInputRef.current?.focus(),
    onEscape: () => {
      if (sendModalOpen) {
        setSendModalOpen(false);
      } else if (openTraceId) {
        setOpenTraceId(null);
      }
    },
  });

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[#080A0F] text-slate-100">
      <QueryBar
        inputRef={queryInputRef}
        draftQuery={draftQuery}
        onDraftChange={setDraftQuery}
        onSubmitQuery={handleSubmitQuery}
        analysis={analysis}
        schema={schema}
        windowMs={windowMs}
        onWindowChange={handleWindowChange}
        isLive={isLive}
        onToggleLive={() => {
          if (zoomRange) {
            handleReturnToLive();
          } else {
            setIsLive((prev) => !prev);
          }
        }}
        onOpenSendModal={() => setSendModalOpen(true)}
        loading={loadingQuery}
        wasmReady={wasmReady}
      />

      <ChaosBar
        stats={stats}
        rustQueryUs={rustQueryUs}
        scannedEvents={scannedEvents}
        wasmParseUs={analysis.parse_time_us}
        wsConnected={wsConnected}
        onSelectChaos={handleSelectChaos}
        chaosBusy={chaosBusy}
      />

      {queryError && (
        <div className="border-b border-rose-500/40 bg-rose-950/50 px-3.5 py-1.5 font-mono text-xs text-rose-200">
          {queryError}
        </div>
      )}

      <MetricsChart
        buckets={histogram}
        fromMs={rangeBounds.from}
        toMs={rangeBounds.to}
        isZoomed={zoomRange !== null}
        onBrushZoom={handleBrushZoom}
        onReturnToLive={handleReturnToLive}
      />

      {aggregation && aggregation.rows.length > 0 && (
        <AggregationPanel aggregation={aggregation} />
      )}

      <main className="flex min-h-0 flex-1 overflow-hidden">
        <LogStream
          events={events}
          totalMatched={totalMatched}
          selectedIndex={selectedIndex}
          onSelectRow={handleSelectRow}
          hasMore={nextCursorSeqId !== null}
          loadingMore={loadingMore}
          onLoadMore={handleLoadMore}
          isLive={isLive}
        />

        {openTraceId && (
          <TraceWaterfall
            trace={traceData}
            loading={traceLoading}
            error={traceError}
            activeSpanId={openSpanId}
            onClose={() => setOpenTraceId(null)}
          />
        )}
      </main>

      {sendModalOpen && (
        <SendDataModal
          onClose={() => setSendModalOpen(false)}
          onFilterCustomApp={() => {
            const q = "service:my-custom-app";
            setDraftQuery(q);
            setActiveQuery(q);
            fetchSchema().then(setSchema).catch(() => {});
            executeQueryNow(q);
          }}
        />
      )}
    </div>
  );
}
