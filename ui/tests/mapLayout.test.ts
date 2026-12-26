import assert from "node:assert/strict";
import { test } from "node:test";
import { layout, MAP_MAX, pulse, REST_MS } from "../src/mapLayout.ts";

const ids = (n: number) => Array.from({ length: n }, (_, i) => i + 1);

test("every device gets its own place inside the box", () => {
  for (const n of [0, 1, 10, 11, 32, MAP_MAX]) {
    const places = layout(ids(n));
    assert.equal(places.length, n);
    const spots = new Set(places.map((p) => `${p.x.toFixed(3)},${p.y.toFixed(3)}`));
    assert.equal(spots.size, n);
    for (const p of places) assert.ok(Math.hypot(p.x, p.y) <= 1);
  }
});

test("devices beyond the limit are left out", () => {
  assert.equal(layout(ids(MAP_MAX + 50)).length, MAP_MAX);
});

test("links pulse while the window is used and rest after that", () => {
  const start = 5000;
  assert.equal(pulse(start, start, start), 0, "fades in");
  assert.equal(pulse(start + 500, start, start), 0.5);
  assert.equal(pulse(start + 1000, start, start), 1);
  assert.equal(pulse(start + REST_MS - 1000, start, start), 1);
  assert.equal(pulse(start + REST_MS - 250, start, start), 0.25, "fades out");
  assert.equal(pulse(start + REST_MS, start, start), 0);
  assert.equal(pulse(start + 3 * REST_MS, start, start), 0);
  // Used again before the rest: no dip.
  assert.equal(pulse(start + REST_MS, start, start + 10_000), 1);
});
