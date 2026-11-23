import { useEffect, useMemo, useState } from "react";
import type uPlot from "uplot";
import { api, errorText, onResync } from "../api";
import { DAY, ms, pct } from "../format";
import { PING_TARGETS, targetLabel } from "../metrics";
import type { SampleRollup } from "../types";
import { Chart, axis, cssVar, seriesColors } from "./Chart";
import { LatencyChart } from "./LatencyChart";

type Range = "live" | "24h" | "7d";

const RANGES: readonly { id: Range; label: string; span: number }[] = [
  { id: "live", label: "Live", span: 0 },
  { id: "24h", label: "24 h", span: DAY },
  { id: "7d", label: "7 d", span: 7 * DAY },
];

/** Ping targets in the rollups, fixed ones first. */
function rollupTargets(rows: readonly SampleRollup[]): string[] {
  const seen = new Set(rows.filter((r) => r.kind === "ping").map((r) => r.target));
  const fixed = (PING_TARGETS as readonly string[]).filter((t) => seen.has(t));
  return [...fixed, ...[...seen].filter((t) => !fixed.includes(t)).sort()];
}

/** x = hour starts; one avg_ms array per target, then loss % per hour. */
export function alignRollups(rows: readonly SampleRollup[], targets: string[]): uPlot.AlignedData {
  const ping = rows.filter((r) => r.kind === "ping");
  const xs = [...new Set(ping.map((r) => r.start))].sort((a, b) => a - b);
  const index = new Map(xs.map((x, i) => [x, i]));
  const ys = targets.map(() => new Array<number | null>(xs.length).fill(null));
  const count = new Array<number>(xs.length).fill(0);
  const lost = new Array<number>(xs.length).fill(0);
  for (const r of ping) {
    const i = index.get(r.start)!;
    const t = targets.indexOf(r.target);
    if (t >= 0) ys[t]![i] = r.avg_ms;
    count[i]! += r.count;
    lost[i]! += r.lost;
  }
  const loss = count.map((c, i) => (c > 0 ? (lost[i]! / c) * 100 : null));
  return [xs, ...ys, loss];
}

function historySummary(rows: readonly SampleRollup[], targets: string[], label: string): string {
  const ping = rows.filter((r) => r.kind === "ping");
  if (ping.length === 0) return `No history for the last ${label} yet.`;
  const parts = targets.map((t) => {
    const rs = ping.filter((r) => r.target === t && r.avg_ms !== null);
    const n = rs.reduce((a, r) => a + (r.count - r.lost), 0);
    const avg = n > 0 ? rs.reduce((a, r) => a + r.avg_ms! * (r.count - r.lost), 0) / n : null;
    return `${targetLabel(t)} average ${ms(avg)}`;
  });
  const total = ping.reduce((a, r) => a + r.count, 0);
  const lost = ping.reduce((a, r) => a + r.lost, 0);
  return `Last ${label}: ${parts.join(", ")}. Loss ${pct(total ? lost / total : null)}.`;
}

function RollupChart({ range }: { range: Exclude<Range, "live"> }) {
  const span = RANGES.find((r) => r.id === range)!;
  const [rows, setRows] = useState<SampleRollup[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const load = () => {
      const to = Date.now();
      api
        .sampleRollups("hour", to - span.span, to)
        .then((r) => live && (setRows(r), setError(null)))
        .catch((e: unknown) => live && setError(errorText(e)));
    };
    load();
    const unlisten = onResync(load);
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [span.span]);

  const targets = useMemo(() => (rows ? rollupTargets(rows) : []), [rows]);
  const signature = targets.join("|");
  const options = useMemo<Omit<uPlot.Options, "width" | "height">>(() => {
    const colors = seriesColors();
    return {
      ms: 1,
      cursor: { drag: { x: false, y: false } },
      scales: {
        y: { range: (_u, _min, max) => [0, Math.max(10, (max ?? 0) * 1.15)] },
        loss: { range: [0, 100] },
      },
      axes: [
        axis(),
        axis({ size: 52, values: (_u, v) => v.map((n) => `${n} ms`) }),
        axis({ scale: "loss", side: 1, size: 44, grid: { show: false }, values: (_u, v) => v.map((n) => `${n}%`) }),
      ],
      series: [
        {},
        ...signature
          .split("|")
          .filter(Boolean)
          .map((t, i) => ({
            label: targetLabel(t),
            stroke: colors[i % colors.length],
            width: 1.5,
            points: { show: false },
            value: (_u: uPlot, v: number | null) => ms(v),
          })),
        {
          label: "Loss",
          scale: "loss",
          stroke: cssVar("--bad"),
          fill: `color-mix(in srgb, ${cssVar("--bad")} 15%, transparent)`,
          width: 1,
          points: { show: false },
          value: (_u: uPlot, v: number | null) => (v === null ? "—" : `${v.toFixed(1)}%`),
        },
      ],
    };
  }, [signature]);
  const data = useMemo(() => (rows ? alignRollups(rows, targets) : null), [rows, targets]);

  if (error) return <p className="py-8 text-sm text-bad">{error}</p>;
  if (!rows || !data) return <div className="h-[220px] animate-pulse rounded bg-surface-2" />;
  if (rows.length === 0) {
    return (
      <p className="grid h-[220px] place-items-center text-sm text-muted">
        No history yet. Hourly history is recorded by the background service.
      </p>
    );
  }
  return (
    <figure>
      <Chart key={signature} options={options} data={data} height={220} />
      <figcaption className="sr-only">{historySummary(rows, targets, span.label)}</figcaption>
    </figure>
  );
}

/** Latency card with a Live | 24 h | 7 d toggle. */
export function HistoryChart() {
  const [range, setRange] = useState<Range>("live");
  return (
    <div className="rounded-card border border-line bg-surface p-5">
      <div className="mb-3 flex items-center justify-between">
        <h2 className="font-medium">Latency</h2>
        <div role="radiogroup" aria-label="Time range" className="flex rounded-lg bg-surface-2 p-0.5 text-sm">
          {RANGES.map((r) => (
            <button
              key={r.id}
              type="button"
              role="radio"
              aria-checked={range === r.id}
              onClick={() => setRange(r.id)}
              className={`rounded-md px-3 py-1 ${range === r.id ? "bg-surface text-fg shadow-sm" : "text-muted hover:text-fg"}`}
            >
              {r.label}
            </button>
          ))}
        </div>
      </div>
      {range === "live" ? <LatencyChart /> : <RollupChart key={range} range={range} />}
    </div>
  );
}
