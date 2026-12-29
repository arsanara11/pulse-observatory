import { useMemo, useRef, useState } from "react";
import { RotateCcw } from "lucide-react";
import { formatDuration, formatShortTime } from "../lib/format";
import type { HistogramBucket } from "../lib/types";

interface MetricsChartProps {
  buckets: HistogramBucket[];
  fromMs: number;
  toMs: number;
  isZoomed: boolean;
  onBrushZoom: (fromMs: number, toMs: number) => void;
  onReturnToLive: () => void;
}

const CHART_H = 112;
const PAD_L = 44;
const PAD_R = 12;
const PAD_T = 10;
const PAD_B = 20;

export function MetricsChart({
  buckets,
  fromMs,
  toMs,
  isZoomed,
  onBrushZoom,
  onReturnToLive,
}: MetricsChartProps) {
  const svgRef = useRef<SVGSVGElement>(null);
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const [dragStartIdx, setDragStartIdx] = useState<number | null>(null);
  const [dragEndIdx, setDragEndIdx] = useState<number | null>(null);

  const width = 1000;
  const plotW = width - PAD_L - PAD_R;
  const plotH = CHART_H - PAD_T - PAD_B;

  const { maxCount, maxLatency } = useMemo(() => {
    let mc = 1;
    let ml = 50;
    for (const b of buckets) {
      if (b.count > mc) mc = b.count;
      if (b.p99 > ml) ml = b.p99;
    }
    return { maxCount: mc, maxLatency: Math.ceil(ml / 50) * 50 };
  }, [buckets]);

  const bucketStep = buckets.length > 0 ? plotW / buckets.length : plotW;

  const buildLinePath = (selector: (b: HistogramBucket) => number) => {
    if (buckets.length === 0) return "";
    let d = "";
    let started = false;
    buckets.forEach((b, i) => {
      if (b.count === 0) {
        started = false;
        return;
      }
      const x = PAD_L + (i + 0.5) * bucketStep;
      const y = PAD_T + plotH - (selector(b) / maxLatency) * plotH;
      d += `${started ? "L" : "M"}${x.toFixed(1)},${y.toFixed(1)} `;
      started = true;
    });
    return d;
  };

  const p50Path = useMemo(() => buildLinePath((b) => b.p50), [buckets, maxLatency, bucketStep]);
  const p95Path = useMemo(() => buildLinePath((b) => b.p95), [buckets, maxLatency, bucketStep]);
  const p99Path = useMemo(() => buildLinePath((b) => b.p99), [buckets, maxLatency, bucketStep]);

  const clientXToBucketIdx = (clientX: number): number | null => {
    const svg = svgRef.current;
    if (!svg || buckets.length === 0) return null;
    const rect = svg.getBoundingClientRect();
    const relSvgX = ((clientX - rect.left) / rect.width) * width;
    const plotX = relSvgX - PAD_L;
    if (plotX < 0 || plotX > plotW) return null;
    return Math.max(0, Math.min(buckets.length - 1, Math.floor(plotX / bucketStep)));
  };

  const handleMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const idx = clientXToBucketIdx(e.clientX);
    setHoverIdx(idx);
    if (dragStartIdx !== null && idx !== null) {
      setDragEndIdx(idx);
    }
  };

  const handleMouseDown = (e: React.MouseEvent<SVGSVGElement>) => {
    const idx = clientXToBucketIdx(e.clientX);
    if (idx !== null) {
      setDragStartIdx(idx);
      setDragEndIdx(idx);
    }
  };

  const handleMouseUp = () => {
    if (dragStartIdx !== null && dragEndIdx !== null && buckets.length > 1) {
      const lo = Math.min(dragStartIdx, dragEndIdx);
      const hi = Math.max(dragStartIdx, dragEndIdx);
      if (hi - lo >= 1) {
        const span = Math.max(1000, toMs - fromMs);
        const bucketMs = span / buckets.length;
        const nextFrom = Math.floor(fromMs + lo * bucketMs);
        const nextTo = Math.ceil(fromMs + (hi + 1) * bucketMs);
        onBrushZoom(nextFrom, nextTo);
      }
    }
    setDragStartIdx(null);
    setDragEndIdx(null);
  };

  const hovered = hoverIdx !== null ? buckets[hoverIdx] : null;
  const brushLo =
    dragStartIdx !== null && dragEndIdx !== null
      ? Math.min(dragStartIdx, dragEndIdx)
      : null;
  const brushHi =
    dragStartIdx !== null && dragEndIdx !== null
      ? Math.max(dragStartIdx, dragEndIdx)
      : null;

  return (
    <section className="border-b border-[#1F2738] bg-[#0B0F17] px-3.5 py-2">
      <div className="mb-1 flex items-center justify-between text-[11px]">
        <div className="flex items-center gap-3">
          <span className="font-medium text-slate-300">
            Latency &amp; Error Volume
          </span>
          <span className="flex items-center gap-2 font-mono text-[10px]">
            <span className="flex items-center gap-1 text-sky-400">
              <span className="inline-block h-0.5 w-2.5 bg-sky-400" /> p50
            </span>
            <span className="flex items-center gap-1 text-amber-400">
              <span className="inline-block h-0.5 w-2.5 bg-amber-400" /> p95
            </span>
            <span className="flex items-center gap-1 text-rose-400">
              <span className="inline-block h-0.5 w-2.5 bg-rose-400" /> p99
            </span>
            <span className="flex items-center gap-1 text-slate-400">
              <span className="inline-block h-2 w-2 rounded-xs bg-slate-700" /> vol
            </span>
            <span className="flex items-center gap-1 text-rose-400/90">
              <span className="inline-block h-2 w-2 rounded-xs bg-rose-500/70" /> err
            </span>
          </span>
        </div>

        <div className="flex items-center gap-3 font-mono text-[11px] tabular-nums">
          {hovered ? (
            <span className="text-slate-300">
              {formatShortTime(hovered.bucket_start_ms)} ·{" "}
              <strong className="text-slate-100">{hovered.count}</strong> ev ·{" "}
              <span className="text-rose-400">{hovered.error_count} err</span> ·{" "}
              <span className="text-sky-300">p50 {formatDuration(hovered.p50)}</span> ·{" "}
              <span className="text-amber-300">p95 {formatDuration(hovered.p95)}</span> ·{" "}
              <span className="text-rose-300">p99 {formatDuration(hovered.p99)}</span>
            </span>
          ) : (
            <span className="text-slate-500">Drag across chart to zoom window</span>
          )}

          {isZoomed && (
            <button
              type="button"
              onClick={onReturnToLive}
              className="flex items-center gap-1 rounded border border-sky-500/40 bg-sky-500/15 px-2 py-0.5 font-sans text-[11px] font-medium text-sky-200 hover:bg-sky-500/25"
            >
              <RotateCcw className="h-3 w-3" />
              Return to Live
            </button>
          )}
        </div>
      </div>

      <svg
        ref={svgRef}
        viewBox={`0 0 ${width} ${CHART_H}`}
        preserveAspectRatio="none"
        className="h-[112px] w-full cursor-crosshair select-none"
        onMouseMove={handleMouseMove}
        onMouseLeave={() => {
          setHoverIdx(null);
          if (dragStartIdx !== null) handleMouseUp();
        }}
        onMouseDown={handleMouseDown}
        onMouseUp={handleMouseUp}
      >
        {/* Horizontal Gridlines & Latency Axis */}
        {[0, 0.5, 1].map((frac) => {
          const y = PAD_T + plotH * (1 - frac);
          const labelVal = Math.round(maxLatency * frac);
          return (
            <g key={frac}>
              <line
                x1={PAD_L}
                x2={width - PAD_R}
                y1={y}
                y2={y}
                stroke="#1A2233"
                strokeWidth="1"
              />
              <text
                x={PAD_L - 6}
                y={y + 3}
                textAnchor="end"
                fill="#64748B"
                fontSize="9"
                fontFamily="JetBrains Mono, monospace"
              >
                {labelVal}ms
              </text>
            </g>
          );
        })}

        {/* Volume & Error Bars */}
        {buckets.map((b, i) => {
          if (b.count === 0) return null;
          const x = PAD_L + i * bucketStep + 1;
          const barW = Math.max(2, bucketStep - 2);
          const totalH = (b.count / maxCount) * plotH * 0.72;
          const errH = (b.error_count / maxCount) * plotH * 0.72;
          return (
            <g key={i}>
              <rect
                x={x}
                y={PAD_T + plotH - totalH}
                width={barW}
                height={totalH}
                fill="#1E293B"
                rx="1"
              />
              {errH > 0 && (
                <rect
                  x={x}
                  y={PAD_T + plotH - errH}
                  width={barW}
                  height={Math.max(2, errH)}
                  fill="#F43F5E"
                  fillOpacity="0.72"
                  rx="1"
                />
              )}
            </g>
          );
        })}

        {/* Percentile Lines */}
        {p50Path && (
          <path d={p50Path} fill="none" stroke="#38BDF8" strokeWidth="1.5" />
        )}
        {p95Path && (
          <path d={p95Path} fill="none" stroke="#F59E0B" strokeWidth="1.6" />
        )}
        {p99Path && (
          <path d={p99Path} fill="none" stroke="#F43F5E" strokeWidth="1.4" strokeDasharray="3 2" />
        )}

        {/* Brush Zoom Selection Overlay */}
        {brushLo !== null && brushHi !== null && (
          <rect
            x={PAD_L + brushLo * bucketStep}
            y={PAD_T}
            width={(brushHi - brushLo + 1) * bucketStep}
            height={plotH}
            fill="#38BDF8"
            fillOpacity="0.18"
            stroke="#38BDF8"
            strokeWidth="1"
          />
        )}

        {/* Hover Crosshair */}
        {hoverIdx !== null && (
          <line
            x1={PAD_L + (hoverIdx + 0.5) * bucketStep}
            x2={PAD_L + (hoverIdx + 0.5) * bucketStep}
            y1={PAD_T}
            y2={PAD_T + plotH}
            stroke="#475569"
            strokeDasharray="2 2"
            strokeWidth="1"
          />
        )}

        {/* Time Axis Labels */}
        {buckets.length > 0 &&
          [0, Math.floor(buckets.length / 2), buckets.length - 1].map((idx) => (
            <text
              key={`t-${idx}`}
              x={PAD_L + (idx + 0.5) * bucketStep}
              y={CHART_H - 4}
              textAnchor={idx === 0 ? "start" : idx === buckets.length - 1 ? "end" : "middle"}
              fill="#64748B"
              fontSize="9"
              fontFamily="JetBrains Mono, monospace"
            >
              {formatShortTime(buckets[idx].bucket_start_ms)}
            </text>
          ))}
      </svg>
    </section>
  );
}
