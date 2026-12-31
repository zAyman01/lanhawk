// Typed wrappers over the Tauri commands and events (crates/lanhawk-app).

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Alert,
  DataPlan,
  Device,
  DeviceType,
  DeviceUsage,
  GatewayInfo,
  HelperState,
  InternetUsage,
  LanEvent,
  Network,
  Outage,
  PresenceInterval,
  RollupBucket,
  RouterCredentials,
  RouterStatus,
  Sample,
  SampleRollup,
  Settings,
  SpeedTest,
  UpdateStatus,
  UsagePoint,
  UsageRange,
  UsageSeries,
  UsageSummary,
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
  /** null goes back to the automatic guess. */
  setDeviceType: (id: number, deviceType: DeviceType | null) =>
    invoke<Device>("set_device_type", { id, deviceType }),
  forgetDevice: (id: number) => invoke<void>("forget_device", { id }),
  wakeDevice: (id: number) => invoke<void>("wake_device", { id }),
  alerts: (from: number, to: number) => invoke<Alert[]>("alerts", { from, to }),
  outages: (from: number, to: number) => invoke<Outage[]>("outages", { from, to }),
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
  usageSummary: (range: UsageRange) => invoke<UsageSummary>("usage_summary", { range }),
  usageSeries: (range: UsageRange) => invoke<UsageSeries>("usage_series", { range }),
  usageApp: (app: number, range: UsageRange) => invoke<UsagePoint[]>("usage_app", { app, range }),
  deviceUsageSummary: (range: UsageRange) => invoke<DeviceUsage[]>("device_usage_summary", { range }),
  deviceUsageSeries: (range: UsageRange) => invoke<UsageSeries>("device_usage_series", { range }),
  deviceUsage: (device: number, range: UsageRange) =>
    invoke<UsagePoint[]>("device_usage", { device, range }),
  internetUsage: (range: UsageRange) => invoke<InternetUsage>("internet_usage", { range }),
  dataPlan: () => invoke<DataPlan>("data_plan"),
  /** Bytes the provider counted in this cycle; null goes back to Lanhawk's count. */
  setDataUsed: (used: number | null) => invoke<DataPlan>("set_data_used", { used }),
  networks: () => invoke<Network[]>("networks"),
  answerNetwork: (gateway: GatewayInfo, scan: boolean) => invoke<void>("answer_network", { gateway, scan }),
  routerStatus: () => invoke<RouterStatus>("router_status"),
  openRouterPage: () => invoke<void>("open_router_page"),
  setRouterCredentials: (credentials: RouterCredentials) =>
    invoke<void>("set_router_credentials", { credentials }),
  clearRouterCredentials: () => invoke<void>("clear_router_credentials"),
  generateRouterKey: () => invoke<string>("generate_router_key"),
  detectRouter: () => invoke<void>("detect_router"),
  getAutostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (on: boolean) => invoke<void>("set_autostart", { on }),
  updateStatus: () => invoke<UpdateStatus>("update_status"),
  checkUpdate: () => invoke<void>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
  openReleasePage: (version: string) => invoke<void>("open_release_page", { version }),
  appIcon,
};

const icons = new Map<string, Promise<string | null>>();

/** Object URL of the exe's icon, or null for the generic icon. Cached per path. */
function appIcon(path: string): Promise<string | null> {
  let hit = icons.get(path);
  if (!hit) {
    hit = invoke<ArrayBuffer>("app_icon", { path })
      .then((buf) =>
        buf.byteLength ? URL.createObjectURL(new Blob([buf], { type: "image/png" })) : null,
      )
      .catch(() => null);
    icons.set(path, hit);
  }
  return hit;
}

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

export function onUpdate(cb: (s: UpdateStatus) => void): Promise<UnlistenFn> {
  return listen<UpdateStatus>("lanhawk://update", (e) => cb(e.payload));
}

/** Command errors arrive as plain strings. */
export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : "Something went wrong.";
}
