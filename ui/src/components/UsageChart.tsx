import { useMemo, useRef } from "react";
import type uPlot from "uplot";
import { bytes } from "../format";
import type { UsageSeries } from "../types";
import { Chart, axis, cssVar, seriesColors } from "./Chart";

/** Nine distinct series colours from the tokens, then fixed hues; "Other" is grey. */
export function usageColors(): string[] {
  return [...seriesColors(), "#f472b6", "#2dd4bf", "#fb923c", "#a3e635"];
}

function colorFor(i: number, isOther: boolean): string {
  return isOther ? cssVar("--text-muted") : usageColors()[i % usageColors().length]!;
}

function summaryText(s: UsageSeries): string {
  const sums = s.series.map((x) => ({ name: x.name, sum: x.totals.reduce((a, b) => a + b, 0) }));
  const all = sums.reduce((a, x) => a + x.sum, 0);
  if (all === 0) return "No network activity in this range.";
  const top = [...sums].sort((a, b) => b.sum - a.sum)[0]!;
  return `${bytes(all)} in total. Top app: ${top.name}, ${bytes(top.sum)}.`;
}

/** Stacked area of the top apps plus Other; the legend scrubs per bucket. */
export function UsageChart({ series }: { series: UsageSeries }) {
  const raw = useRef(series);
  raw.current = series;
  const signature = `${series.bucket}|${series.series.map((x) => x.app_id ?? "other").join(",")}`;

  const options = useMemo<Omit<uPlot.Options, "width" | "height">>(() => {
    const s = raw.current;
    // Cumulative series are drawn from the top of the stack down, so each
    // app's band paints over the ones above it.
    const order = s.series.map((_, i) => s.series.length - 1 - i);
    return {
      ms: 1,
      cursor: { drag: { x: false, y: false } },
      scales: { y: { range: (_u, _min, max) => [0, Math.max(1, (max ?? 0) * 1.1)] } },
      axes: [axis(), axis({ size: 64, values: (_u, v) => v.map((n) => bytes(n)) })],
      series: [
        {},
        ...order.map((i) => {
          const x = s.series[i]!;
          const c = colorFor(i, x.app_id === null);
          return {
            label: x.name,
            stroke: c,
            fill: `color-mix(in srgb, ${c} 55%, transparent)`,
            width: 1,
            points: { show: false },
            value: (_u: uPlot, _v: number | null, _si: number, di: number | null) =>
              di === null ? "—" : bytes(raw.current.series[i]?.totals[di] ?? 0),
          };
        }),
      ],
    };
    // Rebuilt only when the set of series changes; data updates go through setData.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);

  const data = useMemo<uPlot.AlignedData>(() => {
    const n = series.series.length;
    const cum: number[][] = [];
    for (let i = 0; i < n; i++) {
      const own = series.series[i]!.totals;
      cum.push(own.map((v, k) => v + (i > 0 ? cum[i - 1]![k]! : 0)));
    }
    return [series.starts, ...cum.reverse()];
  }, [series]);

  return (
    <figure>
      <Chart key={signature} options={options} data={data} height={240} />
      <figcaption className="sr-only">{summaryText(series)}</figcaption>
    </figure>
  );
}
