import { useEffect, useRef, useState } from "react";
import { buildStreamWsUrl } from "../lib/api";
import type { WsBatchFrame } from "../lib/types";

interface UseLiveStreamOptions {
  query: string;
  enabled: boolean;
  onBatch: (frame: WsBatchFrame) => void;
}

export function useLiveStream({ query, enabled, onBatch }: UseLiveStreamOptions) {
  const [connected, setConnected] = useState(false);
  const [droppedTotal, setDroppedTotal] = useState(0);
  const onBatchRef = useRef(onBatch);
  onBatchRef.current = onBatch;

  useEffect(() => {
    if (!enabled) {
      setConnected(false);
      return;
    }

    let closed = false;
    let ws: WebSocket | null = null;
    let retryMs = 500;
    let retryTimer: number | null = null;

    const connect = () => {
      if (closed) return;
      const url = buildStreamWsUrl(query);
      ws = new WebSocket(url);

      ws.onopen = () => {
        if (closed) return;
        retryMs = 500;
        setConnected(true);
      };

      ws.onmessage = (evt) => {
        if (closed) return;
        try {
          const frame = JSON.parse(evt.data) as WsBatchFrame;
          if (frame.type === "batch") {
            if (frame.dropped_in_frame > 0) {
              setDroppedTotal((prev) => prev + frame.dropped_in_frame);
            }
            onBatchRef.current(frame);
          }
        } catch {
          // ignore malformed frame
        }
      };

      ws.onclose = () => {
        if (closed) return;
        setConnected(false);
        retryTimer = window.setTimeout(() => {
          retryMs = Math.min(retryMs * 1.8, 5000);
          connect();
        }, retryMs);
      };

      ws.onerror = () => {
        ws?.close();
      };
    };

    connect();

    return () => {
      closed = true;
      if (retryTimer !== null) window.clearTimeout(retryTimer);
      if (ws && ws.readyState < WebSocket.CLOSING) {
        ws.close();
      }
      setConnected(false);
    };
  }, [query, enabled]);

  return { connected, droppedTotal };
}
