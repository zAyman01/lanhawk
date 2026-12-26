// Router status, kept live by `router_status` events.

import { api, onLanEvent } from "./api";
import { shared } from "./shared";
import type { AdapterKind, RouterStatus } from "./types";

export const ADAPTER_LABEL: Record<AdapterKind, string> = {
  ssh: "SSH",
  fritzbox: "FRITZ!Box",
  mikrotik: "MikroTik",
  zte: "ZTE",
  snmp: "SNMP",
  upnp_igd: "UPnP",
  passive: "No router access",
};

const status = shared<RouterStatus>(api.routerStatus, (s) => {
  void onLanEvent((e) => {
    if (e.type === "router_status") s.set(e.data);
  });
});

export const useRouter = status.useValue;

/** Whether a login would add data use per device: only these routers count it. */
export function loginCountsDevices(r: RouterStatus): boolean {
  return !r.login && r.detected.some((d) => d.kind === "ssh" || d.kind === "mikrotik");
}
