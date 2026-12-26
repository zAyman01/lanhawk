import assert from "node:assert/strict";
import { test } from "node:test";
import type { UsageSeries } from "../src/types.ts";
import { addPoint, addToSeries, applyDeviceTick, bucketStart, fillPoints } from "../src/usageMath.ts";

// Its clocks change on 29 March 2026.
process.env.TZ = "Europe/Berlin";

const HOUR = 3_600_000;
const h = bucketStart("hour", 1_800_000_000_000);

const series = (): UsageSeries => ({
  bucket: "hour",
  starts: [h],
  series: [{ id: 1, name: "A", totals: [10] }],
});

test("bytes go to the matching row and unlisted ids to Other", () => {
  const s = addToSeries(series(), h + 5, [
    { id: 1, bytes: 5 },
    { id: 9, bytes: 7 },
  ]);
  assert.deepEqual(s.series, [
    { id: 1, name: "A", totals: [15] },
    { id: null, name: "Other", totals: [7] },
  ]);
  assert.deepEqual(addToSeries(s, h, [{ id: 8, bytes: 2 }]).series[1]?.totals, [9]);
});

test("a new hour adds a bucket to every row", () => {
  const both = { ...series(), series: [...series().series, { id: 2, name: "B", totals: [4] }] };
  const s = addToSeries(both, h + HOUR, [{ id: 1, bytes: 3 }]);
  assert.deepEqual(s.starts, [h, h + HOUR]);
  assert.deepEqual(s.series.map((x) => x.totals), [[10, 3], [4, 0]]);
});

test("an idle tick changes nothing and inputs are not mutated", () => {
  const s = series();
  assert.equal(addToSeries(s, h + HOUR, [{ id: 1, bytes: 0 }]), s);
  addToSeries(s, h, [{ id: 1, bytes: 99 }]);
  assert.deepEqual(s, series());
});

test("a device tick is bucketed by its hour, not by when it was read", () => {
  const r = applyDeviceTick([{ device_id: 1, bytes_in: 10, bytes_out: 0 }], series(), {
    at: h + HOUR + 1,
    hour: h,
    devices: [{ device_id: 1, bytes_in: 4, bytes_out: 1 }],
  });
  assert.deepEqual(r.series.starts, [h]);
  assert.deepEqual(r.series.series[0]?.totals, [15]);
  assert.deepEqual(r.devices, [{ device_id: 1, bytes_in: 14, bytes_out: 1 }]);
});

test("points are added in order and idle hours are filled with zero", () => {
  const p = addPoint([{ start: h, bytes_in: 1, bytes_out: 1 }], h - HOUR, { bytes_in: 2, bytes_out: 0 });
  assert.deepEqual(p.map((x) => x.start), [h - HOUR, h]);
  const filled = fillPoints(p, "hour", h - 3 * HOUR, h + HOUR);
  assert.deepEqual(filled.map((x) => [(x.start - h) / HOUR, x.bytes_in]), [[-3, 0], [-2, 0], [-1, 2], [0, 1], [1, 0]]);
});

test("days are walked by date, not by 24 hours", () => {
  const day = (d: number) => new Date(2026, 2, d).getTime();
  const filled = fillPoints([{ start: day(9), bytes_in: 4, bytes_out: 0 }], "day", day(1), day(31) + 1);
  assert.deepEqual(filled.map((x) => x.start), Array.from({ length: 31 }, (_, i) => day(i + 1)));
  assert.equal(filled[8]!.bytes_in, 4);
});

test("a bucket that the walk misses is kept", () => {
  // Some clocks change by half an hour.
  const filled = fillPoints([{ start: h + HOUR / 2, bytes_in: 4, bytes_out: 0 }], "hour", h, h + HOUR);
  assert.deepEqual(filled.map((x) => [(x.start - h) / HOUR, x.bytes_in]), [[0, 0], [0.5, 4], [1, 0]]);
});
