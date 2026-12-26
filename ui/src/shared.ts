// One value for the whole window: loaded when a component first reads it and
// again on `lanhawk://resync`, kept current in between by events.

import { useSyncExternalStore } from "react";
import { onResync } from "./api";

export interface Shared<T> {
  /** The value, or null before the first load. */
  useValue: () => T | null;
  /** The value now, for code outside a render. */
  get: () => T | null;
  /** Replaces the value. It is newer than any load still running. */
  set: (next: T) => void;
  /**
   * Changes the value. A change that comes during a load is applied to its
   * result too, so `change` must be safe to apply twice.
   */
  update: (change: (value: T) => T) => void;
  reload: () => void;
}

/** `listen` runs once, when the value is first read. */
export function shared<T>(load: () => Promise<T>, listen: (s: Shared<T>) => void = () => {}): Shared<T> {
  let value: T | null = null;
  let started = false;
  let seq = 0;
  let missed: ((value: T) => T)[] | null = null;
  const listeners = new Set<() => void>();

  const changed = (next: T) => {
    if (next === value) return;
    value = next;
    for (const l of listeners) l();
  };

  const reload = async () => {
    const mine = ++seq;
    missed = [];
    try {
      const loaded = await load();
      if (mine === seq) changed((missed ?? []).reduce<T>((v, change) => change(v), loaded));
    } catch (e) {
      console.error("load failed", e);
    } finally {
      if (mine === seq) missed = null;
    }
  };

  const subscribe = (cb: () => void) => {
    if (!started) {
      started = true;
      listen(store);
      void onResync(() => void reload());
      void reload();
    }
    listeners.add(cb);
    return () => {
      listeners.delete(cb);
    };
  };

  const store: Shared<T> = {
    useValue: () => useSyncExternalStore(subscribe, () => value),
    get: () => value,
    set: (next) => {
      seq++;
      missed = null;
      changed(next);
    },
    update: (change) => {
      missed?.push(change);
      if (value !== null) changed(change(value));
    },
    reload: () => void reload(),
  };
  return store;
}
