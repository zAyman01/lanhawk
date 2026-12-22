import { useMemo } from "react";
import type uPlot from "uplot";
import { bytes } from "../format";
import { useLiveUsage } from "../usage";
import { addPoint, bucketStart, fillPoints, rangeBucket } from "../usageMath";
import type { LanEvent, UsagePoint, UsageRange } from "../types";
import { Chart, axis, cssVar } from "./Chart";

/** What a tick adds, and an instant inside its bucket. */
export interface PointTick {
  at: number;
  bytes_in: number;
  bytes_out: number;
}

interface Props {
  /** Identifies what `load` fetches; the chart reloads when it changes. */
  id: string;
  name: string;
  range: UsageRange;
  load: () => Promise<UsagePoint[]>;
  /** This app's or device's part of an event, if any. */
  tick: (e: LanEvent) => PointTick | null;
  height?: number;
}

/** Download and upload of one app or device, per hour (per day for 30 days). */
export function UsageHistory({ id, name, range, load, tick, height = 180 }: Props) {
  const bucket = rangeBucket(range);
  const { data: points, error } = useLiveUsage<UsagePoint[]>(`${id}:${range}`, load, (p, e) => {
    const t = tick(e);
    return t ? addPoint(p, bucketStart(bucket, t.at), t) : p;
  });

  const options = useMemo<Omit<uPlot.Options, "width" | "height">>(
    () => ({
      ms: 1,
      cursor: { drag: { x: false, y: false } },
      scales: { y: { range: (_u, _min, max) => [0, Math.max(1, (max ?? 0) * 1.1)] } },
      axes: [axis(), axis({ size: 64, values: (_u, v) => v.map((n) => bytes(n)) })],
      series: [
        {},
        {
          label: "Down",
          stroke: cssVar("--accent"),
          fill: `color-mix(in srgb, ${cssVar("--accent")} 30%, transparent)`,
          width: 1.5,
          points: { show: false },
          value: (_u: uPlot, v: number | null) => (v === null ? "—" : bytes(v)),
        },
        {
          label: "Up",
          stroke: cssVar("--good"),
          width: 1.5,
          points: { show: false },
          value: (_u: uPlot, v: number | null) => (v === null ? "—" : bytes(v)),
        },
      ],
    }),
    [],
  );

  const filled = useMemo(() => (points ? fillPoints(points, range) : null), [points, range]);
  const data = useMemo<uPlot.AlignedData | null>(
    () =>
      filled && [
        filled.map((p) => p.start),
        filled.map((p) => p.bytes_in),
        filled.map((p) => p.bytes_out),
      ],
    [filled],
  );

  if (error) return <p className="text-sm text-bad">{error}</p>;
  if (!filled || !data) return <div className="animate-pulse rounded bg-surface-2" style={{ height }} />;
  const sum = (key: "bytes_in" | "bytes_out") => bytes(filled.reduce((a, p) => a + p[key], 0));
  return (
    <figure>
      <Chart options={options} data={data} height={height} />
      <figcaption className="sr-only">
        {`${name}: ${sum("bytes_in")} down and ${sum("bytes_out")} up, shown per ${bucket}.`}
      </figcaption>
    </figure>
  );
}
