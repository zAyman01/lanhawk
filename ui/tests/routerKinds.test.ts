import assert from "node:assert/strict";
import { test } from "node:test";
import { guessKind, routerName } from "../src/routerKinds.ts";
import type { AdapterKind, DetectedAdapter } from "../src/types.ts";

const seen = (kind: AdapterKind, detail: string | null = null, needs_credentials = true): DetectedAdapter => ({
  kind,
  confidence: 0.9,
  needs_credentials,
  detail,
});

test("the form starts with the router that was recognized", () => {
  const guess = (...detected: DetectedAdapter[]) => guessKind({ detected, maker: null })?.id;
  assert.equal(guess(seen("fritzbox")), "fritzbox");
  assert.equal(guess(seen("mikrotik")), "mikrotik");
  assert.equal(guess(seen("zte")), "zte");
  assert.equal(guess(seen("ssh", "OpenWrt web interface")), "openwrt");
  assert.equal(guess(seen("ssh", "ASUS web interface")), "asus");
  assert.equal(guess(seen("ssh", "DD-WRT web interface")), "ddwrt");
  // The best one wins over what works without a login.
  assert.equal(guess(seen("ssh", "OpenWrt web interface"), seen("snmp", "Linux", false)), "openwrt");
  assert.equal(guess(seen("snmp", "Linux", false), seen("passive", null, false)), "snmp");
});

test("the card's maker tells apart routers that show only an SSH server", () => {
  const ssh = [seen("ssh", "Dropbear SSH")];
  assert.equal(guessKind({ detected: ssh, maker: "ASUSTek COMPUTER INC." })?.id, "asus");
  // Many routers use this server, so the user has to say which one it is.
  assert.equal(guessKind({ detected: ssh, maker: "TP-Link" }), null);
});

test("an unknown router is not guessed", () => {
  assert.equal(guessKind({ detected: [seen("upnp_igd", null, false), seen("passive", null, false)], maker: null }), null);
});

test("a router is called by its model, or by what gave it away", () => {
  const zte = [seen("zte", "ZTE H188A"), seen("passive", null, false)];
  const unnamed = { gateway: "192.168.1.1", adapter: "passive" as const, model: null, maker: "zte corporation" };
  assert.equal(routerName({ ...unnamed, detected: zte, model: "ZXHN H188A" }), "ZXHN H188A");
  // Without a login the adapter in use knows nothing about the router.
  assert.equal(routerName({ ...unnamed, detected: zte }), "ZTE H188A");
  // What the adapter in use says comes before a better guess that is not in use.
  assert.equal(
    routerName({ ...unnamed, detected: [seen("ssh", "Dropbear SSH"), seen("snmp", "AX1", false)], adapter: "snmp" }),
    "AX1",
  );
  assert.equal(routerName({ ...unnamed, detected: [] }), "zte corporation");
  assert.equal(routerName({ ...unnamed, detected: [], maker: null }), "Router at 192.168.1.1");
});
