// Helper settings, fetched at start and on `lanhawk://resync`.

import { useSyncExternalStore } from "react";
import { api, onResync } from "./api";
import type { Settings } from "./types";

let settings: Settings | null = null;
const listeners = new Set<() => void>();
let started = false;
let fetchSeq = 0;

function changed(next: Settings) {
  settings = next;
  for (const l of listeners) l();
}

async function refetch() {
  const seq = ++fetchSeq;
  try {
    const s = await api.getSettings();
    if (seq === fetchSeq) changed(s);
  } catch (e) {
    console.error("get_settings failed", e);
  }
}

function start() {
  if (started) return;
  started = true;
  void onResync(() => void refetch());
  void refetch();
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useSettings(): Settings | null {
  return useSyncExternalStore(subscribe, () => settings);
}

/** Saves through the helper; the stored result replaces local state. */
export async function saveSettings(s: Settings): Promise<Settings> {
  fetchSeq++;
  const saved = await api.setSettings(s);
  changed(saved);
  return saved;
}
