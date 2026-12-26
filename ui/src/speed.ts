// Speed test run state and history, driven by helper events. The state is
// module-level, so leaving the page mid-test and coming back shows the run.

import { useSyncExternalStore } from "react";
import { api, onLanEvent, onResync } from "./api";
import { shared } from "./shared";
import { accepted, afterEvent, afterResync, type SpeedRunState } from "./speedRun";
import type { SpeedTest } from "./types";

const HISTORY_LIMIT = 100;

let run: SpeedRunState = { type: "idle" };
const listeners = new Set<() => void>();
let started = false;

function set(next: SpeedRunState) {
  if (next === run) return;
  run = next;
  for (const l of listeners) l();
}

function start() {
  if (started) return;
  started = true;
  // Also covers a scheduled run that started while the page is open.
  void onLanEvent((e) => set(afterEvent(run, e)));
  void onResync(() => set(afterResync(run)));
}

const history = shared<SpeedTest[]>(
  () => api.speedTests(HISTORY_LIMIT),
  (s) => {
    void onLanEvent((e) => {
      if (e.type !== "speed_test_done" || e.data.type !== "finished") return;
      const { result } = e.data.data;
      s.update((list) =>
        list.some((t) => t.id === result.id) ? list : [result, ...list].slice(0, HISTORY_LIMIT),
      );
    });
  },
);

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Marks a run as started before its first progress event arrives. */
export function markStarted(id: number) {
  set(accepted(run, id));
}

export function useSpeedRun(): SpeedRunState {
  return useSyncExternalStore(subscribe, () => run);
}

const NO_TESTS: SpeedTest[] = [];

/** Newest first. */
export const useSpeedHistory = (): SpeedTest[] => history.useValue() ?? NO_TESTS;

export const gradeLabel: Record<SpeedTest["grade"], string> = {
  a_plus: "A+",
  a: "A",
  b: "B",
  c: "C",
  d: "D",
  f: "F",
};

/** "Latency rose by 42 ms under load." */
export function gradeExplanation(t: SpeedTest): string {
  const rise = Math.max(0, Math.round(t.loaded_latency_ms - t.latency_ms));
  return rise === 0
    ? "Latency stayed flat under load."
    : `Latency rose by ${rise} ms under load.`;
}
