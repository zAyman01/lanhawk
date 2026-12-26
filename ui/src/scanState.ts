// Whether Lanhawk may scan the network this PC is on, in words. No I/O, so
// `node --test` can run it.

import type { Network } from "./types";

/**
 * One allowed network is enough for "scanned". "waiting" needs the user's
 * answer. "unknown": no network, or not recognized yet.
 */
export type ScanState = "scanned" | "waiting" | "refused" | "unknown";

export function scanState(networks: readonly Network[] | null): ScanState {
  if (!networks?.length) return "unknown";
  if (networks.some((n) => n.scan)) return "scanned";
  return networks.some((n) => n.scan === null) ? "waiting" : "refused";
}

/** Why there is nothing to see; null when the network is scanned. */
export function notScanned(state: ScanState): string | null {
  switch (state) {
    case "waiting":
      return "This network is not scanned until you allow it.";
    case "refused":
      return "This network is not scanned, as you chose. You can change that in Settings.";
    case "scanned":
    case "unknown":
      return null;
  }
}

/** "Wi-Fi, router 192.168.1.1" */
export function networkName(n: Network): string {
  return `${n.adapters.join(" and ")}, router ${n.gateway.ip}`;
}
