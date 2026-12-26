import { useMemo } from "react";
import { align, PAUSE_MS } from "../chartData";
import { MINUTE, ms, pct } from "../format";
import { pingTargetsOf, seriesKey, targetLabel, useSeries, type Series } from "../metrics";
import type { Sample } from "../types";
import { LineChart } from "./LineChart";

const WINDOW_MS = 5 * MINUTE;

function latestOf(list: readonly Sample[] | undefined): Sample | null {
  return list?.length ? list[list.length - 1]! : null;
}

/** Screen-reader text: "Gateway 3 ms, 1.1.1.1 12 ms, 8.8.8.8 14 ms. Loss 0%." */
function latencySummary(series: Series, targets: string[]): string {
  const latest = targets.map((t) => [t, latestOf(series.get(seriesKey("ping", t)))] as const);
  const parts = latest.filter(([, s]) => s).map(([t, s]) => `${targetLabel(t)} ${ms(s!.ms)}`);
  if (parts.length === 0) return "No latency samples yet.";
  const loss = Math.max(...latest.map(([, s]) => s?.loss ?? 0));
  return `${parts.join(", ")}. Loss ${pct(loss)}.`;
}

/** Live ping latency per target over the last 5 minutes. */
export function LatencyChart() {
  const series = useSeries();
  const targets = pingTargetsOf(series);
  const data = useMemo(() => {
    const from = Date.now() - WINDOW_MS;
    const points = pingTargetsOf(series).map((t) =>
      (series.get(seriesKey("ping", t)) ?? []).filter((s) => s.ts >= from).map((s) => ({ x: s.ts, y: s.ms })),
    );
    return align(points, PAUSE_MS);
  }, [series]);
  return (
    <LineChart
      lines={targets.map((t, i) => ({ label: targetLabel(t), color: i }))}
      data={data}
      format={ms}
      floor={10}
      window={WINDOW_MS}
      summary={latencySummary(series, targets)}
    />
  );
}
