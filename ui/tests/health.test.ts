import assert from "node:assert/strict";
import { test } from "node:test";
import { bestInternet, health, internetState, lossText, sparkline } from "../src/health.ts";
import type { Sample } from "../src/types.ts";

const NOW = 1_800_000_000_000;

const ping = (target: string, ago: number, ms: number | null, extra: Partial<Sample> = {}): Sample =>
  ({ ts: NOW - ago, kind: "ping", target, ms, jitter_ms: 1, loss: ms === null ? 1 : 0, ...extra }) as Sample;

const series = (...samples: Sample[]) => {
  const m = new Map<string, Sample[]>();
  for (const s of samples) {
    const key = `${s.kind}:${s.target}`;
    m.set(key, [...(m.get(key) ?? []), s]);
  }
  return m;
};

test("no samples is unknown, not offline", () => {
  assert.equal(internetState(series(), NOW), "unknown");
  assert.equal(health(series(), NOW), null);
});

test("one answering host means online", () => {
  const s = series(ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 10_000, null), ping("8.8.8.8", 10_000, 12));
  assert.equal(internetState(s, NOW), "online");
  assert.equal(bestInternet(s, NOW)?.target, "8.8.8.8");
});

test("two misses in a row on every host is offline", () => {
  const s = series(ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 10_000, null));
  assert.equal(internetState(s, NOW), "offline");
  assert.equal(health(s, NOW)?.score, 0);
});

test("a single miss is not offline yet", () => {
  assert.equal(internetState(series(ping("1.1.1.1", 10_000, null)), NOW), "unknown");
});

test("stale samples are ignored", () => {
  assert.equal(health(series(ping("1.1.1.1", 120_000, 10)), NOW), null);
});

test("a clean connection scores 100 and loss lowers it", () => {
  assert.equal(health(series(ping("1.1.1.1", 1000, 10)), NOW)?.score, 100);
  const lossy = health(
    series(ping("1.1.1.1", 30_000, null), ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 1000, 10, { loss: 0.1 })),
    NOW,
  );
  assert.equal(lossy?.score, 40);
  assert.equal(lossy?.reason, "Packet loss");
  assert.equal(lossy?.tone, "bad");
});

test("a connection where everything is bad scores 0, not less", () => {
  const s = series(
    ping("1.1.1.1", 30_000, null),
    ping("1.1.1.1", 20_000, null),
    ping("1.1.1.1", 1000, 900, { loss: 0.5, jitter_ms: 300 }),
    { ...ping("system", 1000, null), kind: "dns" },
  );
  assert.equal(health(s, NOW)?.score, 0);
  assert.equal(health(s, NOW)?.label, "Poor");
});

test("one lost ping in a minute does not lower the score", () => {
  const s = series(ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 1000, 10, { loss: 1 / 6 }));
  assert.equal(health(s, NOW)?.score, 100);
});

test("the loss shown agrees with the score", () => {
  const text = (s: ReturnType<typeof series>) => lossText(s, bestInternet(s, NOW), NOW);
  assert.equal(text(series()), "—");
  assert.equal(text(series(ping("1.1.1.1", 1000, 10))), "0%");
  // One of six is no 17% problem.
  assert.equal(text(series(ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 1000, 10, { loss: 1 / 6 }))), "1 ping");
  assert.equal(
    text(series(ping("1.1.1.1", 30_000, null), ping("1.1.1.1", 20_000, null), ping("1.1.1.1", 1000, 10, { loss: 0.1 }))),
    "10%",
  );
});

test("sparkline breaks where a probe was lost", () => {
  const p = sparkline([ping("a", 30, 10), ping("a", 20, 12), ping("a", 10, null), ping("a", 0, 11)], 100, 20);
  assert.equal(p.match(/M/g)?.length, 2);
  assert.equal(sparkline([ping("a", 0, 10)], 100, 20), "");
});

test("sparkline breaks where nothing was measured", () => {
  const p = sparkline([ping("a", 90_000, 10), ping("a", 80_000, 12), ping("a", 20_000, 11), ping("a", 0, 11)], 100, 20);
  assert.equal(p.match(/M/g)?.length, 2);
});
