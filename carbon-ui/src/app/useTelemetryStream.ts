import { useEffect, useRef, useState } from 'react';
import type { TelemetrySnapshot } from '../lib/api';
import type { HistoryPoint } from '../pages/OverviewPage';

export function useTelemetryStream(enabled: boolean) {
  const [telemetry, setTelemetry] = useState<TelemetrySnapshot | null>(null);
  const [history, setHistory] = useState<HistoryPoint[]>([]);
  const lastNet = useRef<{ t: number; rx: number; tx: number } | null>(null);

  useEffect(() => {
    if (!enabled) return;
    const onSnap = (snap: TelemetrySnapshot) => {
      setTelemetry(snap);
      const now = Date.now();
      let rx = 0;
      let tx = 0;
      if (lastNet.current) {
        const dt = Math.max((now - lastNet.current.t) / 1000, 0.5);
        rx = Math.max(0, (snap.net_rx_bytes - lastNet.current.rx) / dt);
        tx = Math.max(0, (snap.net_tx_bytes - lastNet.current.tx) / dt);
      }
      lastNet.current = { t: now, rx: snap.net_rx_bytes, tx: snap.net_tx_bytes };
      const memPct = snap.memory.total_kb ? (snap.memory.used_kb / snap.memory.total_kb) * 100 : 0;
      const time = new Date(now).toLocaleTimeString([], {
        hour12: false,
        minute: '2-digit',
        second: '2-digit',
      });
      setHistory((prev) => [...prev.slice(-149), { time, cpu: snap.cpu_percent, mem: memPct, rx, tx }]);
    };

    const es = new EventSource('/api/telemetry/stream', { withCredentials: true });
    es.onmessage = (ev) => {
      try {
        onSnap(JSON.parse(ev.data) as TelemetrySnapshot);
      } catch {
        // Ignore malformed SSE frames so the stream keeps running.
      }
    };
    return () => es.close();
  }, [enabled]);

  return { telemetry, history };
}
