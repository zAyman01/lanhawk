// The device list: names, search, filters and how events change it. No I/O,
// so `node --test` can run it.

import { DAY, typeLabel } from "./format.ts";
import type { Device, LanEvent } from "./types";

/** Label, then hostname, vendor, MAC. */
export function displayName(d: Device): string {
  return d.label ?? d.hostname ?? d.vendor ?? d.mac;
}

/** Seen for the first time within the last day. */
export function isNew(d: Device, now = Date.now()): boolean {
  return now - d.first_seen < DAY;
}

/** Every word of `query` occurs in a name, the maker, an address or the type. */
export function matches(d: Device, query: string): boolean {
  const text = [d.label, d.hostname, d.vendor, d.ip, d.mac, typeLabel[d.device_type]].join("\n").toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    // MAC addresses are also written with dashes.
    .every((word) => text.includes(word) || text.includes(word.replaceAll("-", ":")));
}

export const DEVICE_FILTERS = [
  { id: "all", label: "All" },
  { id: "online", label: "Online" },
  { id: "offline", label: "Offline" },
  { id: "untrusted", label: "Untrusted" },
  { id: "new", label: "New" },
] as const;

export type DeviceFilter = (typeof DEVICE_FILTERS)[number]["id"];

export function passes(d: Device, filter: DeviceFilter, now = Date.now()): boolean {
  switch (filter) {
    case "all":
      return true;
    case "online":
      return d.online;
    case "offline":
      return !d.online;
    case "untrusted":
      return !d.trusted;
    case "new":
      return isNew(d, now);
  }
}

/**
 * The device that has an address now, or had it last. Addresses are given out
 * again, so an offline device may still show one that another has got since.
 */
export function deviceAt(list: readonly Device[], ip: string | null): Device | undefined {
  if (ip === null) return undefined;
  return list
    .filter((d) => d.ip === ip)
    .sort((a, b) => Number(b.online) - Number(a.online) || b.last_seen - a.last_seen)[0];
}

/** The list with `d` added, or put in place of its older version. */
export function withDevice(list: readonly Device[], d: Device): Device[] {
  return list.some((x) => x.id === d.id) ? list.map((x) => (x.id === d.id ? d : x)) : [...list, d];
}

/** The list without the device; the same array when it was not in there. */
export function withoutDevice(list: Device[], id: number): Device[] {
  return list.some((x) => x.id === id) ? list.filter((x) => x.id !== id) : list;
}

/** The list after an event; the same array when the event changes nothing. */
export function applyEvent(list: Device[], e: LanEvent): Device[] {
  switch (e.type) {
    case "device_seen":
    case "new_device":
    case "device_updated":
      return withDevice(list, e.data);
    case "device_lost": {
      const d = list.find((x) => x.id === e.data.id);
      return d ? withDevice(list, { ...d, online: false, last_seen: e.data.at }) : list;
    }
    case "devices_merged":
      return withoutDevice(list, e.data.from);
    case "device_forgotten":
      return withoutDevice(list, e.data.id);
    default:
      return list;
  }
}
