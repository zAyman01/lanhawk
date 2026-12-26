// The networks this PC is on and the user's answers, kept live by `networks`
// events.

import { api, onLanEvent } from "./api";
import { scanState, type ScanState } from "./scanState";
import { shared } from "./shared";
import type { Network } from "./types";

const networks = shared<Network[]>(api.networks, (s) => {
  void onLanEvent((e) => {
    if (e.type === "networks") s.set(e.data);
  });
});

export const useNetworks = networks.useValue;

export function useScanState(): ScanState {
  return scanState(useNetworks());
}
