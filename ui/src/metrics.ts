// Last 10 minutes of probe samples per series, fed by `sample` events.
// A full refetch happens only at start and on `lanhawk://resync`.

import { useSyncExternalStore } from "react";
import { api, onLanEvent, onResync } from "./api";
import { MINUTE } from "./format";
import type { Sample, SampleKind } from "./types";

export const KEEP_MS = 10 * MINUTE;

/** Ping targets in display order; any other ping target is the custom host. */
export const PING_TARGETS = ["gateway", "1.1.1.1", "8.8.8.8"] as const;
export const DNS_TARGETS = ["system", "1.1.1.1", "8.8.8.8"] as const;

export type Series = ReadonlyMap<string, readonly Sample[]>;

export const seriesKey = (kind: SampleKind, target: string) => `${kind}:${target}`;

/** Ping targets in display order: the fixed ones, then the others in `seen`. */
export function pingTargets(seen: Iterable<string>): string[] {
  const fixed: readonly string[] = PING_TARGETS;
  return [...fixed, ...[...new Set(seen)].filter((t) => !fixed.includes(t)).sort()];
}

/** The same, for the live samples. */
export function pingTargetsOf(s: Series): string[] {
  return pingTargets([...s.keys()].flatMap((k) => (k.startsWith("ping:") ? [k.slice("ping:".length)] : [])));
}

export function targetLabel(target: string): string {
  if (target === "gateway") return "Gateway";
  if (target === "system") return "System";
  return target;
}

let series: Series = new Map();
const listeners = new Set<() => void>();
let started = false;
let fetchSeq = 0;

function changed(next: Series) {
  series = next;
  for (const l of listeners) l();
}

function prune(list: readonly Sample[], now: number): Sample[] {
  const from = now - KEEP_MS;
  let i = 0;
  while (i < list.length && list[i]!.ts < from) i++;
  return list.slice(i);
}

/** Appends one sample, dropping anything older than 10 minutes. */
export function appendSample(s: Series, sample: Sample, now = Date.now()): Series {
  const key = seriesKey(sample.kind, sample.target);
  const list = prune(s.get(key) ?? [], now);
  list.push(sample);
  const next = new Map(s);
  next.set(key, list);
  return next;
}

/** Fetched history plus anything that arrived while the fetch ran. */
export function mergeFetched(current: Series, fetched: readonly Sample[], now = Date.now()): Series {
  const next = new Map<string, Sample[]>();
  for (const s of fetched) {
    const key = seriesKey(s.kind, s.target);
    let list = next.get(key);
    if (!list) next.set(key, (list = []));
    list.push(s);
  }
  for (const [key, list] of current) {
    const have = next.get(key) ?? [];
    const last = have.length ? have[have.length - 1]!.ts : -Infinity;
    next.set(key, [...have, ...list.filter((s) => s.ts > last)]);
  }
  for (const [key, list] of next) next.set(key, prune(list, now));
  return next;
}

async function resync() {
  const seq = ++fetchSeq;
  const to = Date.now();
  try {
    const fetched = await api.samplesRange(to - KEEP_MS, to);
    if (seq !== fetchSeq) return;
    changed(mergeFetched(series, fetched));
  } catch (e) {
    console.error("samples_range failed", e);
  }
}

function start() {
  if (started) return;
  started = true;
  void onLanEvent((e) => {
    if (e.type === "sample") changed(appendSample(series, e.data));
  });
  void onResync(() => void resync());
  void resync();
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useSeries(): Series {
  return useSyncExternalStore(subscribe, () => series);
}

/** Newest sample of one series, for tiles. */
export function useLatest(key: string): Sample | null {
  return useSyncExternalStore(subscribe, () => {
    const list = series.get(key);
    return list?.length ? list[list.length - 1]! : null;
  });
}
