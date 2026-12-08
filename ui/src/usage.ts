// Per-app usage for one range: fetched on range change and on
// `lanhawk://resync`, then kept live by `usage_tick` events.

import { useEffect, useState } from "react";
import { api, errorText, onLanEvent, onResync } from "./api";
import { HOUR } from "./format";
import type {
  AppSeries,
  AppUsage,
  RollupBucket,
  UsageRange,
  UsageSeries,
  UsageSummary,
  UsageTick,
} from "./types";

const total = (a: { bytes_in: number; bytes_out: number }) => a.bytes_in + a.bytes_out;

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

/** Every bucket from `from` to `to`, zero where the store had no data. */
export function fillBuckets(s: UsageSeries, from: number, to: number): UsageSeries {
  const starts: number[] = [];
  for (let t = bucketStart(s.bucket, from); t <= to; t = nextBucket(s.bucket, t)) starts.push(t);
  // Keep any stored bucket the walk missed (e.g. a DST-shifted hour).
  for (const t of s.starts) if (!starts.includes(t)) starts.push(t);
  starts.sort((a, b) => a - b);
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
  const sorted = [...apps.values()].sort((a, b) => total(b) - total(a) || a.name.localeCompare(b.name));
  const nextSummary: UsageSummary = {
    ...summary,
    collecting: tick.collecting,
    apps: sorted,
    other: {
      bytes_in: summary.other.bytes_in + tick.other.bytes_in,
      bytes_out: summary.other.bytes_out + tick.other.bytes_out,
    },
  };

  // A state-only tick must not add an empty bucket to the chart.
  if (tick.apps.length === 0 && total(tick.other) === 0) return { summary: nextSummary, series };
  const start = bucketStart(series.bucket, tick.at);
  let starts = series.starts;
  let list: AppSeries[] = series.series.map((x) => ({ ...x, totals: [...x.totals] }));
  let i = starts.indexOf(start);
  if (i < 0) {
    starts = [...starts, start].sort((a, b) => a - b);
    i = starts.indexOf(start);
    for (const x of list) x.totals.splice(i, 0, 0);
  }
  const add = (s: AppSeries, n: number) => (s.totals[i] = (s.totals[i] ?? 0) + n);
  let other = list.find((x) => x.app_id === null);
  const toOther = (n: number) => {
    if (n === 0) return;
    if (!other) {
      other = { app_id: null, name: "Other", totals: new Array<number>(starts.length).fill(0) };
      list = [...list, other];
    }
    add(other, n);
  };
  for (const t of tick.apps) {
    const s = list.find((x) => x.app_id === t.app_id);
    if (s) add(s, total(t));
    else toOther(total(t));
  }
  toOther(total(tick.other));
  return { summary: nextSummary, series: { ...series, starts, series: list } };
}

export interface UsageView {
  summary: UsageSummary | null;
  series: UsageSeries | null;
  loading: boolean;
  error: string | null;
}

/** The range's usage, live while mounted. */
export function useUsage(range: UsageRange): UsageView {
  const [view, setView] = useState<UsageView>({
    summary: null,
    series: null,
    loading: true,
    error: null,
  });

  useEffect(() => {
    let alive = true;
    let seq = 0;
    // Ticks older than the last fetch are already in the fetched totals.
    let fetchedAt = Infinity;
    let fetchedDay = 0;

    const load = async () => {
      const mine = ++seq;
      fetchedAt = Infinity;
      const started = Date.now();
      setView((v) => ({ ...v, loading: true }));
      try {
        const [summary, series] = await Promise.all([api.usageSummary(range), api.usageSeries(range)]);
        if (!alive || mine !== seq) return;
        fetchedAt = started;
        fetchedDay = rangeStart("today", started);
        setView({ summary, series, loading: false, error: null });
      } catch (e) {
        if (!alive || mine !== seq) return;
        setView((v) => ({ ...v, loading: false, error: errorText(e) }));
      }
    };

    const unEvent = onLanEvent((e) => {
      if (e.type !== "usage_tick" || e.data.at < fetchedAt) return;
      // A new local day moves every range's window: refetch.
      if (rangeStart("today", e.data.at) !== fetchedDay) {
        void load();
        return;
      }
      setView((v) =>
        v.summary && v.series ? { ...v, ...applyTick(v.summary, v.series, e.data) } : v,
      );
    });
    const unResync = onResync(() => void load());
    void load();
    return () => {
      alive = false;
      void unEvent.then((f) => f());
      void unResync.then((f) => f());
    };
  }, [range]);

  return view;
}
