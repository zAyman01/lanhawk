// What Lanhawk can tell about how safe the network is set up. It judges only
// facts it already has and says so when one is missing. No I/O, so
// `node --test` can run it.

import { displayName } from "./devices.ts";
import { notScanned, type ScanState } from "./scanState.ts";
import type { Device, PortForward, RouterStatus, WifiSecurity, WifiStatus } from "./types";

/** Worst first; "unknown" could not be checked. */
export const LEVELS = ["bad", "warn", "tip", "unknown", "ok"] as const;
export type Level = (typeof LEVELS)[number];

export interface Check {
  id: "wifi" | "devices" | "router" | "ports" | "admin" | "snmp" | "upnp" | "address" | "firmware";
  level: Level;
  title: string;
  text: string;
}

export interface Facts {
  router: RouterStatus | null;
  wifi: WifiStatus | null;
  devices: readonly Device[];
  /** The background service answers; only it knows the router. */
  service: boolean;
  /** Without a scan nothing is known about the devices and the router. */
  scan: ScanState;
}

/** Services made for a home network, not for strangers, by their TCP port. */
const PRIVATE_SERVICES: readonly (readonly [number, string])[] = [
  [23, "Telnet"],
  [139, "Windows file sharing"],
  [445, "Windows file sharing"],
  [3389, "Remote Desktop"],
  [5900, "screen sharing (VNC)"],
];

/** Their ports also lie inside ranges that games use, so only one alone counts. */
const DATABASES: readonly number[] = [1433, 3306, 5432, 6379, 27017];

const EVERY_PORT = 65_000;

/** What a forward exposes that should never face the internet, or null. */
export function exposedService(p: PortForward): string | null {
  const size = p.external[1] - p.external[0];
  if (size >= EVERY_PORT) return "every port";
  if (p.protocol === "udp") return null;
  if (size === 0 && DATABASES.includes(p.internal_port)) return "a database";
  const inside = PRIVATE_SERVICES.find(([port]) => port >= p.internal_port && port <= p.internal_port + size);
  return inside?.[1] ?? null;
}

/** "443 TCP", "5000–5010 TCP and UDP", "All ports UDP". */
export function portText(p: PortForward): string {
  const [first, last] = p.external;
  const ports = last - first >= EVERY_PORT ? "All ports" : first === last ? `${first}` : `${first}–${last}`;
  return `${ports} ${{ tcp: "TCP", udp: "UDP", both: "TCP and UDP" }[p.protocol]}`;
}

