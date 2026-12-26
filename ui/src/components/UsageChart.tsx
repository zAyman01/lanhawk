import { useMemo } from "react";
import { assignColors } from "../chartData";
import { bytes } from "../format";
import type { UsageSeries } from "../types";
import type { UsageKind } from "../usage";
import { StackedBars } from "./StackedBars";

function summaryText(s: UsageSeries): string {
  const sums = s.series.map((x) => ({ name: x.name, sum: x.totals.reduce((a, b) => a + b, 0) }));
  const all = sums.reduce((a, x) => a + x.sum, 0);
  if (all === 0) return "No network activity in this range.";
  const top = [...sums].sort((a, b) => b.sum - a.sum)[0]!;
  return `${bytes(all)} in total. Most: ${top.name}, ${bytes(top.sum)}.`;
}

/** The last colours, so an app looks the same in every range. */
const lastColors: Record<UsageKind, ReadonlyMap<number, number>> = { app: new Map(), device: new Map() };

/** Bars of the top apps or devices plus "Other". */
export function UsageChart({ kind, series, stale }: { kind: UsageKind; series: UsageSeries; stale: boolean }) {
  const stacks = useMemo(() => {
    const ids = series.series.flatMap((x) => (x.id === null ? [] : [x.id]));
    const colors = assignColors(ids, lastColors[kind]);
    lastColors[kind] = colors;
    return series.series.map((x) => ({
      label: x.name,
      color: x.id === null ? null : (colors.get(x.id) ?? null),
      values: x.totals,
    }));
  }, [kind, series]);
  return (
    <StackedBars
      starts={series.starts}
      bucket={series.bucket}
      stacks={stacks}
      height={240}
      summary={summaryText(series)}
      stale={stale}
    />
  );
}
