import { Flame, RotateCcw, Zap } from "lucide-react";
import { formatCompactCount } from "../lib/format";
import type { ChaosMode, ChaosState, StreamStats } from "../lib/types";

interface ChaosBarProps {
  stats: StreamStats;
  rustQueryUs: number;
  scannedEvents: number;
  wasmParseUs: number;
  wsConnected: boolean;
  onSelectChaos: (mode: ChaosMode) => void;
  chaosBusy: boolean;
}

const CHAOS_OPTIONS: Array<{
  mode: ChaosMode;
  label: string;
  activeClass: string;
}> = [
  {
    mode: "normal",
    label: "Normal",
    activeClass: "border-emerald-500/50 bg-emerald-500/15 text-emerald-300",
  },
  {
    mode: "slow_db",
    label: "DB Slowdown",
    activeClass: "border-amber-500/60 bg-amber-500/20 text-amber-200",
  },
  {
    mode: "payment_5xx",
    label: "Payment 5xx",
    activeClass: "border-rose-500/60 bg-rose-500/20 text-rose-200",
  },
  {
    mode: "cascading_failure",
    label: "Cascading Failure",
    activeClass: "border-red-500/70 bg-red-500/25 text-red-100",
  },
  {
    mode: "traffic_surge",
    label: "Traffic Surge 5×",
    activeClass: "border-violet-500/60 bg-violet-500/20 text-violet-200",
  },
];

export function ChaosBar({
  stats,
  rustQueryUs,
  scannedEvents,
  wasmParseUs,
  wsConnected,
  onSelectChaos,
  chaosBusy,
}: ChaosBarProps) {
  const fillPct = Math.min(
    100,
    Math.round((stats.stored_events / Math.max(1, stats.max_events)) * 100)
  );
  const chaos: ChaosState = stats.chaos;
  const isChaosActive = chaos.mode !== "normal";

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#1F2738] bg-[#0E121B] px-3.5 py-1.5 text-xs">
      {/* Live Telemetry & Performance Metrics */}
      <div className="flex flex-wrap items-center gap-3 font-mono text-[11px] tabular-nums">
        <span className="flex items-center gap-1.5 text-slate-300">
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              wsConnected ? "bg-emerald-400" : "bg-slate-600"
            }`}
          />
          <span className="text-slate-100 font-medium">
            {stats.ingest_rate_eps.toFixed(0)}
          </span>
          <span className="text-slate-500">ev/s</span>
        </span>

        <span className="flex items-center gap-2 text-slate-400">
          <span>
            Ring{" "}
            <strong className="font-medium text-slate-200">
              {formatCompactCount(stats.stored_events)}
            </strong>
            /{formatCompactCount(stats.max_events)}
          </span>
          <span className="h-1.5 w-14 overflow-hidden rounded-full bg-slate-800">
            <span
              className="block h-full bg-sky-400/80 transition-all"
              style={{ width: `${fillPct}%` }}
            />
          </span>
        </span>

        <span className="flex items-center gap-1 rounded border border-emerald-500/25 bg-emerald-500/5 px-1.5 py-0.5 text-emerald-300">
          <Zap className="h-3 w-3" />
          Rust {(rustQueryUs / 1000).toFixed(2)}ms
          <span className="text-emerald-400/60">
            ({formatCompactCount(scannedEvents)} scanned)
          </span>
        </span>

        <span className="rounded border border-sky-500/25 bg-sky-500/5 px-1.5 py-0.5 text-sky-300">
          WASM {(wasmParseUs / 1000).toFixed(2)}ms
        </span>
      </div>

      {/* Chaos Controls */}
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="flex items-center gap-1 pr-1 text-[11px] font-medium text-slate-400">
          <Flame
            className={`h-3.5 w-3.5 ${
              isChaosActive ? "text-rose-400 animate-pulse" : "text-slate-500"
            }`}
          />
          Chaos:
        </span>

        {CHAOS_OPTIONS.map((opt) => {
          const active = chaos.mode === opt.mode;
          return (
            <button
              key={opt.mode}
              type="button"
              disabled={chaosBusy}
              onClick={() => onSelectChaos(opt.mode)}
              className={`rounded border px-2 py-0.5 text-[11px] font-medium transition ${
                active
                  ? opt.activeClass
                  : "border-[#232C3F] bg-[#0A0E16] text-slate-400 hover:border-slate-600 hover:text-slate-200"
              }`}
            >
              {opt.label}
              {active && isChaosActive && chaos.remaining_secs > 0 && (
                <span className="ml-1.5 font-mono text-[10px] opacity-90">
                  {chaos.remaining_secs}s
                </span>
              )}
            </button>
          );
        })}

        {isChaosActive && (
          <button
            type="button"
            disabled={chaosBusy}
            onClick={() => onSelectChaos("normal")}
            className="flex items-center gap-1 rounded border border-slate-700 bg-slate-800/80 px-2 py-0.5 text-[11px] text-slate-200 hover:bg-slate-700"
          >
            <RotateCcw className="h-3 w-3" />
            Reset
          </button>
        )}
      </div>
    </div>
  );
}
