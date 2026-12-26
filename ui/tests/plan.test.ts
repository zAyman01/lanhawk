import assert from "node:assert/strict";
import { test } from "node:test";
import { countedSince, nothingCounted, outlook } from "../src/plan.ts";
import type { DataPlan, UsagePoint } from "../src/types.ts";

const GB = 1e9;
const day = (d: number, h = 0) => new Date(2026, 4, d, h).getTime();
const used = (d: number, gb: number): UsagePoint => ({ start: day(d), bytes_in: gb * GB, bytes_out: 0 });

function plan(change: Partial<DataPlan>): DataPlan {
  return {
    source: "router",
    start: day(1),
    end: new Date(2026, 5, 1).getTime(),
    used: 0,
    limit: 100 * GB,
    corrected: false,
    days: [],
    ...change,
  };
}

test("what is left, and how much of it each day may take", () => {
  const o = outlook(plan({ used: 60 * GB }), day(22, 20));
  assert.equal(o.share, 0.6);
  assert.equal(o.left, 40 * GB);
  // Today counts: 22 to 31 May.
  assert.equal(o.daysLeft, 10);
  assert.equal(o.perDay, 4 * GB);
});

test("a plan that is used up has nothing left, not less", () => {
  const o = outlook(plan({ used: 130 * GB }), day(31, 23));
  assert.deepEqual([o.share, o.left, o.daysLeft, o.perDay], [1.3, 0, 1, 0]);
});

test("without a limit there is no share", () => {
  const o = outlook(plan({ limit: null, used: 5 * GB }), day(2));
  assert.deepEqual([o.share, o.left, o.perDay], [null, null, null]);
});

test("the pace comes from the days Lanhawk counted", () => {
  // Ten days at 2 GB, then 21 more at the same pace.
  const days = Array.from({ length: 10 }, (_, i) => used(i + 1, 2));
  assert.equal(Math.round(outlook(plan({ used: 20 * GB, days }), day(11)).expected! / GB), 62);
  // Counting began on the 9th; the provider's figure covers the time before.
  const late = plan({ used: 50 * GB, corrected: true, days: [used(9, 3), used(10, 3)] });
  assert.equal(Math.round(outlook(late, day(11)).expected! / GB), 50 + 3 * 21);
});

test("counting that began in the middle of the cycle is said so", () => {
  const late = [used(14, 3), used(15, 1)];
  assert.equal(countedSince(plan({ days: late })), day(14));
  assert.equal(countedSince(plan({ days: [used(1, 3), used(2, 1)] })), null);
  // The provider's number covers the days before.
  assert.equal(countedSince(plan({ days: late, corrected: true })), null);
  assert.equal(countedSince(plan({})), null);
});

test("before the first count there is no amount to show", () => {
  assert.equal(nothingCounted(plan({})), true);
  assert.equal(nothingCounted(plan({ days: [used(3, 0)] })), false);
  // The provider's number is one.
  assert.equal(nothingCounted(plan({ corrected: true })), false);
});

test("less than a day of counting gives no pace", () => {
  assert.equal(outlook(plan({ used: GB, days: [used(5, 1)] }), day(5, 20)).expected, null);
  assert.equal(outlook(plan({}), day(5)).expected, null);
});
