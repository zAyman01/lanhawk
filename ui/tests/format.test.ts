import assert from "node:assert/strict";
import { test } from "node:test";
import { axisText, bytes, dayLabel, pct, span } from "../src/format.ts";

const [S, M, H, D] = [1_000, 60_000, 3_600_000, 86_400_000];

test("lengths of time use the two units that matter", () => {
  const cases: [number, string][] = [
    [0, "0 s"],
    [45 * S, "45 s"],
    [59_900, "59 s"],
    [M, "1 min"],
    [35 * M + 20 * S, "35 min"],
    [H, "1 h"],
    [14 * H + 20 * M, "14 h 20 min"],
    [D, "1 d"],
    [5 * D + 20 * H, "5 d 20 h"],
  ];
  for (const [ms, text] of cases) assert.equal(span(ms), text);
});

test("days are named from today", () => {
  const now = new Date(2026, 4, 10, 0, 5).getTime();
  assert.equal(dayLabel(new Date(2026, 4, 10).getTime(), now), "Today");
  assert.equal(dayLabel(new Date(2026, 4, 9).getTime(), now), "Yesterday");
  assert.match(dayLabel(new Date(2026, 4, 8).getTime(), now), /8/);
  assert.doesNotMatch(dayLabel(new Date(2026, 4, 8).getTime(), now), /2026/);
  assert.match(dayLabel(new Date(2025, 4, 8).getTime(), now), /2025/);
});

test("axis numbers lose an empty decimal", () => {
  assert.equal(axisText(bytes(250e6)), "250 MB");
  assert.equal(axisText(bytes(2.5e9)), "2.5 GB");
  assert.equal(axisText(bytes(0)), "0 B");
  assert.equal(axisText(pct(0.05)), "5%");
  assert.equal(axisText(pct(0.025)), "2.5%");
});
