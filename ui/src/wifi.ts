// Wi-Fi status: read when first used, then `lanhawk://wifi` pushes every 2 s
// while live mode is on.

import { api, onWifi } from "./api";
import { shared } from "./shared";
import type { WifiStatus } from "./types";

const status = shared<WifiStatus>(api.wifiSnapshot, (s) => {
  void onWifi(s.set);
});

export const useWifi = status.useValue;

/** Reads the current link again, for pages without live mode. */
export const reloadWifi = status.reload;
