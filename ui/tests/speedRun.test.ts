import assert from "node:assert/strict";
import { test } from "node:test";
import { accepted, afterEvent, afterResync, type SpeedRunState } from "../src/speedRun.ts";
import type { LanEvent, SpeedTest } from "../src/types.ts";

const IDLE: SpeedRunState = { type: "idle" };
const RESULT: SpeedTest = {
  id: 7,
  ts: 1,
  down_bps: 9e7,
  up_bps: 1e7,
  latency_ms: 14,
  loaded_latency_ms: 40,
  grade: "b",
  server: "Cloudflare",
  trigger: "manual",
};

const progress = (run: number): LanEvent => ({
  type: "speed_test_progress",
  data: { run, phase: "download", fraction: 0.5, current_bps: 9e7, latency_ms: null },
});
const failed = (run: number): LanEvent => ({
  type: "speed_test_done",
  data: { type: "failed", data: { run, reason: "speed test server unreachable" } },
});

test("a run shows its progress, then how it ended", () => {
  const running = afterEvent(accepted(IDLE, 1), progress(1));
  assert.deepEqual([running.type, "fraction" in running && running.fraction], ["running", 0.5]);
  const finished = afterEvent(running, { type: "speed_test_done", data: { type: "finished", data: { run: 1, result: RESULT } } });
  assert.deepEqual(finished, { type: "finished", run: 1, result: RESULT });
  assert.equal(afterEvent(finished, { type: "device_forgotten", data: { id: 1 } }), finished);
});

test("a test that ended before its start was answered does not run again", () => {
  // Without internet it fails within milliseconds.
  const ended = afterEvent(IDLE, failed(3));
  assert.equal(accepted(ended, 3), ended);
  assert.equal(accepted(ended, 4).type, "running");
});

test("a resync ends a run whose end may have been missed", () => {
  assert.deepEqual(afterResync(accepted(IDLE, 1)), IDLE);
  // A test that is still going on reports again.
  assert.equal(afterEvent(IDLE, progress(1)).type, "running");
  const ended = afterEvent(IDLE, failed(1));
  assert.equal(afterResync(ended), ended);
});
