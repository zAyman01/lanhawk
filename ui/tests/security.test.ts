import assert from "node:assert/strict";
import { test } from "node:test";
import { exposedService, overall, portText, securityChecks, verdict, type Check, type Level } from "../src/security.ts";
import type { Device, PortForward, RouterStatus, WifiSecurity, WifiStatus } from "../src/types.ts";

function router(change: Partial<RouterStatus> = {}): RouterStatus {
  return {
    gateway: "192.168.1.1",
    checking: false,
    adapter: "fritzbox",
    capabilities: {
      list_clients: true,
      client_traffic: false,
      wan_totals: true,
      read_config: false,
      write_config: false,
      reboot: false,
    },
    detected: [],
    login: "fritzbox",
    maker: null,
    model: "FRITZ!Box 7590",
    firmware: "8.02",
    uptime_secs: 1,
    external_ip: "203.0.113.9",
    port_forwards: [],
    admin_page: "https",
    snmp_public: false,
    clients: 3,
    wan: null,
    hint: null,
    error: null,
    polled_at: 1,
    ...change,
  };
}

function wifi(security: WifiSecurity): WifiStatus {
  return {
    type: "ready",
    data: {
      link: {
        ssid: "Home",
        bssid: "00:00:00:00:00:01",
        security,
        band: "5",
        channel: 36,
        signal_dbm: -50,
        signal_quality: 90,
        rx_mbps: 1,
        tx_mbps: 1,
        phy: "Wi-Fi 6",
      },
      nearby: [],
      congestion: [],
      best: {},
    },
  };
}

function port(change: Partial<PortForward> = {}): PortForward {
  return {
    protocol: "tcp",
    external: [32400, 32400],
    internal_port: 32400,
    internal_ip: "192.168.1.20",
    description: "Plex",
    enabled: true,
    ...change,
  };
}

const device = (id: number, change: Partial<Device>): Device => ({
  id,
  mac: `02:00:00:00:00:0${id}`,
  private_mac: false,
  ip: `192.168.1.${id}`,
  hostname: `host-${id}`,
  vendor: null,
  device_type: "pc",
  type_by_user: false,
  first_seen: 0,
  last_seen: 0,
  online: true,
  label: null,
  pinned: false,
  trusted: true,
  merged_into: null,
  ...change,
});

const HOME = { router: router(), wifi: wifi("wpa3"), devices: [device(1, {})], service: true, scan: "scanned" as const };

function check(id: Check["id"], change: Partial<Parameters<typeof securityChecks>[0]>): Check | undefined {
  return securityChecks({ ...HOME, ...change }).find((c) => c.id === id);
}
const level = (id: Check["id"], change: Partial<Parameters<typeof securityChecks>[0]>) => check(id, change)?.level;

test("a well-kept network has nothing to fix", () => {
  const levels = new Set(securityChecks(HOME).map((c) => c.level));
  assert.ok(!levels.has("bad") && !levels.has("warn") && !levels.has("unknown"));
  assert.equal(verdict(securityChecks(HOME)), "Nothing needs fixing.");
});

test("a network that is not scanned is not judged", () => {
  for (const scan of ["waiting", "refused"] as const) {
    // What was known from another network does not count here.
    const checks = securityChecks({ ...HOME, devices: [device(1, { trusted: false })], scan });
    assert.deepEqual(checks.map((c) => [c.id, c.level]), [
      ["devices", "unknown"],
      ["router", "unknown"],
      ["wifi", "ok"],
    ]);
    assert.ok(checks.slice(0, 2).every((c) => c.text.includes("not scanned")));
  }
});

test("Wi-Fi protection", () => {
  const want: [WifiSecurity, string][] = [
    ["open", "bad"],
    ["wep", "bad"],
    ["wpa", "warn"],
    ["enhanced_open", "warn"],
    ["wpa2", "ok"],
    ["wpa3", "ok"],
    ["unknown", "unknown"],
  ];
  for (const [security, expected] of want) assert.equal(level("wifi", { wifi: wifi(security) }), expected, security);
  for (const w of [null, { type: "no_adapter" }, { type: "location_denied" }, { type: "radio_off" }] as const)
    assert.equal(level("wifi", { wifi: w }), "unknown");
  const offline = wifi("wpa2");
  if (offline.type === "ready") offline.data.link = null;
  assert.equal(level("wifi", { wifi: offline }), "unknown");
});

test("ports: none, some, risky, untold", () => {
  const ports = (p: PortForward[] | null, change: Partial<RouterStatus> = {}) => ({
    router: router({ port_forwards: p, ...change }),
  });
  assert.equal(level("ports", ports([])), "ok");
  assert.equal(level("ports", ports([port()])), "warn");
  assert.equal(level("ports", ports([port({ enabled: false })])), "ok");
  assert.equal(level("ports", ports(null)), "unknown");
  const rdp = check("ports", ports([port(), port({ external: [50000, 50000], internal_port: 3389 })]))!;
  assert.equal(rdp.level, "bad");
  assert.match(rdp.title, /Remote Desktop/);
  assert.match(rdp.text, /192\.168\.1\.20/);
});

test("a list that only UPnP gave may miss ports set by hand", () => {
  const text = (change: Partial<RouterStatus>) => check("ports", { router: router(change) })!.text;
  assert.doesNotMatch(text({ adapter: "fritzbox" }), /by hand/);
  assert.doesNotMatch(text({ adapter: "ssh", firmware: "OpenWrt 23.05.5" }), /by hand/);
  assert.match(text({ adapter: "ssh", firmware: "ASUSWRT 3.0.0.4.388" }), /by hand/);
  assert.match(text({ adapter: "zte" }), /by hand/);
  assert.match(text({ adapter: "zte", port_forwards: [port()] }), /by hand/);
});

