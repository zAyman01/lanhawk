import assert from "node:assert/strict";
import { test } from "node:test";
import { applyEvent, deviceAt, displayName, matches, passes } from "../src/devices.ts";
import type { Device } from "../src/types.ts";

const DAY = 86_400_000;

function device(change: Partial<Device> = {}): Device {
  return {
    id: 1,
    mac: "a4:83:e7:01:02:03",
    private_mac: false,
    ip: "192.168.1.20",
    hostname: "LIVING-TV",
    vendor: "Samsung Electronics",
    device_type: "tv",
    type_by_user: false,
    first_seen: 0,
    last_seen: 0,
    online: true,
    label: null,
    pinned: false,
    trusted: true,
    merged_into: null,
    ...change,
  };
}

test("the best name there is", () => {
  assert.equal(displayName(device({ label: "TV" })), "TV");
  assert.equal(displayName(device()), "LIVING-TV");
  assert.equal(displayName(device({ hostname: null })), "Samsung Electronics");
  assert.equal(displayName(device({ hostname: null, vendor: null })), "a4:83:e7:01:02:03");
});

test("search looks at names, maker, addresses and type, every word anywhere", () => {
  const d = device({ label: "Big screen" });
  for (const q of ["", "  ", "big", "SCREEN", "living", "samsung", "1.20", "A4-83-E7", "tv", "samsung tv"])
    assert.ok(matches(d, q), q);
  for (const q of ["phone", "samsung phone", "192.168.1.21"]) assert.ok(!matches(d, q), q);
  assert.ok(!matches(device({ ip: null }), "192"));
});

test("filters", () => {
  const now = 10 * DAY;
  const old = device();
  assert.ok(passes(old, "all", now) && passes(old, "online", now));
  assert.ok(!passes(old, "offline", now) && !passes(old, "untrusted", now) && !passes(old, "new", now));
  assert.ok(passes(device({ online: false }), "offline", now));
  assert.ok(passes(device({ trusted: false }), "untrusted", now));
  assert.ok(passes(device({ first_seen: now - DAY + 1 }), "new", now));
});

test("an address belongs to the device that has it now", () => {
  const ip = "192.168.1.20";
  const older = device({ id: 1, online: false, last_seen: 3 });
  const old = device({ id: 2, online: false, last_seen: 5 });
  const now = device({ id: 3, online: true, last_seen: 4 });
  assert.equal(deviceAt([older, old, now], ip), now);
  assert.equal(deviceAt([older, old], ip), old);
  assert.equal(deviceAt([now], "192.168.1.21"), undefined);
  assert.equal(deviceAt([device({ ip: null })], null), undefined);
});

test("device events change the list, others leave it untouched", () => {
  const a = device();
  const b = device({ id: 2, mac: "02:00:00:00:00:02" });
  const list = [a, b];
  const renamed = { ...b, label: "Phone" };
  assert.deepEqual(applyEvent(list, { type: "device_updated", data: renamed }), [a, renamed]);
  const c = device({ id: 3 });
  assert.deepEqual(applyEvent(list, { type: "new_device", data: c }), [a, b, c]);
  assert.deepEqual(applyEvent(list, { type: "device_lost", data: { id: 1, at: 9 } }), [
    { ...a, online: false, last_seen: 9 },
    b,
  ]);
  assert.deepEqual(applyEvent(list, { type: "devices_merged", data: { from: 1, into: 2 } }), [b]);
  assert.deepEqual(applyEvent(list, { type: "device_forgotten", data: { id: 2 } }), [a]);
  // The same array means: nothing to redraw.
  assert.equal(applyEvent(list, { type: "device_lost", data: { id: 7, at: 9 } }), list);
  assert.equal(applyEvent(list, { type: "device_forgotten", data: { id: 7 } }), list);
  assert.equal(
    applyEvent(list, { type: "outage", data: { id: 1, start: 1, end: null, scope: "internet" } }),
    list,
  );
});
