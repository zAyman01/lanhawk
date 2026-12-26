// The routers Lanhawk can sign in to, and how to prepare each. No I/O, so
// `node --test` can run it.

import type { RouterStatus } from "./types";

/** What the login form asks for. */
export type LoginForm = "ssh" | "fritzbox" | "mikrotik" | "zte" | "snmp";

export interface RouterKind {
  id: "openwrt" | "asus" | "ddwrt" | "freshtomato" | "fritzbox" | "mikrotik" | "zte" | "snmp";
  label: string;
  form: LoginForm;
  /** User name the router ships with. */
  user: string;
  /** What Lanhawk can show with the login. */
  adds: string;
  /** What to do on the router first, in order. */
  steps: readonly [string, ...string[]];
  /** Where the router keeps the keys allowed to sign in. */
  keys?: string;
}

const NAMES_AND_TOTALS = "Names of connected devices and data use of the whole network.";

export const ROUTER_KINDS: readonly RouterKind[] = [
  {
    id: "openwrt",
    label: "OpenWrt",
    form: "ssh",
    user: "root",
    adds: "Names of connected devices, open ports, data use of the whole network, and per device with the nlbwmon package.",
    steps: ["SSH is on by default. Use the password of the router's page."],
    keys: "System, Administration, SSH-Keys",
  },
  {
    id: "asus",
    label: "ASUS (ASUSWRT, Merlin)",
    form: "ssh",
    user: "admin",
    adds: NAMES_AND_TOTALS,
    steps: [
      "On the router's page, open Administration, System.",
      "Set Enable SSH to LAN only, and press Apply.",
      "Use the name and password of the router's page.",
    ],
    keys: "Administration, System, Authorized Keys",
  },
  {
    id: "ddwrt",
    label: "DD-WRT",
    form: "ssh",
    user: "root",
    adds: NAMES_AND_TOTALS,
    steps: [
      "On the router's page, open Services and turn on SSHd under Secure Shell.",
      "The user name is always root. The password is that of the router's page.",
    ],
    keys: "Services, Secure Shell, Authorized Keys",
  },
  {
    id: "freshtomato",
    label: "FreshTomato",
    form: "ssh",
    user: "root",
    adds: NAMES_AND_TOTALS,
    steps: [
      "On the router's page, open Administration, Admin Access.",
      "Under SSH Daemon, choose Enable at Startup, and save.",
      "The user name is root. The password is that of the router's page.",
    ],
    keys: "Administration, Admin Access, Authorized Keys",
  },
  {
    id: "fritzbox",
    label: "FRITZ!Box",
    form: "fritzbox",
    user: "",
    adds: "Names of connected devices, data use of the whole network, and open ports.",
    steps: [
      "On the box's page, open Home Network, Network, Network Settings.",
      "Allow access for applications, and transmit status information over UPnP.",
      "Under System, FRITZ!Box Users, use or add a user. Its right to the FRITZ!Box settings adds the version and open ports.",
    ],
  },
  {
    id: "mikrotik",
    label: "MikroTik",
    form: "mikrotik",
    user: "admin",
    adds: "Names of connected devices, open ports, data use of the whole network, and per device with Kid Control.",
    steps: [
      "Add a user for Lanhawk in a group that has only the policies read and api.",
      "Under IP, Services, turn on api-ssl, which needs a certificate on the router. Without one, turn on api.",
    ],
  },
  {
    id: "zte",
    label: "ZTE",
    form: "zte",
    user: "admin",
    adds: NAMES_AND_TOTALS,
    steps: [
      "Use the name and password of the router's page. They are often printed on the router.",
      "ZTE models differ, so some give less. After somebody else signs in on the page, Lanhawk stays away for 15 minutes.",
    ],
  },
  {
    id: "snmp",
    label: "Another router, over SNMP",
    form: "snmp",
    user: "",
    adds: "Data use of the whole network and, on some routers, connected devices.",
    steps: [
      "Turn on SNMP on the router's page, read only and for the home network only.",
      "Choose version 3 if the router has it: with version 2c, others at home can read the community name.",
    ],
  },
];

const kind = (id: RouterKind["id"]) => ROUTER_KINDS.find((k) => k.id === id) ?? null;

/** The kind the detection points to, or null when the user has to say it. */
export function guessKind({ detected, maker }: Pick<RouterStatus, "detected" | "maker">): RouterKind | null {
  const best = detected.find((d) => d.needs_credentials) ?? detected.find((d) => d.kind === "snmp");
  switch (best?.kind) {
    case "fritzbox":
    case "mikrotik":
    case "zte":
    case "snmp":
      return kind(best.kind);
    case "ssh": {
      const text = `${best.detail} ${maker}`;
      if (text.includes("OpenWrt")) return kind("openwrt");
      if (text.includes("DD-WRT")) return kind("ddwrt");
      return text.toUpperCase().includes("ASUS") ? kind("asus") : null;
    }
    default:
      return null;
  }
}

/** What the router calls itself, or what gave it away. */
export function routerName(
  r: Pick<RouterStatus, "gateway" | "adapter" | "detected" | "model" | "maker">,
): string {
  const named = r.detected.filter((d) => d.detail !== null);
  const seen = named.find((d) => d.kind === r.adapter) ?? named[0];
  return r.model ?? seen?.detail ?? r.maker ?? `Router at ${r.gateway}`;
}
