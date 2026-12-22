// Mirrors of the Rust types as serde emits them (lanhawk-core, lanhawk-app).
// Timestamps are Unix milliseconds.

export type DeviceType =
  | "router"
  | "pc"
  | "phone"
  | "tablet"
  | "tv"
  | "printer"
  | "speaker"
  | "camera"
  | "console"
  | "iot"
  | "unknown";

export interface Device {
  id: number;
  mac: string;
  private_mac: boolean;
  ip: string | null;
  hostname: string | null;
  vendor: string | null;
  device_type: DeviceType;
  first_seen: number;
  last_seen: number;
  online: boolean;
  label: string | null;
  pinned: boolean;
  trusted: boolean;
  merged_into: number | null;
}

export type AlertKind = "new_device" | "untrusted_online";

export interface Alert {
  id: number;
  ts: number;
  device: number;
  kind: AlertKind;
  shown: boolean;
}

export type LanEvent =
  | { type: "device_seen"; data: Device }
  | { type: "new_device"; data: Device }
  | { type: "device_lost"; data: { id: number; at: number } }
  | { type: "device_updated"; data: Device }
  | { type: "devices_merged"; data: { from: number; into: number } }
  | { type: "alert"; data: Alert }
  | { type: "sample"; data: Sample }
  | { type: "speed_test_progress"; data: SpeedTestProgress }
  | { type: "speed_test_done"; data: SpeedTestOutcome }
  | { type: "usage_tick"; data: UsageTick }
  | { type: "device_usage_tick"; data: DeviceUsageTick }
  | { type: "router_status"; data: RouterStatus };

export type FallbackReason =
  | { type: "not_running" }
  | { type: "version_mismatch" }
  | { type: "access_denied" }
  | { type: "error"; data: string };

export type HelperState =
  | { type: "connected"; data: { helper_version: string } }
  | { type: "fallback"; data: { reason: FallbackReason } }
  | { type: "connecting" };

/** [start, end]; end is null while the interval is still open. */
export type PresenceInterval = [number, number | null];

// Metrics (lanhawk-core metrics.rs). Ping targets: "gateway", "1.1.1.1",
// "8.8.8.8", the custom host. DNS targets: "system", "1.1.1.1", "8.8.8.8".
export type SampleKind = "ping" | "dns";

export interface Sample {
  ts: number;
  target: string;
  kind: SampleKind;
  /** null when the probe was lost. */
  ms: number | null;
  /** 60 s rolling values; null on DNS samples. */
  jitter_ms: number | null;
  loss: number | null;
}

export type RollupBucket = "hour" | "day";

export interface SampleRollup {
  start: number;
  target: string;
  kind: SampleKind;
  count: number;
  lost: number;
  avg_ms: number | null;
  min_ms: number | null;
  max_ms: number | null;
  avg_jitter_ms: number | null;
}

// Speed tests (lanhawk-core speed.rs).
export type SpeedPhase = "latency" | "download" | "upload";
export type SpeedTrigger = "manual" | "scheduled";
export type Grade = "a_plus" | "a" | "b" | "c" | "d" | "f";

export interface SpeedTest {
  id: number;
  ts: number;
  down_bps: number;
  up_bps: number;
  latency_ms: number;
  loaded_latency_ms: number;
  grade: Grade;
  server: string;
  trigger: SpeedTrigger;
}

export interface SpeedTestProgress {
  run: number;
  phase: SpeedPhase;
  /** 0..1 within the phase. */
  fraction: number;
  current_bps: number | null;
  latency_ms: number | null;
}

export type SpeedTestOutcome =
  | { type: "finished"; data: { run: number; result: SpeedTest } }
  | { type: "failed"; data: { run: number; reason: string } }
  | { type: "cancelled"; data: { run: number } };

export interface Settings {
  probe_host: string | null;
  speedtest_every_hours: number | null;
  scan_interval_secs: number;
  raw_keep_days: number;
  hourly_keep_days: number;
  /** null picks the adapter automatically. */
  router_adapter: AdapterKind | null;
  notify_new_device: boolean;
  notify_untrusted: boolean;
  check_updates: boolean;
}

// Wi-Fi (lanhawk-wifi).
export type Band = "2.4" | "5" | "6";

