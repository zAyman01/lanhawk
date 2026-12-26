// Usage for one range: fetched on range change and on `lanhawk://resync`,
// then kept live by tick events.

import { useEffect, useState } from "react";
import { api, errorText, onLanEvent, onResync } from "./api";
import type {
  ByteCounts,
  DeviceUsage,
  InternetUsage,
  LanEvent,
  UsagePoint,
  UsageRange,
  UsageSeries,
  UsageSummary,
} from "./types";
import { addPoint, applyDeviceTick, applyTick, bucketStart, rangeBucket, rangeStart } from "./usageMath";

export interface Live<T> {
  data: T | null;
  /** The range `data` covers: the one before while a new one loads. */
  range: UsageRange;
  loading: boolean;
  error: string | null;
}

/** When the bytes of a tick were counted; null for other events. */
function tickTime(e: LanEvent): number | null {
  switch (e.type) {
    case "usage_tick":
    case "device_usage_tick":
      return e.data.at;
    // It names only its hour, and is sent as soon as it was counted.
    case "internet_tick":
      return Date.now();
    default:
      return null;
  }
}

/**
 * Fetches, then applies ticks newer than the fetch. `apply` returns null when
 * only a new fetch helps. `load` and `apply` are read when `id` or `range`
 * change.
 */
function useLiveUsage<T>(
  id: string,
  range: UsageRange,
  load: () => Promise<T>,
  apply: (data: T, e: LanEvent) => T | null,
): Live<T> {
  const [view, setView] = useState<Live<T>>({ data: null, range, loading: true, error: null });

  useEffect(() => {
    let alive = true;
    let seq = 0;
    let data: T | null = null;
    // Ticks older than the last fetch are already in the fetched totals.
    let fetchedAt = Infinity;
    let fetchedDay = 0;

    const refetch = async () => {
      const mine = ++seq;
      fetchedAt = Infinity;
      const started = Date.now();
      setView((v) => ({ ...v, loading: true }));
      try {
        const loaded = await load();
        if (!alive || mine !== seq) return;
        data = loaded;
        fetchedAt = started;
        fetchedDay = rangeStart("today", started);
        setView({ data, range, loading: false, error: null });
      } catch (e) {
        if (!alive || mine !== seq) return;
        setView((v) => ({ ...v, loading: false, error: errorText(e) }));
      }
    };

    const unEvent = onLanEvent((e) => {
      const at = tickTime(e);
      if (at === null || at < fetchedAt || data === null) return;
      // A new local day moves every range's window.
      const next = rangeStart("today", at) === fetchedDay ? apply(data, e) : null;
      if (next === null) {
        void refetch();
      } else if (next !== data) {
        data = next;
        setView({ data, range, loading: false, error: null });
      }
    });
    const unResync = onResync(() => void refetch());
    void refetch();
    return () => {
      alive = false;
      void unEvent.then((f) => f());
      void unResync.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, range]);

  return view;
}

export interface AppUsageData {
  summary: UsageSummary;
  series: UsageSeries;
}

/** Usage by app on this PC, live while mounted. */
export function useUsage(range: UsageRange): Live<AppUsageData> {
  return useLiveUsage<AppUsageData>(
    "apps",
    range,
    async () => {
      const [summary, series] = await Promise.all([api.usageSummary(range), api.usageSeries(range)]);
      return { summary, series };
    },
    (d, e) => (e.type === "usage_tick" ? applyTick(d.summary, d.series, e.data) : d),
  );
}

export interface DeviceUsageData {
  devices: DeviceUsage[];
  series: UsageSeries;
}

/** Usage by device as the router counts it, live while mounted. */
export function useDeviceUsage(range: UsageRange): Live<DeviceUsageData> {
  return useLiveUsage<DeviceUsageData>(
    "devices",
    range,
    async () => {
      const [devices, series] = await Promise.all([
        api.deviceUsageSummary(range),
        api.deviceUsageSeries(range),
      ]);
      return { devices, series };
    },
    (d, e) => (e.type === "device_usage_tick" ? applyDeviceTick(d.devices, d.series, e.data) : d),
  );
}

/** Internet use of the whole network, or of this PC when the router does not count. */
export function useInternetUsage(range: UsageRange): Live<InternetUsage> {
  return useLiveUsage<InternetUsage>(
    "internet",
    range,
    () => api.internetUsage(range),
    (d, e) => {
      if (e.type !== "internet_tick") return d;
      // The router began to count: its history replaces this PC's.
      if (e.data.source !== d.source) return e.data.source === "router" ? null : d;
      return { ...d, points: addPoint(d.points, bucketStart(rangeBucket(range), e.data.hour), e.data) };
    },
  );
}

/** Whose usage a row is. */
export type UsageKind = "app" | "device";

/** The part of a tick that belongs to one app or device, and its time. */
function partOf(kind: UsageKind, id: number, e: LanEvent): (ByteCounts & { at: number }) | null {
  if (kind === "app" && e.type === "usage_tick") {
    const app = e.data.apps.find((a) => a.app_id === id);
    return app ? { ...app, at: e.data.at } : null;
  }
  if (kind === "device" && e.type === "device_usage_tick") {
    const device = e.data.devices.find((d) => d.device_id === id);
    return device ? { ...device, at: e.data.hour } : null;
  }
  return null;
}

/** One app's or device's usage over time, live while mounted. */
export function useUsageOf(kind: UsageKind, id: number, range: UsageRange): Live<UsagePoint[]> {
  return useLiveUsage<UsagePoint[]>(
    `${kind}-${id}`,
    range,
    () => (kind === "app" ? api.usageApp(id, range) : api.deviceUsage(id, range)),
    (points, e) => {
      const part = partOf(kind, id, e);
      return part ? addPoint(points, bucketStart(rangeBucket(range), part.at), part) : points;
    },
  );
}
