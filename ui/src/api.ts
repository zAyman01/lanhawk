// Typed wrappers over the Tauri commands and events (crates/lanhawk-app).

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Device,
  HelperState,
  LanEvent,
  PresenceInterval,
  RollupBucket,
  Sample,
  SampleRollup,
  Settings,
  SpeedTest,
  WifiStatus,
} from "./types";

export const api = {
  helperState: () => invoke<HelperState>("helper_state"),
  listDevices: () => invoke<Device[]>("list_devices"),
  devicePresence: (id: number, from: number, to: number) =>
    invoke<PresenceInterval[]>("device_presence", { id, from, to }),
  setLabel: (id: number, label: string | null) => invoke<Device>("set_label", { id, label }),
  setPinned: (id: number, pinned: boolean) => invoke<Device>("set_pinned", { id, pinned }),
  setTrusted: (id: number, trusted: boolean) => invoke<Device>("set_trusted", { id, trusted }),
  mergeDevices: (from: number, into: number) => invoke<Device>("merge_devices", { from, into }),
  repairHelper: () => invoke<void>("repair_helper"),
  setLive: (on: boolean) => invoke<void>("set_live", { on }),
  samplesRange: (from: number, to: number) => invoke<Sample[]>("samples_range", { from, to }),
  sampleRollups: (bucket: RollupBucket, from: number, to: number) =>
    invoke<SampleRollup[]>("sample_rollups", { bucket, from, to }),
  startSpeedTest: () => invoke<number>("start_speed_test"),
  cancelSpeedTest: () => invoke<void>("cancel_speed_test"),
  speedTests: (limit: number) => invoke<SpeedTest[]>("speed_tests", { limit }),
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<Settings>("set_settings", { settings }),
  wifiSnapshot: () => invoke<WifiStatus>("wifi_snapshot"),
  openLocationSettings: () => invoke<void>("open_location_settings"),
};

export function onLanEvent(cb: (e: LanEvent) => void): Promise<UnlistenFn> {
  return listen<LanEvent>("lanhawk://event", (e) => cb(e.payload));
}

export function onResync(cb: () => void): Promise<UnlistenFn> {
  return listen("lanhawk://resync", () => cb());
}

export function onHelperState(cb: (s: HelperState) => void): Promise<UnlistenFn> {
  return listen<HelperState>("lanhawk://helper_state", (e) => cb(e.payload));
}

export function onWifi(cb: (s: WifiStatus) => void): Promise<UnlistenFn> {
  return listen<WifiStatus>("lanhawk://wifi", (e) => cb(e.payload));
}

/** Command errors arrive as plain strings. */
export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : "Something went wrong.";
}
