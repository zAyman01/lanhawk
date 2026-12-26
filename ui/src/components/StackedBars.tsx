import { useMemo, useRef } from "react";
import uPlot from "uplot";
import { stack } from "../chartData";
import { bytes, clock, DAY, dayLabel, HOUR, shortDate } from "../format";
import type { RollupBucket } from "../types";
import { Chart, legend, legendValue, type ChartOptions } from "./Chart";

export interface Stack {
  label: string;
  /** Place in the chart palette; null is the grey "Other". */
  color: number | null;
  values: readonly number[];
}

interface Props {
  /** Start of each hour or day. */
  starts: number[];
  bucket: RollupBucket;
  /** Bottom to top. */
  stacks: readonly Stack[];
  height?: number;
  summary: string;
  stale?: boolean;
}

/** Up to this many bars leave room for a gap between their parts. */
const ROOMY = 60;
const drawBars = uPlot.paths.bars!({ size: [0.78, 24, 1], radius: 0 });
/** Rounded where the bar ends, straight where it stands. */
const drawTop = uPlot.paths.bars!({ size: [0.78, 24, 1], radius: [0.2, 0] });

/** Bytes per hour or day as bars, split into parts. */
export function StackedBars({ starts, bucket, stacks, height = 220, summary, stale }: Props) {
  const own = useRef(stacks);
  own.current = stacks;
  const half = (bucket === "day" ? DAY : HOUR) / 2;
  const roomy = starts.length <= ROOMY;
  const signature = JSON.stringify(stacks.map(({ label, color }) => ({ label, color })));

  const options = useMemo<ChartOptions>(
    () => (p) => {
      const parts = JSON.parse(signature) as Pick<Stack, "label" | "color">[];
      return {
        cursor: { y: false, points: { show: false }, drag: { x: false, y: false } },
        scales: {
          x: { range: (_u, min, max) => [min - half, max + half] },
          y: { range: (_u, _min, max) => [0, Math.max(1_000, (max ?? 0) * 1.1)] },
        },
        legend: legend(p, parts.map((x) => x.color)),
        series: [
          {
            label: bucket === "day" ? "Day" : "Hour",
            value: legendValue(bucket === "day" ? dayLabel : (t) => `${shortDate(t)}, ${clock(t)}`),
          },
          ...parts.map(({ label, color }, i) => ({
            label,
            stroke: p.surface,
            fill: p.series(color),
            width: roomy ? 1 : 0,
            paths: i === parts.length - 1 ? drawTop : drawBars,
            points: { show: false },
            // The plot holds running sums; the legend shows the part itself.
            value: (_u: uPlot, _sum: number, _series: number, idx: number | null) =>
              idx === null ? "" : bytes(own.current[i]?.values[idx] ?? 0),
          })),
        ],
        // Each part is drawn from the top of the one below it.
        bands: parts.slice(1).map((_, i) => ({ series: [i + 2, i + 1] })),
      };
    },
    [signature, bucket, half, roomy],
  );
  const data = useMemo<uPlot.AlignedData>(() => [starts, ...stack(stacks.map((s) => s.values))], [starts, stacks]);
  return <Chart options={options} data={data} format={bytes} height={height} summary={summary} stale={stale} />;
}
