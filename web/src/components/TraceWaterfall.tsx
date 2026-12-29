import { useEffect, useMemo, useState } from "react";
import { AlertTriangle, Clock, GitBranch, Layers, X } from "lucide-react";
import { formatDuration, formatTimestamp, serviceColor } from "../lib/format";
import { computeTraceLayout } from "../lib/traceTree";
import type { TraceResponse } from "../lib/types";

interface TraceWaterfallProps {
  trace: TraceResponse | null;
  loading: boolean;
  error: string | null;
  activeSpanId: string | null;
  onClose: () => void;
}

export function TraceWaterfall({
  trace,
  loading,
  error,
  activeSpanId,
  onClose,
}: TraceWaterfallProps) {
  const rows = useMemo(() => (trace ? computeTraceLayout(trace) : []), [trace]);
  const [selectedSpanId, setSelectedSpanId] = useState<string | null>(activeSpanId);

  useEffect(() => {
    setSelectedSpanId(activeSpanId ?? rows[0]?.span_id ?? null);
  }, [activeSpanId, trace?.trace_id, rows]);

  const selectedSpan =
    rows.find((r) => r.span_id === selectedSpanId) ?? rows[0] ?? null;

  return (
    <aside className="flex w-[46%] min-w-[420px] max-w-[680px] shrink-0 flex-col border-l border-[#1F2738] bg-[#0B0F17]">
      {/* Drawer Header */}
      <div className="flex items-center justify-between border-b border-[#1F2738] bg-[#0E121B] px-3.5 py-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <GitBranch className="h-3.5 w-3.5 text-sky-400" />
            <span className="text-xs font-semibold text-slate-100">
              Distributed Trace Waterfall
            </span>
            {trace && (
              <span className="truncate rounded border border-[#243044] bg-[#080A0F] px-1.5 py-0.5 font-mono text-[10px] text-sky-300">
                {trace.trace_id}
              </span>
            )}
          </div>
          {trace && (
            <div className="mt-1 flex items-center gap-3 font-mono text-[11px] text-slate-400 tabular-nums">
              <span className="flex items-center gap-1">
                <Clock className="h-3 w-3 text-slate-500" />
                Total:{" "}
                <strong className="text-slate-100">
                  {formatDuration(trace.total_duration_ms)}
                </strong>
              </span>
              <span className="flex items-center gap-1">
                <Layers className="h-3 w-3 text-slate-500" />
                {trace.span_count} spans
              </span>
              {trace.error_count > 0 && (
                <span className="flex items-center gap-1 text-rose-400">
                  <AlertTriangle className="h-3 w-3" />
                  {trace.error_count} error{trace.error_count > 1 ? "s" : ""}
                </span>
              )}
            </div>
          )}
        </div>

        <button
          type="button"
          onClick={onClose}
          aria-label="Close trace waterfall"
          className="rounded p-1 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {/* Body */}
      {loading ? (
        <div className="flex flex-1 items-center justify-center font-mono text-xs text-slate-500">
          Loading correlated spans...
        </div>
      ) : error ? (
        <div className="flex flex-1 items-center justify-center px-6 text-center text-xs text-rose-400">
          {error}
        </div>
      ) : !trace ? null : (
        <div className="flex min-h-0 flex-1 flex-col">
          {/* Timeline Ruler */}
          <div className="grid grid-cols-[190px_1fr] border-b border-[#1A2233] bg-[#090C13] px-3 py-1 font-mono text-[10px] text-slate-500 tabular-nums">
            <span>Service &amp; Operation</span>
            <div className="flex justify-between">
              <span>0ms</span>
              <span>{formatDuration(trace.total_duration_ms * 0.5)}</span>
              <span>{formatDuration(trace.total_duration_ms)}</span>
            </div>
          </div>

          {/* Span Rows */}
          <div className="min-h-[180px] flex-1 overflow-auto divide-y divide-[#131926]">
            {rows.map((row) => {
              const isSelected = selectedSpan?.span_id === row.span_id;
              const color = serviceColor(row.service);
              return (
                <div
                  key={row.span_id}
                  onClick={() => setSelectedSpanId(row.span_id)}
                  className={`grid cursor-pointer grid-cols-[190px_1fr] items-center gap-2 px-3 py-1.5 text-xs transition ${
                    isSelected
                      ? "bg-sky-500/15"
                      : "hover:bg-[#121826]"
                  }`}
                >
                  {/* Indented Service Tree */}
                  <div
                    className="min-w-0 truncate"
                    style={{ paddingLeft: `${row.depth * 14}px` }}
                  >
                    <div className="flex items-center gap-1.5">
                      <span
                        className="h-2 w-2 shrink-0 rounded-xs"
                        style={{ backgroundColor: color }}
                      />
                      <span className="truncate font-mono text-[11px] font-semibold text-slate-200">
                        {row.service}
                      </span>
                      {row.isError && (
                        <span className="rounded bg-rose-500/20 px-1 font-mono text-[9px] text-rose-300">
                          ERR
                        </span>
                      )}
                    </div>
                    <div className="truncate pl-3.5 font-mono text-[10px] text-slate-500">
                      {row.operation}
                    </div>
                  </div>

                  {/* Proportional Bar */}
                  <div className="relative h-5 rounded bg-[#080A0F]">
                    <div
                      className={`absolute top-1 h-3 rounded-xs ${
                        row.isError ? "ring-1 ring-rose-400" : ""
                      }`}
                      style={{
                        left: `${row.offsetPct}%`,
                        width: `${Math.max(1.2, row.widthPct)}%`,
                        backgroundColor: row.isError ? "#F43F5E" : color,
                        opacity: isSelected ? 1 : 0.82,
                      }}
                    />
                    <span
                      className="absolute top-0.5 font-mono text-[10px] text-slate-300 tabular-nums"
                      style={{
                        left:
                          row.offsetPct + row.widthPct > 72
                            ? `${Math.max(2, row.offsetPct - 18)}%`
                            : `${Math.min(82, row.offsetPct + Math.max(2, row.widthPct) + 1.5)}%`,
                      }}
                    >
                      {formatDuration(row.duration_ms)}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>

          {/* Selected Span Inspector */}
          {selectedSpan && (
            <div className="max-h-[46%] overflow-auto border-t border-[#1F2738] bg-[#080A0F] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2 pb-2">
                <div className="flex items-center gap-2">
                  <span
                    className="h-2.5 w-2.5 rounded-xs"
                    style={{ backgroundColor: serviceColor(selectedSpan.service) }}
                  />
                  <span className="font-mono text-xs font-semibold text-slate-100">
                    {selectedSpan.service} · {selectedSpan.operation}
                  </span>
                </div>
                <span className="font-mono text-[11px] text-slate-400 tabular-nums">
                  {formatTimestamp(selectedSpan.timestamp_ms)}
                </span>
              </div>

              <div className="mb-2.5 grid grid-cols-4 gap-2 rounded border border-[#1B2233] bg-[#0E121B] p-2 font-mono text-[11px] tabular-nums">
                <div>
                  <div className="text-[10px] text-slate-500">Total</div>
                  <div className="text-slate-100">
                    {formatDuration(selectedSpan.duration_ms)}
                  </div>
                </div>
                <div>
                  <div className="text-[10px] text-slate-500">Self Time</div>
                  <div className="text-sky-300">
                    {formatDuration(selectedSpan.self_time_ms)}
                  </div>
                </div>
                <div>
                  <div className="text-[10px] text-slate-500">Status</div>
                  <div
                    className={
                      selectedSpan.isError ? "text-rose-400" : "text-emerald-300"
                    }
                  >
                    {selectedSpan.status_code ?? "—"} ({selectedSpan.level})
                  </div>
                </div>
                <div>
                  <div className="text-[10px] text-slate-500">Region</div>
                  <div className="text-slate-200">{selectedSpan.region}</div>
                </div>
              </div>

              <div className="mb-2.5">
                <div className="mb-1 text-[10px] font-medium uppercase tracking-wider text-slate-500">
                  Message
                </div>
                <div className="rounded border border-[#1B2233] bg-[#0E121B] px-2.5 py-1.5 font-mono text-[11px] text-slate-200">
                  {selectedSpan.message}
                </div>
              </div>

              <div>
                <div className="mb-1 text-[10px] font-medium uppercase tracking-wider text-slate-500">
                  Attributes ({Object.keys(selectedSpan.attributes).length})
                </div>
                <pre className="overflow-x-auto rounded border border-[#1B2233] bg-[#0E121B] p-2.5 font-mono text-[11px] leading-relaxed text-sky-200">
                  {JSON.stringify(
                    {
                      span_id: selectedSpan.span_id,
                      parent_span_id: selectedSpan.parent_span_id,
                      ...selectedSpan.attributes,
                    },
                    null,
                    2
                  )}
                </pre>
              </div>
            </div>
          )}
        </div>
      )}
    </aside>
  );
}
