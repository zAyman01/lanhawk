import assert from "node:assert/strict";
import { test } from "node:test";
import { placeTooltip } from "../src/tooltipLogic.ts";

test("placeTooltip flips when preferred side lacks space", () => {
  const flippedDown = placeTooltip(
    { top: 4, left: 100, right: 140, bottom: 28, width: 40, height: 24 },
    { width: 80, height: 28 },
    { width: 800, height: 600 },
    "top",
  );
  assert.equal(flippedDown.side, "bottom");
  assert.equal(flippedDown.top, 36);

  const flippedLeft = placeTooltip(
    { top: 200, left: 760, right: 796, bottom: 224, width: 36, height: 24 },
    { width: 120, height: 28 },
    { width: 800, height: 600 },
    "right",
  );
  assert.equal(flippedLeft.side, "left");
  assert.ok(flippedLeft.left >= 8);
});

test("placeTooltip clamps inside viewport edges", () => {
  const clamped = placeTooltip(
    { top: 40, left: 2, right: 20, bottom: 60, width: 18, height: 20 },
    { width: 160, height: 28 },
    { width: 400, height: 300 },
    "bottom",
  );
  assert.equal(clamped.left, 8);
  assert.equal(clamped.top, 68);
});
