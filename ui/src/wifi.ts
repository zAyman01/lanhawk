// Wi-Fi status: one immediate read when first used, then `lanhawk://wifi`
// pushes every 2 s while live mode is on.

import { useSyncExternalStore } from "react";
import { api, onWifi } from "./api";
import type { WifiStatus } from "./types";

let status: WifiStatus | null = null;
const listeners = new Set<() => void>();
let started = false;
let pushed = false;

function changed(next: WifiStatus) {
  status = next;
  for (const l of listeners) l();
}

function start() {
  if (started) return;
  started = true;
  void onWifi((s) => {
    pushed = true;
    changed(s);
  });
  api
    .wifiSnapshot()
    // A pushed read is newer (it may include a scan); keep it.
    .then((s) => pushed || changed(s))
    .catch((e: unknown) => console.error("wifi_snapshot failed", e));
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useWifi(): WifiStatus | null {
  return useSyncExternalStore(subscribe, () => status);
}
