// Speed test run state and history, driven by helper events. The state is
// module-level, so leaving the page mid-test and coming back shows the run.

import { useSyncExternalStore } from "react";
import { api, onLanEvent, onResync } from "./api";
import type { SpeedPhase, SpeedTest } from "./types";

export type SpeedRunState =
  | { type: "idle" }
  | {
      type: "running";
      run: number;
      phase: SpeedPhase;
      fraction: number;
      current_bps: number | null;
      latency_ms: number | null;
    }
  | { type: "finished"; result: SpeedTest }
  | { type: "failed"; reason: string }
  | { type: "cancelled" };

const HISTORY_LIMIT = 100;

let run: SpeedRunState = { type: "idle" };
let history: SpeedTest[] = [];
const listeners = new Set<() => void>();
let started = false;
let fetchSeq = 0;

function changed() {
  for (const l of listeners) l();
}

async function refetch() {
  const seq = ++fetchSeq;
  try {
    const list = await api.speedTests(HISTORY_LIMIT);
    if (seq !== fetchSeq) return;
    history = list;
    changed();
  } catch (e) {
    console.error("speed_tests failed", e);
  }
}

function start() {
  if (started) return;
  started = true;
  void onLanEvent((e) => {
    if (e.type === "speed_test_progress") {
      // Also covers a scheduled run that started while the page is open.
      run = { type: "running", ...e.data };
      changed();
    } else if (e.type === "speed_test_done") {
      const o = e.data;
      if (o.type === "finished") {
        run = { type: "finished", result: o.data.result };
        if (!history.some((t) => t.id === o.data.result.id)) {
          history = [o.data.result, ...history].slice(0, HISTORY_LIMIT);
        }
      } else if (o.type === "failed") {
        run = { type: "failed", reason: o.data.reason };
      } else {
        run = { type: "cancelled" };
      }
      changed();
    }
  });
  void onResync(() => void refetch());
  void refetch();
}

function subscribe(cb: () => void): () => void {
  start();
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Marks a run as started before its first progress event arrives. */
export function markStarted(id: number) {
  run = {
    type: "running",
    run: id,
    phase: "latency",
    fraction: 0,
    current_bps: null,
    latency_ms: null,
  };
  changed();
}

export function useSpeedRun(): SpeedRunState {
  return useSyncExternalStore(subscribe, () => run);
}

/** Newest first. */
export function useSpeedHistory(): SpeedTest[] {
  return useSyncExternalStore(subscribe, () => history);
}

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
