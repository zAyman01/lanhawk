import assert from "node:assert/strict";
import { test } from "node:test";
import { csv, localStamp } from "../src/csv.ts";

test("cells with separators, quotes or line breaks are quoted", () => {
  assert.equal(
    csv(["Name", "Bytes"], [['TV, "big"', 5], ["two\nlines", null]]),
    '\uFEFFName,Bytes\r\n"TV, ""big""",5\r\n"two\nlines",\r\n',
  );
});

test("text a spreadsheet would run as a formula is defused, numbers are kept", () => {
  const rows = ['=HYPERLINK("http://x")', "+1", "-1", "@SUM(A1)", "\tx", "\rx", "=a,b"].map((c) => [c]);
  const lines = csv(["Name"], rows).split("\r\n").slice(1, -1);
  assert.deepEqual(lines, [
    '"\'=HYPERLINK(""http://x"")"',
    "'+1",
    "'-1",
    "'@SUM(A1)",
    "'\tx",
    '"\'\rx"',
    '"\'=a,b"',
  ]);
  assert.equal(csv(["N"], [[-5]]), "\uFEFFN\r\n-5\r\n");
});

test("times are local and sortable", () => {
  assert.equal(localStamp(new Date(2026, 0, 5, 7, 8, 9).getTime()), "2026-01-05 07:08:09");
});