/** Whether the router's own settings were read, not only what apps opened. */
function listsEveryPort(r: RouterStatus): boolean {
  return (
    r.adapter === "fritzbox" ||
    r.adapter === "mikrotik" ||
    (r.adapter === "ssh" && (r.firmware?.startsWith("OpenWrt") ?? false))
  );
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** "a, b, c and 6 more". */
function names(all: readonly string[]): string {
  const shown = all.slice(0, 3);
  const more = all.length - shown.length;
  if (more > 0) return `${shown.join(", ")} and ${more} more`;
  return shown.length > 1 ? `${shown.slice(0, -1).join(", ")} and ${shown[shown.length - 1]}` : (shown[0] ?? "");
}

type Finding = Omit<Check, "id">;

const WIFI: Record<WifiSecurity, Finding> = {
  open: {
    level: "bad",
    title: "Your Wi-Fi has no password",
    text: "Anyone nearby can join it and read what is not encrypted. Turn on WPA2 or WPA3 with a long password on the router's page.",
  },
  wep: {
    level: "bad",
    title: "Your Wi-Fi uses WEP, which can be broken in minutes",
    text: "Switch it to WPA2 or WPA3 on the router's page. A device that knows only WEP is better replaced.",
  },
  wpa: {
    level: "warn",
    title: "Your Wi-Fi still allows old encryption",
    text: "This link uses WPA or its TKIP cipher, both with known weaknesses. Choose WPA2 with AES, or WPA3, on the router's page.",
  },
  enhanced_open: {
    level: "warn",
    title: "Anyone can join your Wi-Fi",
    text: "Each link is encrypted, but there is no password, so strangers can use your network. Set WPA2 or WPA3 on the router's page.",
  },
  wpa2: {
    level: "ok",
    title: "Your Wi-Fi is protected with WPA2",
    text: "Good protection with a long password. WPA3 is stronger, if your router and devices offer it.",
  },
  wpa3: { level: "ok", title: "Your Wi-Fi is protected with WPA3", text: "The strongest protection Wi-Fi has." },
  unknown: {
    level: "unknown",
    title: "Wi-Fi protection",
    text: "Windows does not say how this Wi-Fi is protected.",
  },
};

function wifiFinding(w: WifiStatus | null): Finding {
  if (w?.type === "ready" && w.data.link) return WIFI[w.data.link.security];
  return {
    level: "unknown",
    title: "Wi-Fi protection",
    text:
      w?.type === "location_denied"
        ? "Windows hides Wi-Fi details until you allow location access."
        : "This PC is not on Wi-Fi now, so Lanhawk cannot see how it is protected.",
  };
}

function deviceFinding(devices: readonly Device[], blocked: string | null): Finding {
  if (blocked) return { level: "unknown", title: "Devices", text: blocked };
  if (devices.length === 0) {
    return { level: "unknown", title: "Devices", text: "No devices found yet." };
  }
  const strangers = devices.filter((d) => d.online && !d.trusted).map(displayName);
  if (strangers.length === 0) {
    return { level: "ok", title: "You trust every device online", text: "Lanhawk tells you when another one appears." };
  }
  return {
    level: "warn",
    title: `${count(strangers.length, "device online is", "devices online are")} not marked as trusted`,
    text: `${names(strangers)}. Mark the ones you know as trusted. If one is a stranger, change the Wi-Fi password.`,
  };
}

function portFinding(r: RouterStatus): Finding {
  const byHand = listsEveryPort(r) ? "" : " Ports set by hand on the router's page may be missing here.";
  if (!r.port_forwards) {
    return {
      level: "unknown",
      title: "Ports open to the internet",
      text: "This router does not tell Lanhawk which ports it opens. Look for port forwarding on the router's page.",
    };
  }
  const open = r.port_forwards.filter((p) => p.enabled);
  const risky = open.flatMap((p) => {
    const service = exposedService(p);
    return service ? [{ service, on: p.internal_ip ?? "a device" }] : [];
  });
  if (risky.length > 0) {
    const first = risky[0]!;
    const one = first.service.charAt(0).toUpperCase() + first.service.slice(1);
    return {
      level: "bad",
      title: risky.length === 1 ? `${one} is open to the internet` : `${risky.length} risky ports are open to the internet`,
      text: `Anyone can try to get in: ${names(risky.map((x) => `${x.service} on ${x.on}`))}. Close it on the router's page and use a VPN to reach home.${byHand}`,
    };
  }
  if (open.length > 0) {
    return {
      level: "warn",
      title: `${count(open.length, "port is", "ports are")} open to the internet`,
      text: `The internet can reach the device behind each one. Close those you do not use.${byHand}`,
    };
  }
  return { level: "ok", title: "No open ports found", text: `The router passes nothing in from the internet.${byHand}` };
}

function adminFinding(r: RouterStatus): Finding {
  switch (r.admin_page) {
    case "https":
      return { level: "ok", title: "The router's page is encrypted", text: "Others on your network cannot read its password." };
    case "http":
      return {
        level: "warn",
        title: "The router's page is not encrypted",
        text: "Others on your network could read its password when you sign in. Turn on HTTPS there, if the router offers it.",
      };
    case null:
      return { level: "unknown", title: "The router's page", text: "No settings page answered at the router's address." };
  }
}

/** Address ranges a router should not have on its internet side. */
function addressFinding(ip: string | null): Finding | null {
  const [a, b] = (ip ?? "").split(".").map(Number);
  if (a === undefined || b === undefined) return null;
  if (a === 100 && b >= 64 && b <= 127) {
    return {
      level: "tip",
      title: "Your provider gives you a shared address",
      text: "Nobody can reach your network directly from the internet. Hosting games or reaching home from outside needs a VPN, or a public address from your provider.",
    };
  }
  if (a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)) {
    return {
      level: "tip",
      title: "Your router sits behind another router",
      text: "Both translate addresses, which can break games and calls. Set the provider's box to bridge mode, or your own router to access point mode.",
    };
  }
  return null;
}

