import assert from "node:assert/strict";
import { test } from "node:test";
import { align, assignColors, lossByStart, stack } from "../src/chartData.ts";
import type { SampleRollup } from "../src/types.ts";

test("an id keeps its colour when the ranking or the range changes", () => {
  const today = assignColors([7, 3, 9], new Map());
  assert.deepEqual([...today], [[7, 0], [3, 1], [9, 2]]);
  // 7 is gone; 5 and 8 are new and take what is free.
  const week = assignColors([3, 5, 9, 8], today);
  assert.deepEqual([3, 5, 9, 8].map((id) => week.get(id)), [1, 0, 2, 3]);
});

test("two ids never share a colour", () => {
  const colors = assignColors([1, 2], new Map([[1, 4], [2, 4]]));
  assert.deepEqual([colors.get(1), colors.get(2)], [4, 0]);
});

test("rows are stacked on the ones before them", () => {
  assert.deepEqual(stack([[1, 2], [10, 0], [5, 5]]), [[1, 2], [11, 2], [16, 7]]);
  assert.deepEqual(stack([]), []);
});

test("lost probes and pauses leave gaps, times of other series do not", () => {
  const a = [{ x: 0, y: 1 }, { x: 10, y: null }, { x: 20, y: 3 }];
  const b = [{ x: 5, y: 7 }, { x: 60, y: 8 }];
  assert.deepEqual(align([a, b], 30), [
    [0, 5, 10, 20, 21, 60],
    [1, undefined, null, 3, null, undefined],
    [undefined, 7, undefined, undefined, null, 8],
  ]);
  assert.deepEqual(align([[], []], 30), [[], [], []]);
});

test("loss counts every probe of a bucket", () => {
  const row = (start: number, target: string, count: number, lost: number): SampleRollup => ({
    start,
    target,
    kind: "ping",
    count,
    lost,
    avg_ms: null,
    min_ms: null,
    max_ms: null,
    avg_jitter_ms: null,
  });
  const rows = [row(0, "a", 90, 9), row(0, "b", 10, 1), row(1, "a", 4, 0), { ...row(1, "a", 5, 5), kind: "dns" as const }];
  assert.deepEqual(lossByStart(rows), [{ x: 0, y: 10 }, { x: 1, y: 0 }]);
});
