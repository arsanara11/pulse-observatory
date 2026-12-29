export function formatTimestamp(ms: number): string {
  const d = new Date(ms);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  const ss = String(d.getSeconds()).padStart(2, "0");
  const mmm = String(d.getMilliseconds()).padStart(3, "0");
  return `${hh}:${mm}:${ss}.${mmm}`;
}

export function formatShortTime(ms: number): string {
  const d = new Date(ms);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  const ss = String(d.getSeconds()).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

export function formatDuration(ms: number): string {
  if (ms >= 1000) {
    return `${(ms / 1000).toFixed(2)}s`;
  }
  if (ms >= 100) {
    return `${ms.toFixed(0)}ms`;
  }
  return `${ms.toFixed(1)}ms`;
}

export function formatCompactCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`;
  return String(n);
}

const SERVICE_PALETTE: Record<string, string> = {
  "api-gateway": "#38BDF8",
  auth: "#A78BFA",
  checkout: "#34D399",
  inventory: "#FBBF24",
  payment: "#FB7185",
  postgres: "#60A5FA",
  "my-custom-app": "#2DD4BF",
};

const FALLBACK_COLORS = [
  "#38BDF8",
  "#34D399",
  "#FBBF24",
  "#A78BFA",
  "#FB7185",
  "#2DD4BF",
  "#818CF8",
];

export function serviceColor(service: string): string {
  if (SERVICE_PALETTE[service]) {
    return SERVICE_PALETTE[service];
  }
  let hash = 0;
  for (let i = 0; i < service.length; i++) {
    hash = (hash * 31 + service.charCodeAt(i)) | 0;
  }
  return FALLBACK_COLORS[Math.abs(hash) % FALLBACK_COLORS.length];
}
