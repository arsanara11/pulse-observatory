import { useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertCircle,
  Pause,
  Play,
  Send,
  Sparkles,
  Terminal,
} from "lucide-react";
import { autocompletePqlSync } from "../lib/pqlWasm";
import type {
  AnalysisOutput,
  SchemaResponse,
  Suggestion,
  TokenKind,
} from "../lib/types";

export const WINDOW_OPTIONS = [
  { label: "1m", ms: 60_000 },
  { label: "5m", ms: 300_000 },
  { label: "15m", ms: 900_000 },
  { label: "30m", ms: 1_800_000 },
] as const;

const PRESET_QUERIES = [
  { label: "Errors", query: "level:ERROR" },
  { label: "Slow Checkout", query: "service:checkout AND duration_ms > 250" },
  {
    label: "5xx by Service",
    query: "(status_code >= 500 OR level:ERROR) | count() by service",
  },
  {
    label: "Latency p50/p95/p99",
    query:
      "duration_ms > 50 | p50(duration_ms), p95(duration_ms), p99(duration_ms) by service",
  },
];

interface QueryBarProps {
  inputRef: React.RefObject<HTMLInputElement | null>;
  draftQuery: string;
  onDraftChange: (value: string) => void;
  onSubmitQuery: (query: string) => void;
  analysis: AnalysisOutput;
  schema: SchemaResponse;
  windowMs: number;
  onWindowChange: (ms: number) => void;
  isLive: boolean;
  onToggleLive: () => void;
  onOpenSendModal: () => void;
  loading: boolean;
  wasmReady: boolean;
}

const TOKEN_COLORS: Record<TokenKind, string> = {
  field: "text-sky-300",
  operator: "text-slate-400",
  value: "text-emerald-300",
  keyword: "text-violet-400 font-semibold",
  pipe: "text-amber-400 font-bold",
  func: "text-amber-300",
  string: "text-teal-300",
  number: "text-orange-300",
  error: "text-rose-400 underline decoration-wavy decoration-rose-500",
};

