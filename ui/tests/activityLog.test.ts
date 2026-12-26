import assert from "node:assert/strict";
import { test } from "node:test";
import {
  applyActivity,
  byDay,
  downtime,
  entries,
  entryText,
  type Activity,
  type Entry,
} from "../src/activityLog.ts";
import type { Alert, AlertKind, Outage } from "../src/types.ts";

const alert = (id: number, ts: number, kind: AlertKind, device: number | null, value: number | null = null): Alert => ({
  id,
  ts,
  device,
  kind,
  value,
  shown: true,
});
const outage = (id: number, start: number, end: number | null): Outage => ({ id, start, end, scope: "internet" });
const keys = (a: Activity, ...rest: [Parameters<typeof entries>[1], number]) => entries(a, ...rest).map((e) => e.key);

const LOG: Activity = {
  alerts: [
    alert(5, 500, "internet_back", null, 60),
    alert(4, 440, "internet_down", null),
    alert(3, 300, "data_limit", null, 80),
    alert(2, 200, "untrusted_online", 7),
    alert(1, 100, "new_device", 7),
  ],
  outages: [outage(1, 440, 500)],
};

test("an outage is one entry, newest first, not a down and a back alert", () => {
  assert.deepEqual(keys(LOG, "all", 0), ["outage-1", "alert-3", "alert-2", "alert-1"]);
  assert.deepEqual(keys(LOG, "devices", 0), ["alert-2", "alert-1"]);
  assert.deepEqual(keys(LOG, "internet", 0), ["outage-1", "alert-3"]);
});

test("a period leaves out what ended before it", () => {
  assert.deepEqual(keys(LOG, "all", 300), ["outage-1", "alert-3"]);
  // Began earlier, but reached into the period.
  assert.deepEqual(keys(LOG, "all", 450), ["outage-1"]);
  assert.deepEqual(keys(LOG, "all", 501), []);
  assert.deepEqual(keys({ alerts: [], outages: [outage(1, 1, null)] }, "all", 9_999), ["outage-1"]);
});

test("events add, end and rename entries once", () => {
  const started = applyActivity(LOG, { type: "outage", data: outage(2, 900, null) });
  assert.deepEqual(keys(started, "internet", 0), ["outage-2", "outage-1", "alert-3"]);
  const ended = applyActivity(started, { type: "outage", data: outage(2, 900, 950) });
  assert.deepEqual(keys(ended, "internet", 0), ["outage-2", "outage-1", "alert-3"]);
  assert.equal(downtime(ended.outages, 0, 9_999).total, 60 + 50);
  const again = alert(9, 990, "new_device", 8);
  const added = applyActivity(ended, { type: "alert", data: again });
  assert.deepEqual(keys(added, "devices", 0), ["alert-9", "alert-2", "alert-1"]);
  assert.equal(applyActivity(added, { type: "alert", data: again }), added);
  const merged = applyActivity(added, { type: "devices_merged", data: { from: 7, into: 8 } });
  assert.deepEqual(merged.alerts.map((a) => a.device).filter((d) => d !== null), [8, 8, 8]);
  const forgotten = applyActivity(merged, { type: "device_forgotten", data: { id: 8 } });
  assert.deepEqual(keys(forgotten, "all", 0), ["outage-2", "outage-1", "alert-3"]);
  assert.equal(applyActivity(LOG, { type: "device_lost", data: { id: 7, at: 1 } }), LOG);
});

test("entries are grouped by local day", () => {
  const at = (day: number, hour: number) => new Date(2026, 4, day, hour).getTime();
  const log: Activity = {
    alerts: [alert(3, at(3, 1), "new_device", 1), alert(2, at(2, 23), "new_device", 2), alert(1, at(2, 1), "new_device", 3)],
    outages: [],
  };
  assert.deepEqual(
    byDay(entries(log, "all", 0)).map((d) => [d.day, d.entries.length]),
    [
      [at(3, 0), 1],
      [at(2, 0), 2],
    ],
  );
});

test("downtime counts only the part inside the period", () => {
  const list = [outage(3, 900, null), outage(2, 500, 600), outage(1, 0, 150)];
  assert.deepEqual(downtime(list, 100, 1_000), { count: 3, total: 50 + 100 + 100, longest: 100 });
  assert.deepEqual(downtime([], 0, 10), { count: 0, total: 0, longest: 0 });
  assert.deepEqual(downtime([outage(1, 0, 50)], 100, 200), { count: 0, total: 0, longest: 0 });
});

test("entries read like the notifications", () => {
  const nameOf = (id: number) => `Device ${id}`;
  const text = (e: Entry) => entryText(e, nameOf);
  const base = { key: "k", ts: 1_000 };
  assert.deepEqual(text({ ...base, type: "device", kind: "new_device", device: 4 }), {
    title: "New device on your network",
    detail: "Device 4",
  });
  assert.deepEqual(text({ ...base, type: "device", kind: "untrusted_online", device: 4 }), {
    title: "Untrusted device online",
    detail: "Device 4",
  });
  assert.equal(text({ ...base, type: "data", percent: 80 }).title, "80% of your data plan is used");
  assert.equal(text({ ...base, type: "data", percent: 100 }).title, "Your data plan is used up");
  const outage = (end: number | null, scope: "internet" | "router"): Entry => ({
    ...base,
    type: "outage",
    outage: { id: 1, start: 1_000, end, scope },
  });
  assert.deepEqual(text(outage(1_000 + 35 * 60_000, "internet")), {
    title: "No internet connection",
    detail: "Back after 35 min",
  });
  assert.deepEqual(text(outage(null, "router")), {
    title: "The router did not answer",
    detail: "Not back yet",
  });
});