test("services nobody should offer to the internet, whatever the outside port", () => {
  assert.equal(exposedService(port()), null);
  assert.equal(exposedService(port({ internal_port: 445 })), "Windows file sharing");
  assert.equal(exposedService(port({ external: [23, 23], internal_port: 23 })), "Telnet");
  // 3380 to 3399 passed to the same ports inside.
  assert.equal(exposedService(port({ external: [3380, 3399], internal_port: 3380 })), "Remote Desktop");
  assert.equal(exposedService(port({ internal_port: 3389, protocol: "udp" })), null);
  assert.equal(exposedService(port({ internal_port: 3389, protocol: "both" })), "Remote Desktop");
  assert.equal(exposedService(port({ external: [0, 65535], internal_port: 0 })), "every port");
  assert.equal(exposedService(port({ external: [1, 65535], internal_port: 1 })), "every port");
});

test("port text", () => {
  assert.equal(portText(port()), "32400 TCP");
  assert.equal(portText(port({ external: [5000, 5010], protocol: "both" })), "5000–5010 TCP and UDP");
  assert.equal(portText(port({ external: [0, 65535], protocol: "udp" })), "All ports UDP");
});

test("router page, SNMP, UPnP and address", () => {
  const r = (change: Partial<RouterStatus>) => ({ router: router(change) });
  assert.equal(level("admin", r({})), "ok");
  assert.equal(level("admin", r({ admin_page: "http" })), "warn");
  assert.equal(level("admin", r({ admin_page: null })), "unknown");
  assert.equal(level("snmp", r({})), "ok");
  assert.equal(level("snmp", r({ snmp_public: true })), "warn");
  assert.equal(level("upnp", r({})), undefined);
  const upnp = { kind: "upnp_igd", confidence: 0.5, needs_credentials: false, detail: null } as const;
  assert.equal(level("upnp", r({ detected: [upnp] })), "tip");
  assert.equal(level("address", r({})), undefined);
  assert.equal(level("address", r({ external_ip: null })), undefined);
  assert.match(check("address", r({ external_ip: "100.64.0.1" }))!.title, /shared/);
  assert.match(check("address", r({ external_ip: "100.127.255.254" }))!.title, /shared/);
  assert.equal(level("address", r({ external_ip: "100.128.0.1" })), undefined);
  for (const ip of ["192.168.0.2", "10.1.1.1", "172.16.0.9", "172.31.0.9"])
    assert.match(check("address", r({ external_ip: ip }))!.title, /another router/, ip);
  assert.equal(level("address", r({ external_ip: "172.32.0.1" })), undefined);
});

test("untrusted devices count only while online", () => {
  const list = [device(1, {}), device(2, { trusted: false }), device(3, { trusted: false, online: false })];
  const c = check("devices", { devices: list })!;
  assert.equal(c.level, "warn");
  assert.match(c.text, /host-2/);
  assert.doesNotMatch(c.text, /host-3/);
  assert.equal(level("devices", { devices: [] }), "unknown");
  const many = Array.from({ length: 9 }, (_, i) => device(i + 1, { trusted: false }));
  assert.match(check("devices", { devices: many })!.text, /host-1, host-2, host-3 and 6 more/);
});

test("without router facts there is one line, not a row of guesses", () => {
  for (const change of [
    { service: false },
    { router: null },
    { router: router({ gateway: null }) },
    { router: router({ checking: true, polled_at: null }) },
  ]) {
    const ids = securityChecks({ ...HOME, ...change }).map((c) => c.id);
    assert.ok(ids.includes("router"));
    for (const id of ["ports", "admin", "snmp", "upnp", "address", "firmware"]) assert.ok(!ids.includes(id as Check["id"]));
  }
});

test("worst first, and a verdict in words", () => {
  const checks = securityChecks({
    ...HOME,
    wifi: wifi("open"),
    router: router({ admin_page: "http", snmp_public: true, port_forwards: null }),
  });
  const order = ["bad", "warn", "tip", "unknown", "ok"];
  const ranks = checks.map((c) => order.indexOf(c.level));
  assert.deepEqual(ranks, [...ranks].sort((a, b) => a - b));
  assert.equal(verdict(checks), "1 problem to fix and 2 things to look at. 1 check could not be done.");
});

test("a range is not a database because it happens to contain its port", () => {
  assert.equal(exposedService(port({ external: [27017, 27017], internal_port: 27017 })), "a database");
  // What Steam's servers ask for.
  assert.equal(exposedService(port({ external: [27015, 27030], internal_port: 27015 })), null);
  assert.equal(exposedService(port({ external: [27017, 27030], internal_port: 27017 })), null);
});

test("the result as one level", () => {
  const of = (...levels: Level[]) => overall(levels.map((level) => ({ id: "wifi", level, title: "", text: "" })));
  assert.equal(of("ok", "bad", "warn"), "bad");
  assert.equal(of("ok", "tip", "warn"), "warn");
  assert.equal(of("tip", "unknown"), "ok");
  assert.equal(of("unknown", "ok"), "ok");
  // Nothing was checked, so nothing is known to be fine.
  assert.equal(of("unknown", "unknown"), "unknown");
  assert.equal(of(), "unknown");
});