function routerFindings(r: RouterStatus): (Check | null)[] {
  const address = addressFinding(r.external_ip);
  return [
    { id: "ports", ...portFinding(r) },
    { id: "admin", ...adminFinding(r) },
    r.snmp_public
      ? {
          id: "snmp",
          level: "warn",
          title: "The router answers anyone who asks (SNMP)",
          text: "Every device at home can read its details with the word \"public\". Turn SNMP off on the router's page, or change that word.",
        }
      : { id: "snmp", level: "ok", title: "The router keeps its details to itself", text: "It does not answer SNMP requests that use the word \"public\"." },
    r.detected.some((d) => d.kind === "upnp_igd")
      ? {
          id: "upnp",
          level: "tip",
          title: "Apps can open ports by themselves (UPnP)",
          text: "Handy for games and calls, but malware can use it too. If nothing needs it, turn it off on the router's page. Lanhawk may then lose the internet speed it reads this way.",
        }
      : null,
    address && { id: "address", ...address },
    {
      id: "firmware",
      level: "tip",
      title: "Keep the router's software up to date",
      text: `${r.firmware ? `It runs ${r.firmware}.` : "Lanhawk cannot read its version."} Look for an update on the router's page: Lanhawk cannot tell whether there is one.`,
    },
  ];
}

/** Every check, worst first. */
export function securityChecks({ router, wifi, devices, service, scan }: Facts): Check[] {
  const blocked = notScanned(scan);
  const missing = !service
    ? "This needs the background service. Repair it from the banner above."
    : (blocked ?? (!router || router.checking
      ? "Lanhawk is still looking at your router."
      : !router.gateway
        ? "No router found. Connect this PC to a network first."
        : null));
  const checks: (Check | null)[] = [
    { id: "wifi", ...wifiFinding(wifi) },
    { id: "devices", ...deviceFinding(devices, blocked) },
    ...(router && !missing ? routerFindings(router) : [{ id: "router", level: "unknown", title: "Router checks", text: missing! } as const]),
  ];
  return checks.filter((c) => c !== null).sort((a, b) => LEVELS.indexOf(a.level) - LEVELS.indexOf(b.level));
}

/** The result as one level: fine as soon as one check was done and none found a problem. */
export function overall(checks: readonly Check[]): Exclude<Level, "tip"> {
  const has = (level: Level) => checks.some((c) => c.level === level);
  if (has("bad")) return "bad";
  if (has("warn")) return "warn";
  return has("tip") || has("ok") ? "ok" : "unknown";
}

/** The result in one or two sentences. */
export function verdict(checks: readonly Check[]): string {
  const n = (level: Level) => checks.filter((c) => c.level === level).length;
  const [bad, warn, unknown] = [n("bad"), n("warn"), n("unknown")];
  const parts = [
    ...(bad ? [count(bad, "problem to fix", "problems to fix")] : []),
    ...(warn ? [count(warn, "thing to look at", "things to look at")] : []),
  ];
  const main = parts.length ? `${parts.join(" and ")}.` : "Nothing needs fixing.";
  return unknown ? `${main} ${count(unknown, "check", "checks")} could not be done.` : main;
}
