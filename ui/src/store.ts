// Live device list and helper state, fed by backend events. No polling:
// a full refetch happens only at start and on `lanhawk://resync`.

import { useSyncExternalStore } from "react";
import { api, onHelperState, onLanEvent, onResync } from "./api";
import type { Device, HelperState, LanEvent } from "./types";

let devices = new Map<number, Device>();
let deviceList: Device[] = [];
let helper: HelperState = { type: "connecting" };
const listeners = new Set<() => void>();
let started = false;
let fetchSeq = 0;

function changed() {
  deviceList = [...devices.values()];
  for (const l of listeners) l();
}

async function resync() {
  const seq = ++fetchSeq;
  try {
    const list = await api.listDevices();
    // A newer resync superseded this one.
    if (seq !== fetchSeq) return;
    devices = new Map(list.map((d) => [d.id, d]));
    changed();
  } catch (e) {
    console.error("list_devices failed", e);
  }
}

export function applyEvent(map: Map<number, Device>, e: LanEvent): boolean {
  switch (e.type) {
    case "device_seen":
    case "new_device":
    case "device_updated":
      map.set(e.data.id, e.data);
      return true;
    case "device_lost": {
      const d = map.get(e.data.id);
      if (!d) return false;
      map.set(d.id, { ...d, online: false, last_seen: e.data.at });
      return true;
    }
    case "devices_merged":
      return map.delete(e.data.from);
    case "alert":
    case "sample":
    case "speed_test_progress":
    case "speed_test_done":
    case "usage_tick":
    case "device_usage_tick":
    case "router_status":
      return false;
  }
}

function start() {
  if (started) return;
  started = true;
  void onLanEvent((e) => {
    if (applyEvent(devices, e)) changed();
  });
  void onResync(() => void resync());
  void onHelperState((s) => {
    helper = s;
    changed();
  });
  void api.helperState().then((s) => {
    helper = s;
    changed();
  });
  void resync();
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Applies a device returned by a command before its event arrives. */
export function upsertDevice(d: Device) {
  devices.set(d.id, d);
  changed();
}

/** Drops a device merged away, before its event arrives. */
export function removeDevice(id: number) {
  if (devices.delete(id)) changed();
}

export function useDevices(): Device[] {
  return useSyncExternalStore(subscribe, () => deviceList);
}

export function useHelperState(): HelperState {
  return useSyncExternalStore(subscribe, () => helper);
}

/** Label, then hostname, vendor, MAC. */
export function displayName(d: Device): string {
  return d.label ?? d.hostname ?? d.vendor ?? d.mac;
}