export interface WifiLink {
  ssid: string | null;
  bssid: string;
  band: Band | null;
  channel: number | null;
  signal_dbm: number;
  signal_quality: number;
  rx_mbps: number | null;
  tx_mbps: number | null;
  phy: string;
}

export interface WifiNetwork {
  ssid: string | null;
  bssid: string;
  band: Band;
  channel: number;
  rssi_dbm: number;
  secured: boolean;
}

export interface ChannelLoad {
  band: Band;
  channel: number;
  networks: number;
  overlapping: number;
  strongest_dbm: number;
}

export interface WifiSnapshot {
  link: WifiLink | null;
  nearby: WifiNetwork[];
  congestion: ChannelLoad[];
}

export type WifiStatus =
  | { type: "ready"; data: WifiSnapshot }
  | { type: "no_adapter" }
  | { type: "radio_off" }
  | { type: "location_denied" }
  | { type: "error"; data: string };

// Usage by app and by device (crates/lanhawk-core/src/usage.rs). Bytes are u64 on the
// Rust side; JS numbers are exact up to 9 PB.

export type UsageRange = "today" | "week" | "month";

export interface ByteCounts {
  bytes_in: number;
  bytes_out: number;
}

export interface AppUsage {
  app_id: number;
  name: string;
  path: string | null;
  bytes_in: number;
  bytes_out: number;
}

export interface UsageSummary {
  /** False while the helper cannot read network activity. */
  collecting: boolean;
  apps: AppUsage[];
  other: ByteCounts;
}

export interface UsagePoint {
  start: number;
  bytes_in: number;
  bytes_out: number;
}

export interface SeriesRow {
  /** App or device id; null for the "Other" series. */
  id: number | null;
  name: string;
  /** Bytes in + out at each of `UsageSeries.starts`. */
  totals: number[];
}

export interface UsageSeries {
  bucket: RollupBucket;
  starts: number[];
  series: SeriesRow[];
}

export interface UsageTick {
  at: number;
  /** Whether the helper is collecting now; a tick with no bytes reports a change of this alone. */
  collecting: boolean;
  apps: AppUsage[];
  other: ByteCounts;
}

// Router (crates/lanhawk-core/src/router.rs).

export type AdapterKind = "openwrt" | "snmp" | "upnp_igd" | "passive";

export interface Capabilities {
  list_clients: boolean;
  client_traffic: boolean;
  wan_totals: boolean;
  read_config: boolean;
  write_config: boolean;
  reboot: boolean;
}

export type SnmpAuth = "sha1" | "sha256";

/** Sent once to the helper; it never sends a login back. */
export type RouterCredentials =
  | { type: "ssh_password"; data: { username: string; password: string; port: number } }
  | { type: "ssh_key"; data: { username: string; port: number } }
  | { type: "snmp_community"; data: { community: string } }
  | {
      type: "snmp_user";
      data: { username: string; auth: SnmpAuth; password: string; privacy: string | null };
    };

export interface DetectedAdapter {
  kind: AdapterKind;
  confidence: number;
  needs_credentials: boolean;
  detail: string | null;
}

export type RouterHint = "add_login" | "install_nlbwmon";

export interface WanRate {
  down_bps: number;
  up_bps: number;
}

export interface RouterStatus {
  gateway: string | null;
  checking: boolean;
  adapter: AdapterKind;
  capabilities: Capabilities;
  detected: DetectedAdapter[];
  /** The adapter the saved login belongs to. */
  login: AdapterKind | null;
  model: string | null;
  clients: number | null;
  wan: WanRate | null;
  hint: RouterHint | null;
  error: string | null;
  polled_at: number | null;
}

export interface DeviceUsage {
  device_id: number;
  bytes_in: number;
  bytes_out: number;
}

export interface DeviceUsageTick {
  /** When the router was read. */
  at: number;
  /** Start of the local hour the bytes belong to. */
  hour: number;
  devices: DeviceUsage[];
}

// Updates (crates/lanhawk-app/src/update.rs).

export type UpdateState =
  | { type: "off" }
  | { type: "idle" }
  | { type: "checking" }
  | { type: "up_to_date" }
  | { type: "available"; data: { version: string } }
  | { type: "downloading"; data: { version: string; fraction: number | null } }
  | { type: "installing"; data: { version: string } }
  | { type: "failed"; data: { reason: string } };

export interface UpdateStatus {
  /** This build's version. */
  current: string;
  state: UpdateState;
}
