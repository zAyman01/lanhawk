// Router status, fetched at start and on `lanhawk://resync`, then kept live
// by `router_status` events.

import { useSyncExternalStore } from "react";
import { api, onLanEvent, onResync } from "./api";
import type { AdapterKind, RouterStatus } from "./types";

export const ADAPTER_LABEL: Record<AdapterKind, string> = {
  openwrt: "OpenWrt",
  snmp: "SNMP",
  upnp_igd: "UPnP",
  passive: "No router access",
};

let status: RouterStatus | null = null;
const listeners = new Set<() => void>();
let started = false;
let fetchSeq = 0;

function changed(next: RouterStatus) {
  status = next;
  for (const l of listeners) l();
}

async function refetch() {
  const seq = ++fetchSeq;
  try {
    const s = await api.routerStatus();
    if (seq === fetchSeq) changed(s);
  } catch (e) {
    console.error("router_status failed", e);
  }
}

function start() {
  if (started) return;
  started = true;
  void onLanEvent((e) => {
    if (e.type !== "router_status") return;
    // Newer than any fetch still running.
    fetchSeq++;
    changed(e.data);
  });
  void onResync(() => void refetch());
  void refetch();
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useRouter(): RouterStatus | null {
  return useSyncExternalStore(subscribe, () => status);
}
