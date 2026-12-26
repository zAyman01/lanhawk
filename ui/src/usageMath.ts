// Usage arithmetic without I/O, so `node --test` can run it.

import type {
  AppUsage,
  DeviceUsage,
  DeviceUsageTick,
  RollupBucket,
  SeriesRow,
  UsagePoint,
  UsageRange,
  UsageSeries,
  UsageSummary,
  UsageTick,
} from "./types";

export const total = (a: { bytes_in: number; bytes_out: number }) => a.bytes_in + a.bytes_out;

const HOUR = 3_600_000;

export const RANGE_DAYS: Record<UsageRange, number> = { today: 1, week: 7, month: 30 };

export function rangeBucket(range: UsageRange): RollupBucket {
  return range === "month" ? "day" : "hour";
}

/** Local midnight `days - 1` dates before `now`, as the helper computes it. */
export function rangeStart(range: UsageRange, now = Date.now()): number {
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - (RANGE_DAYS[range] - 1));
  return d.getTime();
}

/** Start of the local hour or local day containing `t`. */
export function bucketStart(bucket: RollupBucket, t: number): number {
  const d = new Date(t);
  if (bucket === "hour") d.setMinutes(0, 0, 0);
  else d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function nextBucket(bucket: RollupBucket, t: number): number {
  if (bucket === "hour") return t + HOUR;
  const d = new Date(t);
  d.setDate(d.getDate() + 1);
  return d.getTime();
}

/** Every hour or day from `from` to `to`, and those in `known` that this misses
 * (an hour can be shifted when the clocks change). */
function allBuckets(bucket: RollupBucket, from: number, to: number, known: readonly number[]): number[] {
  const starts = new Set(known);
  for (let t = bucketStart(bucket, from); t <= to; t = nextBucket(bucket, t)) starts.add(t);
  return [...starts].sort((a, b) => a - b);
}

/** Every bucket from `from` to `to`, zero where the store had no data. */
export function fillBuckets(s: UsageSeries, from: number, to: number): UsageSeries {
  const starts = allBuckets(s.bucket, from, to, s.starts);
  const at = new Map(starts.map((t, i) => [t, i]));
  return {
    bucket: s.bucket,
    starts,
    series: s.series.map((x) => {
      const totals = new Array<number>(starts.length).fill(0);
      s.starts.forEach((t, i) => (totals[at.get(t)!] = x.totals[i] ?? 0));
      return { ...x, totals };
    }),
  };
}

/** Adds bytes per app or device to one bucket; unlisted ids go to "Other". */
export function addToSeries(
  series: UsageSeries,
  at: number,
  rows: readonly { id: number | null; bytes: number }[],
): UsageSeries {
  const used = rows.filter((r) => r.bytes > 0);
  // Nothing moved: do not add an empty bucket to the chart.
  if (used.length === 0) return series;
  const start = bucketStart(series.bucket, at);
  let starts = series.starts;
  let list: SeriesRow[] = series.series.map((x) => ({ ...x, totals: [...x.totals] }));
  let i = starts.indexOf(start);
  if (i < 0) {
    starts = [...starts, start].sort((a, b) => a - b);
    i = starts.indexOf(start);
    for (const x of list) x.totals.splice(i, 0, 0);
  }
  for (const r of used) {
    let row = list.find((x) => x.id === r.id) ?? list.find((x) => x.id === null);
    if (!row) {
      row = { id: null, name: "Other", totals: new Array<number>(starts.length).fill(0) };
      list = [...list, row];
    }
    row.totals[i] = (row.totals[i] ?? 0) + r.bytes;
  }
  return { ...series, starts, series: list };
}

/** Adds one tick to the summary (re-sorted) and to its series bucket. */
export function applyTick(
  summary: UsageSummary,
  series: UsageSeries,
  tick: UsageTick,
): { summary: UsageSummary; series: UsageSeries } {
  const apps = new Map<number, AppUsage>(summary.apps.map((a) => [a.app_id, a]));
  for (const t of tick.apps) {
    const a = apps.get(t.app_id);
    apps.set(
      t.app_id,
      a ? { ...a, bytes_in: a.bytes_in + t.bytes_in, bytes_out: a.bytes_out + t.bytes_out } : t,
    );
  }
  return {
    summary: {
      ...summary,
      collecting: tick.collecting,
      apps: [...apps.values()].sort((a, b) => total(b) - total(a) || a.name.localeCompare(b.name)),
      other: {
        bytes_in: summary.other.bytes_in + tick.other.bytes_in,
        bytes_out: summary.other.bytes_out + tick.other.bytes_out,
      },
    },
    series: addToSeries(series, tick.at, [
      ...tick.apps.map((t) => ({ id: t.app_id, bytes: total(t) })),
      { id: null, bytes: total(tick.other) },
    ]),
  };
}

/** Adds one device tick to the totals (re-sorted) and to its series bucket. */
export function applyDeviceTick(
  devices: readonly DeviceUsage[],
  series: UsageSeries,
  tick: DeviceUsageTick,
): { devices: DeviceUsage[]; series: UsageSeries } {
  const all = new Map(devices.map((d) => [d.device_id, d]));
  for (const t of tick.devices) {
    const d = all.get(t.device_id);
    all.set(
      t.device_id,
      d ? { ...d, bytes_in: d.bytes_in + t.bytes_in, bytes_out: d.bytes_out + t.bytes_out } : t,
    );
  }
  return {
    devices: [...all.values()].sort((a, b) => total(b) - total(a)),
    series: addToSeries(
      series,
      tick.hour,
      tick.devices.map((t) => ({ id: t.device_id, bytes: total(t) })),
    ),
  };
}

/** Adds bytes to one bucket of a single app's or device's history. */
export function addPoint(
  points: readonly UsagePoint[],
  start: number,
  add: { bytes_in: number; bytes_out: number },
): UsagePoint[] {
  const i = points.findIndex((p) => p.start === start);
  if (i < 0) {
    return [...points, { start, bytes_in: add.bytes_in, bytes_out: add.bytes_out }].sort(
      (a, b) => a.start - b.start,
    );
  }
  const next = [...points];
  const p = points[i]!;
  next[i] = { start, bytes_in: p.bytes_in + add.bytes_in, bytes_out: p.bytes_out + add.bytes_out };
  return next;
}

/** Every bucket from `from` to `to`, zero where nothing was counted. */
export function fillPoints(
  points: readonly UsagePoint[],
  bucket: RollupBucket,
  from: number,
  to: number,
): UsagePoint[] {
  const have = new Map(points.map((p) => [p.start, p]));
  return allBuckets(bucket, from, to, [...have.keys()]).map(
    (start) => have.get(start) ?? { start, bytes_in: 0, bytes_out: 0 },
  );
}
