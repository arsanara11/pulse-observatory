import { useState } from "react";
import { Check, Copy, Send, X } from "lucide-react";
import { ingestEvents } from "../lib/api";

interface SendDataModalProps {
  onClose: () => void;
  onFilterCustomApp: () => void;
}

export function SendDataModal({
  onClose,
  onFilterCustomApp,
}: SendDataModalProps) {
  const [tab, setTab] = useState<"curl" | "fetch">("curl");
  const [copied, setCopied] = useState(false);
  const [sending, setSending] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const endpoint = `${window.location.origin}/api/v1/ingest`;

  const curlSnippet = `curl -X POST "${endpoint}" \\
  -H "Content-Type: application/json" \\
  -d '[{
    "service": "my-custom-app",
    "level": "ERROR",
    "operation": "POST /orders",
    "duration_ms": 512.4,
    "status_code": 500,
    "region": "ap-southeast",
    "message": "Upstream payment gateway timeout",
    "attributes": { "env": "demo", "order_id": "ord_live_01" }
  }]'`;

  const fetchSnippet = `await fetch("${endpoint}", {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify([{
    service: "my-custom-app",
    level: "ERROR",
    operation: "POST /orders",
    duration_ms: 512.4,
    status_code: 500,
    region: "ap-southeast",
    message: "Upstream payment gateway timeout",
    attributes: { env: "demo", order_id: "ord_live_01" }
  }])
});`;

  const activeSnippet = tab === "curl" ? curlSnippet : fetchSnippet;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(activeSnippet);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard errors
    }
  };

  const handleSendTest = async () => {
    setSending(true);
    setError(null);
    setResult(null);
    try {
      const resp = await ingestEvents([
        {
          service: "my-custom-app",
          level: "ERROR",
          operation: "POST /orders",
          duration_ms: Number((320 + Math.random() * 280).toFixed(1)),
          status_code: 500,
          region: "ap-southeast",
          message: "Live test event ingested from Pulse UI",
          attributes: { env: "demo", source: "send-real-data-modal" },
        },
      ]);
      setResult(`202 Accepted · seq_id #${resp.first_seq_id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to send event");
    } finally {
      setSending(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs"
      onClick={onClose}
    >
      <div
        className="w-full max-w-2xl rounded-lg border border-[#283348] bg-[#0D121C] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2738] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              Send Real Telemetry via HTTP Ingest
            </h2>
            <p className="mt-0.5 text-xs text-slate-400">
              POST 1–500 JSON events (max 1MB) to{" "}
              <code className="text-sky-300">/api/v1/ingest</code>. Missing IDs and timestamps are auto-populated.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="p-4">
          <div className="mb-2 flex items-center justify-between">
            <div className="flex gap-1 rounded border border-[#1F2738] bg-[#080A0F] p-0.5 text-xs">
              <button
                type="button"
                onClick={() => setTab("curl")}
                className={`rounded px-2.5 py-1 font-mono ${
                  tab === "curl"
                    ? "bg-slate-800 text-sky-300"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                curl
              </button>
              <button
                type="button"
                onClick={() => setTab("fetch")}
                className={`rounded px-2.5 py-1 font-mono ${
                  tab === "fetch"
                    ? "bg-slate-800 text-sky-300"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                JavaScript fetch
              </button>
            </div>

            <button
              type="button"
              onClick={handleCopy}
              className="flex items-center gap-1 rounded border border-[#283348] bg-[#121826] px-2.5 py-1 text-xs text-slate-300 hover:text-white"
            >
              {copied ? (
                <>
                  <Check className="h-3.5 w-3.5 text-emerald-400" />
                  Copied
                </>
              ) : (
                <>
                  <Copy className="h-3.5 w-3.5" />
                  Copy
                </>
              )}
            </button>
          </div>

          <pre className="overflow-x-auto rounded border border-[#1F2738] bg-[#080A0F] p-3 font-mono text-[11.5px] leading-relaxed text-slate-200">
            {activeSnippet}
          </pre>

          <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-[#1F2738] pt-3">
            <div className="font-mono text-xs">
              {result && <span className="text-emerald-400">{result}</span>}
              {error && <span className="text-rose-400">{error}</span>}
              {!result && !error && (
                <span className="text-slate-500">
                  Test live ingestion directly from your browser
                </span>
              )}
            </div>

            <div className="flex items-center gap-2">
              {result && (
                <button
                  type="button"
                  onClick={() => {
                    onFilterCustomApp();
                    onClose();
                  }}
                  className="rounded border border-sky-500/40 bg-sky-500/15 px-3 py-1.5 text-xs font-medium text-sky-200 hover:bg-sky-500/25"
                >
                  Filter service:my-custom-app
                </button>
              )}
              <button
                type="button"
                disabled={sending}
                onClick={handleSendTest}
                className="flex items-center gap-1.5 rounded bg-sky-500 px-3 py-1.5 text-xs font-semibold text-slate-950 hover:bg-sky-400 disabled:opacity-50"
              >
                <Send className="h-3.5 w-3.5" />
                {sending ? "Sending..." : "Send Test Event"}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
