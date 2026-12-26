import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_PREFS, parsePrefs, resolveTheme } from "../src/prefs.ts";

test("missing or broken storage gives the defaults", () => {
  for (const raw of [null, "", "{", "null", "[]", "3"]) assert.deepEqual(parsePrefs(raw), DEFAULT_PREFS);
});

test("known values are kept and unknown ones replaced", () => {
  const p = parsePrefs('{"theme":"light","accent":"nope","lowEffects":true,"onboarded":"yes"}');
  assert.deepEqual(p, { theme: "light", accent: "sky", lowEffects: true, onboarded: false });
});

test("the Windows theme is followed only when asked to", () => {
  assert.equal(parsePrefs('{"theme":"system"}').theme, "system");
  assert.equal(resolveTheme("system", true), "light");
  assert.equal(resolveTheme("system", false), "dark");
  assert.equal(resolveTheme("dark", true), "dark");
  assert.equal(resolveTheme("light", false), "light");
});

test("a Windows contrast theme decides between dark and light", () => {
  // It paints the backgrounds, so drawings and icons have to go with it.
  assert.equal(resolveTheme("dark", true, true), "light");
  assert.equal(resolveTheme("light", false, true), "dark");
});
