import initWasm, {
  analyze_query,
  autocomplete_query,
} from "../wasm/pulse_query";
import type { AnalysisOutput, SchemaResponse, Suggestion } from "./types";

let initPromise: Promise<void> | null = null;
let ready = false;

export function ensurePqlWasm(): Promise<void> {
  if (!initPromise) {
    initPromise = initWasm()
      .then(() => {
        ready = true;
      })
      .catch((err) => {
        initPromise = null;
        throw err;
      });
  }
  return initPromise;
}

export function isPqlWasmReady(): boolean {
  return ready;
}

export function analyzePqlSync(input: string): AnalysisOutput {
  if (!ready) {
    return {
      tokens: [],
      diagnostics: [],
      has_pipeline: input.includes("|"),
      parse_time_us: 0,
    };
  }
  const t0 = performance.now();
  const res = analyze_query(input) as AnalysisOutput;
  const measuredUs = Math.max(1, Math.round((performance.now() - t0) * 1000));
  return {
    tokens: res?.tokens ?? [],
    diagnostics: res?.diagnostics ?? [],
    has_pipeline: Boolean(res?.has_pipeline),
    parse_time_us: measuredUs,
  };
}

export function autocompletePqlSync(
  input: string,
  cursorUtf16: number,
  schema: SchemaResponse
): Suggestion[] {
  if (!ready) return [];
  const res = autocomplete_query(input, cursorUtf16, JSON.stringify(schema)) as
    | Suggestion[]
    | null;
  return Array.isArray(res) ? res : [];
}
