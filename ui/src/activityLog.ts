// What happened on the network, as one list. No I/O, so `node --test` can run
// it.

import { span } from "./format.ts";
import type { Alert, LanEvent, Outage } from "./types";

export interface Activity {
  alerts: Alert[];
  outages: Outage[];
}

export const ACTIVITY_FILTERS = [
  { id: "all", label: "Everything" },
  { id: "devices", label: "Devices" },
  { id: "internet", label: "Internet" },
] as const;

export type ActivityFilter = (typeof ACTIVITY_FILTERS)[number]["id"];

export type Entry = { key: string; ts: number } & (
  | { type: "device"; kind: "new_device" | "untrusted_online"; device: number }
  | { type: "data"; percent: number }
  | { type: "outage"; outage: Outage }
);

/** The log after an event; the same object when the event changes nothing. */
export function applyActivity(a: Activity, e: LanEvent): Activity {
  switch (e.type) {
    case "alert":
      if (a.alerts.some((x) => x.id === e.data.id)) return a;
      return { ...a, alerts: [...a.alerts, e.data] };
    case "outage":
      // The same outage comes twice: when it begins and when it ends.
      return { ...a, outages: [...a.outages.filter((o) => o.id !== e.data.id), e.data] };
    case "devices_merged": {
      const { from, into } = e.data;
      return { ...a, alerts: a.alerts.map((x) => (x.device === from ? { ...x, device: into } : x)) };
    }
    case "device_forgotten":
      return { ...a, alerts: a.alerts.filter((x) => x.device !== e.data.id) };
    default:
      return a;
  }
}

function entryOf(a: Alert): Entry | null {
  const base = { key: `alert-${a.id}`, ts: a.ts };
  switch (a.kind) {
    case "new_device":
    case "untrusted_online":
      return a.device === null ? null : { ...base, type: "device", kind: a.kind, device: a.device };
    case "data_limit":
      return { ...base, type: "data", percent: a.value ?? 100 };
    // The outage itself tells both its beginning and its end.
    case "internet_down":
    case "internet_back":
      return null;
  }
}

/** What happened at or after `from`, newest first. */
export function entries(a: Activity, filter: ActivityFilter, from: number): Entry[] {
  const alerts = a.alerts.filter((x) => x.ts >= from).flatMap((x) => entryOf(x) ?? []);
  const outages = a.outages
    .filter((o) => o.end === null || o.end >= from)
    .map((o): Entry => ({ key: `outage-${o.id}`, ts: o.start, type: "outage", outage: o }));
  return [...alerts, ...outages]
    .filter((e) => filter === "all" || (e.type === "device") === (filter === "devices"))
    .sort((x, y) => y.ts - x.ts);
}

/** What happened, in the words of the notifications (lanhawk-app alerts.rs). */
export function entryText(e: Entry, nameOf: (device: number) => string): { title: string; detail: string } {
  switch (e.type) {
    case "device":
      return {
        title: e.kind === "new_device" ? "New device on your network" : "Untrusted device online",
        detail: nameOf(e.device),
      };
    case "data":
      return {
        title: e.percent >= 100 ? "Your data plan is used up" : `${e.percent}% of your data plan is used`,
        detail: "",
      };
    case "outage": {
      const { scope, start, end } = e.outage;
      return {
        title: scope === "router" ? "The router did not answer" : "No internet connection",
        detail: end === null ? "Not back yet" : `Back after ${span(end - start)}`,
      };
    }
  }
}

/** Entries by local day, in the order given. */
export function byDay(list: readonly Entry[]): { day: number; entries: Entry[] }[] {
  const days: { day: number; entries: Entry[] }[] = [];
  for (const e of list) {
    const day = new Date(e.ts).setHours(0, 0, 0, 0);
    const last = days[days.length - 1];
    if (last?.day === day) last.entries.push(e);
    else days.push({ day, entries: [e] });
  }
  return days;
}

/** How long connections were down between `from` and `to`. */
export function downtime(outages: readonly Outage[], from: number, to: number) {
  const parts = outages
    .filter((o) => (o.end ?? to) >= from && o.start <= to)
    .map((o) => Math.min(o.end ?? to, to) - Math.max(o.start, from));
  return {
    count: parts.length,
    total: parts.reduce((a, b) => a + b, 0),
    longest: Math.max(0, ...parts),
  };
}
