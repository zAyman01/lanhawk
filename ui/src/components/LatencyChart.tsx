import { useMemo } from "react";
import type uPlot from "uplot";
import { Chart, axis, seriesColors } from "./Chart";
import { MINUTE, ms, pct } from "../format";
import { PING_TARGETS, seriesKey, targetLabel, useSeries, type Series } from "../metrics";
import type { Sample } from "../types";

const WINDOW_MS = 5 * MINUTE;

/** Ping targets present in the series, fixed ones first. */
export function pingTargets(series: Series): string[] {
  const extra = [...series.keys()]
    .filter((k) => k.startsWith("ping:"))
    .map((k) => k.slice(5))
    .filter((t) => !(PING_TARGETS as readonly string[]).includes(t))
    .sort();
  return [...PING_TARGETS, ...extra];
}

/** One x axis (sample times) with one y array per target; lost = gap. */
export function alignPing(series: Series, targets: string[], from: number): uPlot.AlignedData {
  const lists = targets.map((t) => (series.get(seriesKey("ping", t)) ?? []).filter((s) => s.ts >= from));
  const xs = [...new Set(lists.flatMap((l) => l.map((s) => s.ts)))].sort((a, b) => a - b);
  const index = new Map(xs.map((x, i) => [x, i]));
  const ys = lists.map((l) => {
    const y: (number | null)[] = new Array(xs.length).fill(null);
    for (const s of l) y[index.get(s.ts)!] = s.ms;
    return y;
  });
  return [xs, ...ys];
}

function latestOf(list: readonly Sample[] | undefined): Sample | null {
  return list?.length ? list[list.length - 1]! : null;
}

/** Screen-reader text: "Gateway 3 ms, 1.1.1.1 12 ms, 8.8.8.8 14 ms. Loss 0%." */
export function latencySummary(series: Series, targets: string[]): string {
  const latest = targets.map((t) => [t, latestOf(series.get(seriesKey("ping", t)))] as const);
  const parts = latest.filter(([, s]) => s).map(([t, s]) => `${targetLabel(t)} ${ms(s!.ms)}`);
  if (parts.length === 0) return "No latency samples yet.";
  const loss = Math.max(...latest.map(([, s]) => s?.loss ?? 0));
  return `${parts.join(", ")}. Loss ${pct(loss)}.`;
}

/** Live ping latency per target over the last 5 minutes. */
export function LatencyChart() {
  const series = useSeries();
  const targets = pingTargets(series);
  const signature = targets.join("|");

  const options = useMemo<Omit<uPlot.Options, "width" | "height">>(() => {
    const colors = seriesColors();
    const names = signature.split("|");
    return {
      ms: 1,
      legend: { show: true },
      cursor: { drag: { x: false, y: false } },
      scales: {
        x: { time: true, range: () => [Date.now() - WINDOW_MS, Date.now()] },
        y: { range: (_u, _min, max) => [0, Math.max(10, (max ?? 0) * 1.15)] },
      },
      axes: [axis(), axis({ size: 52, values: (_u, v) => v.map((n) => `${n} ms`) })],
      series: [
        {},
        ...names.map((t, i) => ({
          label: targetLabel(t),
          stroke: colors[i % colors.length],
          width: 1.5,
          points: { show: false },
          value: (_u: uPlot, v: number | null) => ms(v),
        })),
      ],
    };
  }, [signature]);

  const data = useMemo(
    () => alignPing(series, signature.split("|"), Date.now() - WINDOW_MS),
    [series, signature],
  );

  return (
    <figure>
      <Chart options={options} data={data} height={220} />
      <figcaption className="sr-only">{latencySummary(series, targets)}</figcaption>
    </figure>
  );
}
