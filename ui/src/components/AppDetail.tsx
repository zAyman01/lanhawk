import { useEffect, useMemo, useState } from "react";
import { motion } from "framer-motion";
import { X } from "lucide-react";
import type uPlot from "uplot";
import { api, errorText, onLanEvent, onResync } from "../api";
import { bytes } from "../format";
import { bucketStart, rangeBucket, rangeStart } from "../usage";
import type { AppUsage, UsagePoint, UsageRange } from "../types";
import { AppIcon } from "./AppIcon";
import { Chart, axis, cssVar } from "./Chart";

/** Adds a tick's bytes for one app to its bucket. */
function addPoint(points: UsagePoint[], start: number, bytesIn: number, bytesOut: number): UsagePoint[] {
  const i = points.findIndex((p) => p.start === start);
  if (i < 0) return [...points, { start, bytes_in: bytesIn, bytes_out: bytesOut }].sort((a, b) => a.start - b.start);
  const next = [...points];
  next[i] = { start, bytes_in: points[i]!.bytes_in + bytesIn, bytes_out: points[i]!.bytes_out + bytesOut };
  return next;
}

interface Props {
  app: AppUsage;
  range: UsageRange;
  onClose: () => void;
}

/** One app's hourly (daily for 30 days) download and upload. */
export function AppDetail({ app, range, onClose }: Props) {
  const [points, setPoints] = useState<UsagePoint[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const bucket = rangeBucket(range);

  useEffect(() => {
    let live = true;
    let fetchedAt = Infinity;
    const load = () => {
      const started = Date.now();
      fetchedAt = Infinity;
      api
        .usageApp(app.app_id, range)
        .then((p) => {
          if (!live) return;
          fetchedAt = started;
          setPoints(p);
          setError(null);
        })
        .catch((e: unknown) => live && setError(errorText(e)));
    };
    load();
    const unResync = onResync(load);
    const unEvent = onLanEvent((e) => {
      if (e.type !== "usage_tick" || e.data.at < fetchedAt) return;
      const mine = e.data.apps.find((a) => a.app_id === app.app_id);
      if (!mine) return;
      const start = bucketStart(bucket, e.data.at);
      setPoints((p) => (p ? addPoint(p, start, mine.bytes_in, mine.bytes_out) : p));
    });
    return () => {
      live = false;
      void unResync.then((f) => f());
      void unEvent.then((f) => f());
    };
  }, [app.app_id, range, bucket]);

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

  const data = useMemo<uPlot.AlignedData | null>(() => {
    if (!points) return null;
    // Zero-fill so idle hours read as zero, not as a line between busy ones.
    const have = new Map(points.map((p) => [p.start, p]));
    const xs: number[] = [];
    const now = Date.now();
    for (let t = rangeStart(range, now); t <= now; ) {
      xs.push(t);
      const d = new Date(t);
      if (bucket === "hour") d.setTime(t + 3_600_000);
      else d.setDate(d.getDate() + 1);
      t = d.getTime();
    }
    for (const p of points) if (!xs.includes(p.start)) xs.push(p.start);
    xs.sort((a, b) => a - b);
    return [
      xs,
      xs.map((x) => have.get(x)?.bytes_in ?? 0),
      xs.map((x) => have.get(x)?.bytes_out ?? 0),
    ];
  }, [points, range, bucket]);

  const unit = bucket === "hour" ? "hour" : "day";
  return (
    <motion.aside
      layoutId={`app-${app.app_id}`}
      aria-label={`${app.name} usage`}
      className="w-[420px] shrink-0 rounded-card border border-line bg-surface p-5"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <AppIcon path={app.path} size={32} />
          <div className="min-w-0">
            <h2 className="truncate font-medium">{app.name}</h2>
            {app.path && <p className="truncate text-xs text-muted" title={app.path}>{app.path}</p>}
          </div>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="rounded-md p-1 text-muted hover:bg-surface-2 hover:text-fg"
        >
          <X size={16} aria-hidden />
        </button>
      </div>
      <dl className="mt-4 grid grid-cols-3 gap-2 text-sm">
        {(
          [
            ["Down", app.bytes_in],
            ["Up", app.bytes_out],
            ["Total", app.bytes_in + app.bytes_out],
          ] as const
        ).map(([k, v]) => (
          <div key={k} className="rounded-lg bg-surface-2 p-2">
            <dt className="text-muted">{k}</dt>
            <dd className="font-medium tabular-nums">{bytes(v)}</dd>
          </div>
        ))}
      </dl>
      <h3 className="mt-5 mb-2 text-sm text-muted">By {unit}</h3>
      {error ? (
        <p className="text-sm text-bad">{error}</p>
      ) : !data ? (
        <div className="h-[180px] animate-pulse rounded bg-surface-2" />
      ) : (
        <figure>
          <Chart options={options} data={data} height={180} />
          <figcaption className="sr-only">
            {`${app.name}: ${bytes(app.bytes_in)} down and ${bytes(app.bytes_out)} up, shown per ${unit}.`}
          </figcaption>
        </figure>
      )}
    </motion.aside>
  );
}
