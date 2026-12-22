// Usage for one range: fetched on range change and on `lanhawk://resync`,
// then kept live by tick events.

import { useEffect, useState } from "react";
import { api, errorText, onLanEvent, onResync } from "./api";
import type { DeviceUsage, LanEvent, UsageRange, UsageSeries, UsageSummary } from "./types";
import { applyDeviceTick, applyTick, rangeStart } from "./usageMath";

export interface Live<T> {
  data: T | null;
  loading: boolean;
  error: string | null;
}

/**
 * Fetches, then applies ticks newer than the fetch. `load` and `apply` are
 * read when `key` changes.
 */
export function useLiveUsage<T>(
  key: string,
  load: () => Promise<T>,
  apply: (data: T, e: LanEvent) => T,
): Live<T> {
  const [view, setView] = useState<Live<T>>({ data: null, loading: true, error: null });

  useEffect(() => {
    let alive = true;
    let seq = 0;
    // Ticks older than the last fetch are already in the fetched totals.
    let fetchedAt = Infinity;
    let fetchedDay = 0;

    const refetch = async () => {
      const mine = ++seq;
      fetchedAt = Infinity;
      const started = Date.now();
      setView((v) => ({ ...v, loading: true }));
      try {
        const data = await load();
        if (!alive || mine !== seq) return;
        fetchedAt = started;
        fetchedDay = rangeStart("today", started);
        setView({ data, loading: false, error: null });
      } catch (e) {
        if (!alive || mine !== seq) return;
        setView((v) => ({ ...v, loading: false, error: errorText(e) }));
      }
    };

    const unEvent = onLanEvent((e) => {
      if (e.type !== "usage_tick" && e.type !== "device_usage_tick") return;
      if (e.data.at < fetchedAt) return;
      // A new local day moves every range's window: refetch.
      if (rangeStart("today", e.data.at) !== fetchedDay) {
        void refetch();
        return;
      }
      setView((v) => {
        if (v.data === null) return v;
        const data = apply(v.data, e);
        return data === v.data ? v : { ...v, data };
      });
    });
    const unResync = onResync(() => void refetch());
    void refetch();
    return () => {
      alive = false;
      void unEvent.then((f) => f());
      void unResync.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  return view;
}

export interface AppUsageData {
  summary: UsageSummary;
  series: UsageSeries;
}

/** Usage by app on this PC, live while mounted. */
export function useUsage(range: UsageRange): Live<AppUsageData> {
  return useLiveUsage<AppUsageData>(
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
