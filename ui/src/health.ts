// Network health from the live probe samples. No I/O, so `node --test` can
// run it.

import { PAUSE_MS } from "./chartData.ts";
import { pct } from "./format.ts";
import type { Sample, SampleKind } from "./types";

type Series = ReadonlyMap<string, readonly Sample[]>;

/** Public hosts whose pings stand for "the internet". */
export const INTERNET_TARGETS = ["1.1.1.1", "8.8.8.8"] as const;
/** Older samples say nothing about now. Idle probing is every 10 s. */
const FRESH_MS = 45_000;

function fresh(s: Series, kind: SampleKind, target: string, now: number): Sample[] {
  return (s.get(`${kind}:${target}`) ?? []).filter((x) => x.ts > now - FRESH_MS);
}

const last = (list: readonly Sample[]) => list[list.length - 1];

/** Newest sample of the internet host that answers best, or null. */
export function bestInternet(s: Series, now = Date.now()): Sample | null {
  let best: Sample | null = null;
  for (const t of INTERNET_TARGETS) {
    const x = last(fresh(s, "ping", t, now));
    if (!x) continue;
    if (!best || (x.loss ?? 1) < (best.loss ?? 1) || (x.loss === best.loss && (x.ms ?? Infinity) < (best.ms ?? Infinity)))
      best = x;
  }
  return best;
}

export type InternetState = "online" | "offline" | "unknown";

/** Offline only when every public host missed its last two probes. */
export function internetState(s: Series, now = Date.now()): InternetState {
  let seen = 0;
  for (const t of INTERNET_TARGETS) {
    const recent = fresh(s, "ping", t, now).slice(-2);
    if (recent.some((x) => x.ms !== null)) return "online";
    seen = Math.max(seen, recent.length);
  }
  return seen >= 2 ? "offline" : "unknown";
}

export interface Health {
  /** 0..100. */
  score: number;
  label: string;
  tone: "good" | "warn" | "bad";
  /** The biggest thing holding the score down, if any. */
  reason: string | null;
}

/** 0 up to `from`, rising to `max` at `to`. */
function penalty(value: number | null, from: number, to: number, max: number): number {
  if (value === null) return 0;
  return Math.min(1, Math.max(0, (value - from) / (to - from))) * max;
}

/** Pings to `host` without an answer in the 60 s that its loss is about. */
function missed(s: Series, host: Sample, now: number): number {
  const pings = s.get(`ping:${host.target}`) ?? [];
  return pings.filter((x) => x.ts > now - 60_000 && x.ms === null).length;
}

/** Idle probing sends only about six pings in that time, so one miss would
 * read as 17%: it takes two. */
function steadyLoss(s: Series, host: Sample, now: number): number | null {
  return missed(s, host, now) >= 2 ? host.loss : 0;
}

/** The loss of `host` for people to read; it agrees with the score. */
export function lossText(s: Series, host: Sample | null, now = Date.now()): string {
  return host && missed(s, host, now) === 1 ? "1 ping" : pct(host?.loss ?? null);
}

/** Null until there are samples. */
export function health(s: Series, now = Date.now()): Health | null {
  const state = internetState(s, now);
  if (state === "offline") {
    return { score: 0, label: "Offline", tone: "bad", reason: "No answer from the internet" };
  }
  const net = bestInternet(s, now);
  if (!net) return null;
  const dns = last(fresh(s, "dns", "system", now));
  const costs: [string, number][] = [
    ["Packet loss", penalty(steadyLoss(s, net, now), 0, 0.1, 60)],
    ["High latency", penalty(net.ms, 40, 200, 25)],
    ["Unsteady latency", penalty(net.jitter_ms, 8, 60, 15)],
    ["Slow DNS", dns ? (dns.ms === null ? 15 : penalty(dns.ms, 80, 400, 10)) : 0],
  ];
  // Together the costs can be more than 100.
  const score = Math.max(0, Math.round(100 - costs.reduce((a, [, c]) => a + c, 0)));
  const worst = costs.reduce((a, b) => (b[1] > a[1] ? b : a));
  const [label, tone]: [string, Health["tone"]] =
    score >= 90 ? ["Excellent", "good"] : score >= 70 ? ["Good", "good"] : score >= 45 ? ["Fair", "warn"] : ["Poor", "bad"];
  return { score, label, tone, reason: worst[1] >= 5 ? worst[0] : null };
}

/** SVG path of the answered pings in a `w` x `h` box; gaps where probes were lost. */
export function sparkline(list: readonly Sample[], w: number, h: number): string {
  const values = list.flatMap((x) => (x.ms === null ? [] : [x.ms]));
  if (values.length < 2) return "";
  const t0 = list[0]!.ts;
  const span = Math.max(1, list[list.length - 1]!.ts - t0);
  const max = Math.max(...values);
  const min = Math.min(...values);
  // A flat line sits in the middle instead of jumping with noise.
  const range = Math.max(max - min, 5);
  const mid = (max + min) / 2;
  let pen = "M";
  let path = "";
  let before = t0;
  for (const x of list) {
    if (x.ms === null || x.ts - before > PAUSE_MS) pen = "M";
    before = x.ts;
    if (x.ms === null) continue;
    const px = ((x.ts - t0) / span) * w;
    const py = h / 2 - ((x.ms - mid) / range) * (h - 4);
    path += `${pen}${px.toFixed(1)},${py.toFixed(1)}`;
    pen = "L";
  }
  return path;
}
