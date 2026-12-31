import { useMemo } from "react";
import { motion } from "framer-motion";
import { X } from "lucide-react";
import { bytes } from "../format";
import type { UsageRange } from "../types";
import { useUsageOf, type UsageKind } from "../usage";
import { fillPoints, rangeBucket, rangeStart } from "../usageMath";
import { cardSurface } from "./Page";
import { Tooltip } from "./Tooltip";
import { TrafficBars } from "./TrafficBars";
import type { UsageRow } from "./UsageTable";

/** Traffic of one app or device over time. */
export function HistoryOf({
  kind,
  id,
  name,
  range,
  height = 180,
}: {
  kind: UsageKind;
  id: number;
  name: string;
  range: UsageRange;
  height?: number;
}) {
  const live = useUsageOf(kind, id, range);
  const points = useMemo(
    () => live.data && fillPoints(live.data, rangeBucket(live.range), rangeStart(live.range), Date.now()),
    [live.data, live.range],
  );
  if (live.error) return <p className="text-sm text-bad">{live.error}</p>;
  if (!points) return <div className="animate-pulse rounded bg-surface-2" style={{ height }} />;
  return (
    <TrafficBars
      name={name}
      points={points}
      bucket={rangeBucket(live.range)}
      height={height}
      stale={live.loading}
    />
  );
}

interface Props {
  kind: UsageKind;
  row: UsageRow;
  range: UsageRange;
  onClose: () => void;
}

/** Totals and history of one app or device. */
export function UsageDetail({ kind, row, range, onClose }: Props) {
  return (
    <motion.aside
      layoutId={`${kind}-${row.id}`}
      aria-label={`${row.name} usage`}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
      className={`w-[420px] shrink-0 p-5 ${cardSurface}`}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          {row.icon}
          <div className="min-w-0">
            <h2 className="truncate font-medium">{row.name}</h2>
            {row.hint && (
              <Tooltip content={row.hint} overflowOnly>
                <p className="truncate text-xs text-muted">{row.hint}</p>
              </Tooltip>
            )}
          </div>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="rounded-md p-1 text-muted hover:bg-surface-2 hover:text-fg"
        >
          <X size={16} aria-hidden />
        </button>
      </div>
      <dl className="mt-4 grid grid-cols-3 gap-2 text-sm">
        {(
          [
            ["Down", row.bytes_in],
            ["Up", row.bytes_out],
            ["Total", row.bytes_in + row.bytes_out],
          ] as const
        ).map(([k, v]) => (
          <div key={k} className="rounded-lg bg-surface-2 p-2">
            <dt className="text-muted">{k}</dt>
            <dd className="font-medium tabular-nums">{bytes(v)}</dd>
          </div>
        ))}
      </dl>
      <h3 className="mt-5 mb-2 text-sm text-muted">By {rangeBucket(range)}</h3>
      <HistoryOf kind={kind} id={row.id} name={row.name} range={range} />
    </motion.aside>
  );
}
