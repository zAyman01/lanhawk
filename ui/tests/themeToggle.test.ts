import assert from "node:assert/strict";
import { test } from "node:test";
import { nextTheme, themeTooltip } from "../src/themeToggle.ts";

test("nextTheme cycles dark -> light -> system -> dark", () => {
  assert.equal(nextTheme("dark"), "light");
  assert.equal(nextTheme("light"), "system");
  assert.equal(nextTheme("system"), "dark");
});

test("themeTooltip explains current and next state, or contrast override", () => {
  assert.match(themeTooltip("dark", false), /Dark.*Light/);
  assert.match(themeTooltip("light", false), /Light.*Same as Windows/);
  assert.match(themeTooltip("system", false), /Same as Windows.*Dark/);
  assert.match(themeTooltip("dark", true), /contrast theme/i);
});
