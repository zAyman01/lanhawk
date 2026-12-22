import { motion } from "framer-motion";
import { X } from "lucide-react";
import { api } from "../api";
import { bytes } from "../format";
import { rangeBucket } from "../usageMath";
import type { LanEvent, UsageRange } from "../types";
import type { UsageRow } from "./UsageTable";
import { UsageHistory, type PointTick } from "./UsageHistory";

/** Whose usage a row is: decides the query and the live events. */
export type UsageKind = "app" | "device";

const sources = {
  app: (id: number) => ({
    load: (range: UsageRange) => api.usageApp(id, range),
    tick: (e: LanEvent): PointTick | null => {
      if (e.type !== "usage_tick") return null;
      const a = e.data.apps.find((x) => x.app_id === id);
      return a ? { at: e.data.at, bytes_in: a.bytes_in, bytes_out: a.bytes_out } : null;
    },
  }),
  device: (id: number) => ({
    load: (range: UsageRange) => api.deviceUsage(id, range),
    tick: (e: LanEvent): PointTick | null => {
      if (e.type !== "device_usage_tick") return null;
      const d = e.data.devices.find((x) => x.device_id === id);
      return d ? { at: e.data.hour, bytes_in: d.bytes_in, bytes_out: d.bytes_out } : null;
    },
  }),
};

/** The history chart of one app or device. */
export function HistoryOf({
  kind,
  id,
  name,
  range,
  height,
}: {
  kind: UsageKind;
  id: number;
  name: string;
  range: UsageRange;
  height?: number;
}) {
  const s = sources[kind](id);
  return (
    <UsageHistory
      id={`${kind}-${id}`}
      name={name}
      range={range}
      load={() => s.load(range)}
      tick={s.tick}
      height={height}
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
      className="w-[420px] shrink-0 rounded-card border border-line bg-surface p-5"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          {row.icon}
          <div className="min-w-0">
            <h2 className="truncate font-medium">{row.name}</h2>
            {row.hint && (
              <p className="truncate text-xs text-muted" title={row.hint}>
                {row.hint}
              </p>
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
