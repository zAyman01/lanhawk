import { useMemo } from "react";
import type { Aligned } from "../chartData";
import { clock, shortDate } from "../format";
import { Chart, legend, legendValue, type ChartOptions } from "./Chart";

export interface Line {
  label: string;
  /** Place in the chart palette. */
  color: number;
}

interface Props {
  lines: readonly Line[];
  data: Aligned;
  format: (n: number) => string;
  /** The value axis reaches at least this far, so small changes look small. */
  floor: number;
  /** Shows the time up to now, this long; otherwise what the data covers. */
  window?: number;
  /** Fills below the line; for a single line. */
  area?: boolean;
  height?: number;
  summary: string;
  stale?: boolean;
}

/** Values over time. */
export function LineChart({ lines, data, format, floor, window, area, height = 220, summary, stale }: Props) {
  // The plot is built from this text, so equal lines in a new array keep it.
  const signature = JSON.stringify(lines);
  const options = useMemo<ChartOptions>(
    () => (p) => {
      const all = JSON.parse(signature) as Line[];
      return {
        scales: {
          x: window ? { range: () => [Date.now() - window, Date.now()] } : {},
          y: { range: (_u, _min, max) => [0, Math.max(floor, (max ?? 0) * 1.1)] },
        },
        legend: legend(p, all.map((l) => l.color)),
        series: [
          { label: "Time", value: legendValue((t) => `${shortDate(t)}, ${clock(t)}`) },
          ...all.map(({ label, color }) => ({
            label,
            stroke: p.series(color),
            fill: area ? `color-mix(in srgb, ${p.series(color)} 12%, transparent)` : undefined,
            width: 2,
            points: { show: false },
            value: legendValue(format),
          })),
        ],
      };
    },
    [signature, format, floor, window, area],
  );
  return <Chart options={options} data={data} format={format} height={height} summary={summary} stale={stale} />;
}
