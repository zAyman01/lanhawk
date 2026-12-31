import assert from "node:assert/strict";
import { test } from "node:test";
import {
  edgeOptionIndex,
  nextOptionIndex,
  positionMenu,
  typeaheadOptionIndex,
} from "../src/selectLogic.ts";

test("nextOptionIndex wraps and handles empty lists", () => {
  assert.equal(nextOptionIndex(0, 1, 0), -1);
  assert.equal(nextOptionIndex(-1, 1, 3), 0);
  assert.equal(nextOptionIndex(-1, -1, 3), 2);
  assert.equal(nextOptionIndex(2, 1, 3), 0);
  assert.equal(nextOptionIndex(0, -1, 3), 2);
});

test("edgeOptionIndex returns bounds or -1", () => {
  assert.equal(edgeOptionIndex("first", 0), -1);
  assert.equal(edgeOptionIndex("last", 0), -1);
  assert.equal(edgeOptionIndex("first", 5), 0);
  assert.equal(edgeOptionIndex("last", 5), 4);
});

test("typeaheadOptionIndex searches after current and wraps", () => {
  const labels = ["Automatic", "Day 1", "Day 2", "Router", "Snmp"];
  assert.equal(typeaheadOptionIndex(labels, "d", 0), 1);
  assert.equal(typeaheadOptionIndex(labels, "d", 1), 2);
  assert.equal(typeaheadOptionIndex(labels, "a", 3), 0);
  assert.equal(typeaheadOptionIndex(labels, "zzz", 0), -1);
});

test("positionMenu flips upward near bottom edge and clamps horizontally", () => {
  const nearBottom = positionMenu(
    { top: 520, left: 740, right: 880, bottom: 556, width: 140, height: 36 },
    200,
    { width: 800, height: 600 },
  );
  assert.equal(nearBottom.placement, "top");
  assert.ok(nearBottom.left <= 800 - nearBottom.minWidth - 8);
  assert.ok(nearBottom.top >= 8);

  const topSpace = positionMenu(
    { top: 60, left: 20, right: 180, bottom: 96, width: 160, height: 36 },
    160,
    { width: 800, height: 600 },
  );
  assert.equal(topSpace.placement, "bottom");
  assert.equal(topSpace.left, 20);
  assert.equal(topSpace.top, 100);
});
