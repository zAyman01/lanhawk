import assert from "node:assert/strict";
import { test } from "node:test";
import { networkName, notScanned, scanState } from "../src/scanState.ts";
import type { Network } from "../src/types.ts";

const network = (scan: boolean | null, adapters = ["Wi-Fi"]): Network => ({
  gateway: { ip: "192.168.1.1", mac: "02:00:00:00:00:01" },
  adapters,
  scan,
});

test("one allowed network is enough, and an open question comes before a no", () => {
  assert.equal(scanState(null), "unknown");
  assert.equal(scanState([]), "unknown");
  assert.equal(scanState([network(null)]), "waiting");
  assert.equal(scanState([network(false)]), "refused");
  assert.equal(scanState([network(false), network(null)]), "waiting");
  assert.equal(scanState([network(null), network(true)]), "scanned");
});

test("says only then that the network is not scanned", () => {
  assert.match(notScanned("waiting") ?? "", /until you allow it/);
  assert.match(notScanned("refused") ?? "", /Settings/);
  assert.equal(notScanned("scanned"), null);
  assert.equal(notScanned("unknown"), null);
});

test("a network goes by its adapters and router", () => {
  assert.equal(networkName(network(null)), "Wi-Fi, router 192.168.1.1");
  assert.equal(networkName(network(null, ["Ethernet", "Wi-Fi"])), "Ethernet and Wi-Fi, router 192.168.1.1");
});
