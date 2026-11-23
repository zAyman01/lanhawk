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
  | { type: "alert"; data: Alert };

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
