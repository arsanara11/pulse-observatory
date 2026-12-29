import { useEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ChevronDown } from "lucide-react";
import {
  formatCompactCount,
  formatDuration,
  formatTimestamp,
  serviceColor,
} from "../lib/format";
import type { Level, TelemetryEvent } from "../lib/types";

interface LogStreamProps {
  events: TelemetryEvent[];
  totalMatched: number;
  selectedIndex: number;
  onSelectRow: (index: number, event: TelemetryEvent) => void;
  hasMore: boolean;
  loadingMore: boolean;
  onLoadMore: () => void;
  isLive: boolean;
}

const LEVEL_STYLES: Record<Level, string> = {
  DEBUG: "bg-slate-800 text-slate-400 border-slate-700/60",
  INFO: "bg-sky-950/60 text-sky-300 border-sky-500/30",
  WARN: "bg-amber-950/60 text-amber-300 border-amber-500/40",
  ERROR: "bg-rose-950/70 text-rose-300 border-rose-500/50",
};

export function LogStream({
  events,
  totalMatched,
  selectedIndex,
  onSelectRow,
  hasMore,
  loadingMore,
  onLoadMore,
  isLive,
}: LogStreamProps) {
  const scrollRef = useRef<HTMLDivElement>(null);

  const virtualizer = useVirtualizer({
    count: events.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 31,
    overscan: 20,
  });

  useEffect(() => {
    if (selectedIndex >= 0 && selectedIndex < events.length) {
      virtualizer.scrollToIndex(selectedIndex, { align: "auto" });
    }
  }, [selectedIndex, events.length, virtualizer]);

  return (
    <div className="flex min-w-0 flex-1 flex-col bg-[#080A0F]">
      {/* Table Header */}
      <div className="grid grid-cols-[96px_58px_108px_145px_54px_76px_94px_minmax(0,1fr)] items-center gap-2 border-b border-[#1F2738] bg-[#0E121B] px-3 py-1.5 font-mono text-[10px] font-medium uppercase tracking-wider text-slate-400">
        <span>Time</span>
        <span>Level</span>
        <span>Service</span>
        <span>Operation</span>
        <span className="text-right">Status</span>
        <span className="text-right">Duration</span>
        <span>Region</span>
        <span>Message</span>
      </div>

      {/* Virtualized Rows */}
      <div ref={scrollRef} className="relative flex-1 overflow-auto">
        {events.length === 0 ? (
          <div className="flex h-48 flex-col items-center justify-center text-xs text-slate-500">
            <span>No telemetry events matched this query in the selected time window.</span>
          </div>
        ) : (
          <div
            style={{
              height: `${virtualizer.getTotalSize()}px`,
              width: "100%",
              position: "relative",
            }}
          >
            {virtualizer.getVirtualItems().map((vItem) => {
              const ev = events[vItem.index];
              const selected = vItem.index === selectedIndex;
              const isErr =
                ev.level === "ERROR" ||
                (ev.status_code !== null && ev.status_code >= 500);

              return (
                <div
                  key={`${ev.seq_id}-${vItem.index}`}
                  onClick={() => onSelectRow(vItem.index, ev)}
                  style={{
                    position: "absolute",
                    top: 0,
                    left: 0,
                    width: "100%",
                    height: `${vItem.size}px`,
                    transform: `translateY(${vItem.start}px)`,
                  }}
                  className={`grid cursor-pointer grid-cols-[96px_58px_108px_145px_54px_76px_94px_minmax(0,1fr)] items-center gap-2 border-b border-[#131926] px-3 font-mono text-[11.5px] tabular-nums transition-colors ${
                    selected
                      ? "bg-sky-500/18 text-slate-50"
                      : isErr
                      ? "bg-rose-950/20 text-slate-200 hover:bg-rose-950/35"
                      : "text-slate-300 hover:bg-[#121724]"
                  }`}
                >
                  <span className="text-slate-500">
                    {formatTimestamp(ev.timestamp_ms)}
                  </span>
                  <span>
                    <span
                      className={`inline-block rounded border px-1.5 py-0 text-[10px] font-semibold leading-4 ${
                        LEVEL_STYLES[ev.level]
                      }`}
                    >
                      {ev.level}
                    </span>
                  </span>
                  <span className="flex items-center gap-1.5 truncate">
                    <span
                      className="h-2 w-2 shrink-0 rounded-full"
                      style={{ backgroundColor: serviceColor(ev.service) }}
                    />
                    <span className="truncate font-medium text-slate-200">
                      {ev.service}
                    </span>
                  </span>
                  <span className="truncate text-slate-400">{ev.operation}</span>
                  <span
                    className={`text-right ${
                      ev.status_code && ev.status_code >= 500
                        ? "font-semibold text-rose-400"
                        : ev.status_code && ev.status_code >= 400
                        ? "text-amber-400"
                        : "text-slate-500"
                    }`}
                  >
                    {ev.status_code ?? "—"}
                  </span>
                  <span
                    className={`text-right ${
                      ev.duration_ms >= 350
                        ? "font-semibold text-rose-300"
                        : ev.duration_ms >= 150
                        ? "text-amber-300"
                        : "text-slate-300"
                    }`}
                  >
                    {formatDuration(ev.duration_ms)}
                  </span>
                  <span className="truncate text-slate-500">{ev.region}</span>
                  <span className="truncate text-slate-300">{ev.message}</span>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Stream Footer */}
      <div className="flex items-center justify-between border-t border-[#1F2738] bg-[#0B0F17] px-3 py-1.5 font-mono text-[11px] text-slate-400 tabular-nums">
        <span>
          Showing <strong className="text-slate-200">{events.length.toLocaleString()}</strong> of{" "}
          <strong className="text-slate-200">{formatCompactCount(totalMatched)}</strong> matched
          {isLive && (
            <span className="ml-2 text-emerald-400/90">● Live tail (10k buffer cap)</span>
          )}
        </span>

        {!isLive && hasMore && (
          <button
            type="button"
            disabled={loadingMore}
            onClick={onLoadMore}
            className="flex items-center gap-1 rounded border border-[#283348] bg-[#121826] px-2.5 py-0.5 font-sans text-xs text-sky-300 hover:border-sky-500/50 disabled:opacity-50"
          >
            <ChevronDown className="h-3.5 w-3.5" />
            {loadingMore ? "Loading..." : "Load older events"}
          </button>
        )}
      </div>
    </div>
  );
}