export function QueryBar({
  inputRef,
  draftQuery,
  onDraftChange,
  onSubmitQuery,
  analysis,
  schema,
  windowMs,
  onWindowChange,
  isLive,
  onToggleLive,
  onOpenSendModal,
  loading,
  wasmReady,
}: QueryBarProps) {
  const [focused, setFocused] = useState(false);
  const [cursorPos, setCursorPos] = useState(0);
  const [selectedSug, setSelectedSug] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);
  const mirrorRef = useRef<HTMLDivElement>(null);

  const syncMirrorScroll = (el: HTMLInputElement | null) => {
    if (el && mirrorRef.current) {
      mirrorRef.current.scrollLeft = el.scrollLeft;
    }
  };

  const suggestions: Suggestion[] = useMemo(() => {
    if (!focused || !wasmReady) return [];
    return autocompletePqlSync(draftQuery, cursorPos, schema).slice(0, 8);
  }, [draftQuery, cursorPos, focused, schema, wasmReady]);

  const highlightedNodes = useMemo(() => {
    if (!draftQuery) return null;
    if (analysis.tokens.length === 0) {
      return <span className="text-slate-100">{draftQuery}</span>;
    }
    const parts: React.ReactNode[] = [];
    let pos = 0;
    for (let i = 0; i < analysis.tokens.length; i++) {
      const tok = analysis.tokens[i];
      if (tok.start > pos) {
        parts.push(
          <span key={`gap-${i}`} className="text-slate-400">
            {draftQuery.slice(pos, tok.start)}
          </span>
        );
      }
      parts.push(
        <span key={`tok-${i}`} className={TOKEN_COLORS[tok.kind] ?? "text-slate-100"}>
          {draftQuery.slice(tok.start, tok.end)}
        </span>
      );
      pos = Math.max(pos, tok.end);
    }
    if (pos < draftQuery.length) {
      parts.push(
        <span key="tail" className="text-slate-200">
          {draftQuery.slice(pos)}
        </span>
      );
    }
    return parts;
  }, [draftQuery, analysis.tokens]);

  const applySuggestion = (sug: Suggestion) => {
    const before = draftQuery.slice(0, sug.replace_start);
    const after = draftQuery.slice(sug.replace_end);
    const next = `${before}${sug.insert_text}${after}`;
    const nextCursor = sug.replace_start + sug.insert_text.length;
    onDraftChange(next);
    setCursorPos(nextCursor);
    setSelectedSug(0);
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(nextCursor, nextCursor);
    });
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      if (hasError) return;
      setFocused(false);
      onSubmitQuery(draftQuery);
      return;
    }

    if (suggestions.length > 0 && focused) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedSug((prev) => (prev + 1) % suggestions.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedSug((prev) => (prev - 1 + suggestions.length) % suggestions.length);
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const picked = suggestions[selectedSug] ?? suggestions[0];
        if (picked) applySuggestion(picked);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setFocused(false);
        return;
      }
    }

    if (e.key === "Enter") {
      e.preventDefault();
      if (hasError) return;
      setFocused(false);
      onSubmitQuery(draftQuery);
    }
  };

  const hasError = analysis.diagnostics.length > 0;

  return (
    <header className="border-b border-[#1F2738] bg-[#0B0F17] px-3.5 py-2.5">
      <div className="flex flex-wrap items-center gap-2.5">
        {/* Brand */}
        <div className="flex items-center gap-2 pr-1.5">
          <div className="flex h-7 w-7 items-center justify-center rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-400">
            <Activity className="h-4 w-4" />
          </div>
          <div className="leading-none">
            <div className="flex items-center gap-1.5">
              <span className="text-sm font-semibold tracking-tight text-slate-100">
                PULSE
              </span>
              <span className="rounded border border-sky-500/30 bg-sky-500/10 px-1 py-0.5 font-mono text-[10px] font-medium text-sky-300">
                WASM
              </span>
            </div>
            <span className="text-[10px] text-slate-500">Trace &amp; Log Observatory</span>
          </div>
        </div>

        {/* Custom Syntax-Highlighted PQL Input */}
        <div ref={containerRef} className="relative min-w-[280px] flex-1">
          <div
            className={`relative flex items-center rounded-md border bg-[#080A0F] font-mono text-[13px] transition-colors ${
              hasError
                ? "border-rose-500/80 ring-1 ring-rose-500/30"
                : focused
                ? "border-sky-500/70 ring-1 ring-sky-500/25"
                : "border-[#232C3F] hover:border-slate-600"
            }`}
          >
            <Terminal className="ml-2.5 h-3.5 w-3.5 shrink-0 text-slate-500" />
            <div className="relative flex-1 overflow-hidden">
              {/* Highlighted mirror layer */}
              <div
                ref={mirrorRef}
                aria-hidden="true"
                className="pointer-events-none overflow-hidden whitespace-pre px-2.5 py-1.5 leading-5"
              >
                {draftQuery ? (
                  highlightedNodes
                ) : (
                  <span className="text-slate-500">
                    Filter with PQL... e.g. service:checkout AND duration_ms &gt; 200 | p95(duration_ms) by region
                  </span>
                )}
              </div>
              {/* Interactive transparent input */}
              <input
                ref={inputRef}
                type="text"
                value={draftQuery}
                spellCheck={false}
                autoComplete="off"
                aria-label="Pulse Query Language input"
                onFocus={(e) => {
                  setFocused(true);
                  setCursorPos(e.currentTarget.selectionStart ?? draftQuery.length);
                  syncMirrorScroll(e.currentTarget);
                }}
                onBlur={() => {
                  window.setTimeout(() => setFocused(false), 150);
                }}
                onScroll={(e) => syncMirrorScroll(e.currentTarget)}
                onChange={(e) => {
                  onDraftChange(e.target.value);
                  setCursorPos(e.currentTarget.selectionStart ?? e.target.value.length);
                  setSelectedSug(0);
                  syncMirrorScroll(e.currentTarget);
                }}
                onClick={(e) => {
                  setCursorPos(e.currentTarget.selectionStart ?? draftQuery.length);
                  syncMirrorScroll(e.currentTarget);
                }}
                onKeyUp={(e) => {
                  setCursorPos(e.currentTarget.selectionStart ?? draftQuery.length);
                  syncMirrorScroll(e.currentTarget);
                }}
                onKeyDown={handleKeyDown}
                className="absolute inset-0 w-full bg-transparent px-2.5 py-1.5 leading-5 text-transparent caret-sky-400 outline-none"
              />
            </div>
            <button
              type="button"
              disabled={hasError || loading}
              onClick={() => onSubmitQuery(draftQuery)}
              className="mr-1 rounded bg-sky-500/90 px-2.5 py-1 font-sans text-xs font-medium text-slate-950 transition hover:bg-sky-400 disabled:cursor-not-allowed disabled:opacity-40"
            >
              {loading ? "Running" : "Run"}
            </button>
          </div>

          {/* WASM Inline Diagnostic Banner */}
          {hasError && (
            <div
              role="alert"
              className="mt-1 flex items-center gap-1.5 rounded border border-rose-500/40 bg-rose-950/60 px-2.5 py-1 text-xs text-rose-200"
            >
              <AlertCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
              <span className="font-mono">{analysis.diagnostics[0].message}</span>
              <span className="ml-auto font-mono text-[10px] text-rose-400/80">
                col {analysis.diagnostics[0].start + 1} · WASM
              </span>
            </div>
          )}

          {/* WASM Autocomplete Popover */}
          {focused && suggestions.length > 0 && (
            <div
              role="listbox"
              className="absolute left-0 right-0 top-full z-40 mt-1 overflow-hidden rounded-md border border-[#283348] bg-[#0F1420] shadow-2xl"
            >
              <div className="flex items-center justify-between border-b border-[#1D2536] px-2.5 py-1 text-[10px] text-slate-400">
                <span className="flex items-center gap-1">
                  <Sparkles className="h-3 w-3 text-sky-400" />
                  WASM Autocomplete
                </span>
                <span className="font-mono">Tab to accept · Esc to close</span>
              </div>
              {suggestions.map((sug, idx) => (
                <button
                  key={`${sug.kind}-${sug.label}-${idx}`}
                  type="button"
                  onMouseDown={(e) => {
                    e.preventDefault();
                    applySuggestion(sug);
                  }}
                  className={`flex w-full items-center justify-between px-2.5 py-1.5 text-left text-xs transition ${
                    idx === selectedSug
                      ? "bg-sky-500/15 text-slate-100"
                      : "text-slate-300 hover:bg-slate-800/60"
                  }`}
                >
                  <span className="flex items-center gap-2">
                    <span className="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] uppercase text-slate-400">
                      {sug.kind}
                    </span>
                    <span className="font-mono font-medium text-sky-200">
                      {sug.label}
                    </span>
                  </span>
                  <span className="truncate pl-4 text-[11px] text-slate-500">
                    {sug.detail}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>

        {/* Time Window */}
        <div className="flex items-center rounded-md border border-[#232C3F] bg-[#080A0F] p-0.5 text-xs">
          {WINDOW_OPTIONS.map((opt) => (
            <button
              key={opt.label}
              type="button"
              onClick={() => onWindowChange(opt.ms)}
              className={`rounded px-2 py-1 font-mono text-[11px] transition ${
                windowMs === opt.ms
                  ? "bg-slate-800 font-medium text-sky-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {opt.label}
            </button>
          ))}
        </div>

        {/* Live / Pause Toggle */}
        <button
          type="button"
          onClick={onToggleLive}
          className={`flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs font-medium transition ${
            isLive
              ? "border-emerald-500/40 bg-emerald-500/10 text-emerald-300 hover:bg-emerald-500/20"
              : "border-amber-500/40 bg-amber-500/10 text-amber-300 hover:bg-amber-500/20"
          }`}
        >
          {isLive ? (
            <>
              <span className="h-2 w-2 animate-pulse rounded-full bg-emerald-400" />
              <Pause className="h-3 w-3" />
              Live
            </>
          ) : (
            <>
              <Play className="h-3 w-3" />
              Paused
            </>
          )}
        </button>

        {/* Send Real Data Trigger */}
        <button
          type="button"
          onClick={onOpenSendModal}
          className="flex items-center gap-1.5 rounded-md border border-[#283348] bg-[#121826] px-2.5 py-1.5 text-xs font-medium text-slate-200 transition hover:border-sky-500/50 hover:text-sky-200"
        >
          <Send className="h-3 w-3 text-sky-400" />
          Send Real Data
        </button>
      </div>

      {/* Preset Chips Row */}
      <div className="mt-2 flex flex-wrap items-center gap-1.5 text-[11px]">
        <span className="text-slate-500">Presets:</span>
        {PRESET_QUERIES.map((p) => (
          <button
            key={p.label}
            type="button"
            onClick={() => {
              onDraftChange(p.query);
              onSubmitQuery(p.query);
            }}
            className="rounded border border-[#1F2738] bg-[#101522] px-2 py-0.5 font-mono text-[11px] text-slate-300 transition hover:border-sky-500/50 hover:text-sky-200"
          >
            {p.label}
          </button>
        ))}
        {draftQuery && (
          <button
            type="button"
            onClick={() => {
              onDraftChange("");
              onSubmitQuery("");
            }}
            className="rounded px-1.5 py-0.5 text-[11px] text-slate-500 hover:text-slate-200"
          >
            Clear
          </button>
        )}
        <span className="ml-auto hidden font-mono text-[10px] text-slate-600 lg:inline">
          / focus · Space pause · j/k navigate · Enter trace · Esc close
        </span>
      </div>
    </header>
  );
}
