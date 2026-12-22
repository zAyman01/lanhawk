import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_PREFS, parsePrefs } from "../src/prefs.ts";

test("missing or broken storage gives the defaults", () => {
  for (const raw of [null, "", "{", "null", "[]", "3"]) assert.deepEqual(parsePrefs(raw), DEFAULT_PREFS);
});

test("known values are kept and unknown ones replaced", () => {
  const p = parsePrefs('{"theme":"light","accent":"nope","lowEffects":true,"onboarded":"yes"}');
  assert.deepEqual(p, { theme: "light", accent: "sky", lowEffects: true, onboarded: false });
});
