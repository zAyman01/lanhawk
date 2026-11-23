import { useEffect, useState } from "react";
import { api, errorText } from "../api";
import { DAY, span } from "../format";
import type { PresenceInterval } from "../types";

const DAYS = 7;

/** Last 7 days of online intervals as SVG bars, with a text summary. */
export function PresenceTimeline({ deviceId, version }: { deviceId: number; version: unknown }) {
  const [data, setData] = useState<{ to: number; intervals: PresenceInterval[] } | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const to = Date.now();
    api
      .devicePresence(deviceId, to - DAYS * DAY, to)
      .then((intervals) => live && (setData({ to, intervals }), setError(null)))
      .catch((e: unknown) => live && setError(errorText(e)));
    return () => {
      live = false;
    };
    // `version` changes when the device changes (online, merge), refetching.
  }, [deviceId, version]);

  if (error) return <p className="text-sm text-bad">{error}</p>;
  if (!data) return <div className="h-10 animate-pulse rounded bg-surface-2" />;

  const from = data.to - DAYS * DAY;
  const bars = data.intervals.map(([s, e]) => [Math.max(s, from), Math.min(e ?? data.to, data.to)]);
  const total = bars.reduce((sum, [s, e]) => sum + Math.max(0, e! - s!), 0);
  const x = (t: number) => ((t - from) / (DAYS * DAY)) * 100;
  const summary =
    data.intervals.length === 0
      ? "No history yet. History is recorded by the background service."
      : `Online ${span(total)} in the last 7 days`;

  return (
    <figure>
      <svg
        viewBox="0 0 100 10"
        preserveAspectRatio="none"
        className="h-10 w-full rounded bg-surface-2"
        aria-hidden
      >
        {Array.from({ length: DAYS - 1 }, (_, i) => (
          <line
            key={i}
            x1={((i + 1) / DAYS) * 100}
            x2={((i + 1) / DAYS) * 100}
            y1={0}
            y2={10}
            stroke="var(--border)"
            strokeWidth={0.2}
          />
        ))}
        {bars.map(([s, e], i) => (
          <rect
            key={i}
            x={x(s!)}
            width={Math.max(0.3, x(e!) - x(s!))}
            y={2}
            height={6}
            rx={0.5}
            fill="var(--good)"
          />
        ))}
      </svg>
      <figcaption className="mt-1 flex justify-between text-xs text-muted">
        <span>7 days ago</span>
        <span>{summary}</span>
        <span>Now</span>
      </figcaption>
    </figure>
  );
}
