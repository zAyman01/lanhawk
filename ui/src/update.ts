// Update status, fetched once and then pushed by `lanhawk://update`.

import { useSyncExternalStore } from "react";
import { api, onUpdate } from "./api";
import type { UpdateStatus } from "./types";

let status: UpdateStatus | null = null;
const listeners = new Set<() => void>();
let started = false;
let pushed = false;

function changed(next: UpdateStatus) {
  status = next;
  for (const l of listeners) l();
}

function start() {
  if (started) return;
  started = true;
  void onUpdate((s) => {
    pushed = true;
    changed(s);
  });
  api
    .updateStatus()
    .then((s) => pushed || changed(s))
    .catch((e: unknown) => console.error("update_status failed", e));
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useUpdate(): UpdateStatus | null {
  return useSyncExternalStore(subscribe, () => status);
}
