// What a speed test is doing, as the helper's events tell it. No I/O, so
// `node --test` can run it.

import type { LanEvent, SpeedTest, SpeedTestProgress } from "./types";

export type SpeedRunState =
  | { type: "idle" }
  | ({ type: "running" } & SpeedTestProgress)
  | { type: "finished"; run: number; result: SpeedTest }
  | { type: "failed"; run: number; reason: string }
  | { type: "cancelled"; run: number };

/** The state after an event; the same object when the event changes nothing. */
export function afterEvent(state: SpeedRunState, e: LanEvent): SpeedRunState {
  if (e.type === "speed_test_progress") return { type: "running", ...e.data };
  if (e.type !== "speed_test_done") return state;
  const outcome = e.data;
  switch (outcome.type) {
    case "finished":
      return { type: "finished", ...outcome.data };
    case "failed":
      return { type: "failed", ...outcome.data };
    case "cancelled":
      return { type: "cancelled", ...outcome.data };
  }
}

/**
 * The state once the helper has accepted a test. Its first events may be
 * faster than that answer, and then they are the newer news.
 */
export function accepted(state: SpeedRunState, run: number): SpeedRunState {
  if (state.type !== "idle" && state.run === run) return state;
  return { type: "running", run, phase: "latency", fraction: 0, current_bps: null, latency_ms: null };
}

/**
 * The state when events were missed or the helper is another one: the end of
 * the test may be among them. A test that still goes on reports again at once.
 */
export function afterResync(state: SpeedRunState): SpeedRunState {
  return state.type === "running" ? { type: "idle" } : state;
}
