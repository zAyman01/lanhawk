import assert from "node:assert/strict";
import { test } from "node:test";
import { MAP_MAX, layout } from "../src/mapLayout.ts";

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
