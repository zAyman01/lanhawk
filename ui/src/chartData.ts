// Shapes data for the charts. No I/O, so `node --test` can run it.

import type { SampleRollup } from "./types";

/**
 * A place in the chart palette (`--chart-1` is 0) for each id. An id keeps the
 * place it had in `before`, so its colour stays when the ranking changes.
 */
export function assignColors(ids: readonly number[], before: ReadonlyMap<number, number>): Map<number, number> {
  const colors = new Map<number, number>();
  const taken = new Set<number>();
  const take = (id: number, color: number) => {
    colors.set(id, color);
    taken.add(color);
  };
  for (const id of ids) {
    const old = before.get(id);
    if (old !== undefined && !taken.has(old)) take(id, old);
  }
  let free = 0;
  for (const id of ids) {
    if (colors.has(id)) continue;
    while (taken.has(free)) free++;
    take(id, free);
  }
  return colors;
}

/** Each row plus all rows before it, so bars stand on each other. */
export function stack(rows: readonly (readonly number[])[]): number[][] {
  let below: readonly number[] = [];
  return rows.map((row) => {
    const top = row.map((v, i) => v + (below[i] ?? 0));
    below = top;
    return top;
  });
}

/** A value at a time; null when the measurement failed. */
export interface Point {
  x: number;
  y: number | null;
}

/** null draws a gap; undefined only says that this series has no value there. */
export type Aligned = [number[], ...(number | null | undefined)[][]];

/** A longer time without a ping than two idle ones take (10 s each): nothing was measured. */
export const PAUSE_MS = 25_000;

/**
 * One time axis for several series. Where nothing was measured for longer than
 * `maxGap`, the lines break instead of bridging the pause.
 */
export function align(series: readonly (readonly Point[])[], maxGap: number): Aligned {
  const times = [...new Set(series.flatMap((s) => s.map((p) => p.x)))].sort((a, b) => a - b);
  const xs = times.flatMap((x, i) => (i > 0 && x - times[i - 1]! > maxGap ? [times[i - 1]! + 1, x] : [x]));
  const measured = new Set(times);
  const at = new Map(xs.map((x, i) => [x, i]));
  return [
    xs,
    ...series.map((s) => {
      const ys = xs.map((x) => (measured.has(x) ? undefined : null)) as (number | null | undefined)[];
      for (const p of s) ys[at.get(p.x)!] = p.y;
      return ys;
    }),
  ];
}

/** Lost pings of all targets together, in percent of each hour or day. */
export function lossByStart(rows: readonly SampleRollup[]): Point[] {
  const buckets = new Map<number, { count: number; lost: number }>();
  for (const r of rows) {
    if (r.kind !== "ping") continue;
    const b = buckets.get(r.start) ?? { count: 0, lost: 0 };
    buckets.set(r.start, { count: b.count + r.count, lost: b.lost + r.lost });
  }
  return [...buckets]
    .sort(([a], [b]) => a - b)
    .map(([x, b]) => ({ x, y: b.count > 0 ? (b.lost / b.count) * 100 : null }));
}
