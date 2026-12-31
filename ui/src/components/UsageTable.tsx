import { useMemo, useState } from "react";
import { motion } from "framer-motion";
import { ArrowDown, ArrowUp } from "lucide-react";
import { bytes } from "../format";
import type { ByteCounts } from "../types";
import { total } from "../usageMath";
import { cardSurface } from "./Page";
import { Tooltip } from "./Tooltip";

/** One app or device. */
export interface UsageRow {
  id: number;
  name: string;
  icon: React.ReactNode;
  /** Shown on hover, e.g. the app's path. */
  hint?: string;
  bytes_in: number;
  bytes_out: number;
}

type SortKey = "name" | "in" | "out" | "total";

const COLUMNS: readonly { key: SortKey; label: string; numeric: boolean }[] = [
  { key: "name", label: "", numeric: false },
  { key: "in", label: "Down", numeric: true },
  { key: "out", label: "Up", numeric: true },
  { key: "total", label: "Total", numeric: true },
];

function value(a: UsageRow, key: SortKey): number | string {
  switch (key) {
    case "name":
      return a.name.toLowerCase();
    case "in":
      return a.bytes_in;
    case "out":
      return a.bytes_out;
    case "total":
      return total(a);
  }
}

interface Props {
  rows: UsageRow[];
  /** Heading of the name column. */
  nameLabel: string;
  /** What the table left out; no row when zero. */
  other?: ByteCounts;
  otherLabel?: string;
  /** Prefix of the shared-element ids. */
  layoutPrefix: string;
  selectedId: number | null;
  onOpen: (id: number) => void;
}

/** Sortable usage table; a row opens its detail. */
export function UsageTable({
  rows: all,
  nameLabel,
  other = { bytes_in: 0, bytes_out: 0 },
  otherLabel = "Other",
  layoutPrefix,
  selectedId,
  onOpen,
}: Props) {
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: "total", desc: true });
  const grand = all.reduce((a, x) => a + total(x), 0) + total(other);

  const rows = useMemo(() => {
    const dir = sort.desc ? -1 : 1;
    return [...all].sort((a, b) => {
      const x = value(a, sort.key);
      const y = value(b, sort.key);
      return (x < y ? -1 : x > y ? 1 : 0) * dir || a.name.localeCompare(b.name);
    });
  }, [all, sort]);

  const toggle = (key: SortKey) =>
    setSort((s) => (s.key === key ? { key, desc: !s.desc } : { key, desc: key !== "name" }));

  return (
    <div className={`overflow-hidden ${cardSurface}`}>
      <table className="w-full text-sm">
        <thead className="text-left text-muted">
          <tr className="border-b border-line">
            {COLUMNS.map((c) => (
              <th
                key={c.key}
                scope="col"
                aria-sort={sort.key === c.key ? (sort.desc ? "descending" : "ascending") : "none"}
                className={`px-4 py-2 font-medium ${c.numeric ? "text-right" : ""}`}
              >
                <button
                  type="button"
                  onClick={() => toggle(c.key)}
                  className="-my-1 inline-flex min-w-6 items-center gap-1 py-1 hover:text-fg"
                >
                  {c.label || nameLabel}
                  {sort.key === c.key &&
                    (sort.desc ? <ArrowDown size={12} aria-hidden /> : <ArrowUp size={12} aria-hidden />)}
                </button>
              </th>
            ))}
            <th scope="col" className="w-32 px-4 py-2 font-medium">
              <span className="sr-only">Share</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((a, i) => {
            const share = grand > 0 ? total(a) / grand : 0;
            return (
              <motion.tr
                key={a.id}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ delay: Math.min(i, 12) * 0.02 }}
                tabIndex={0}
                aria-selected={selectedId === a.id}
                onClick={() => onOpen(a.id)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    onOpen(a.id);
                  }
                }}
                className={`relative cursor-pointer border-b border-line last:border-0 outline-none hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:ring-2 focus-visible:ring-accent ${selectedId === a.id ? "bg-surface-2" : ""}`}
              >
                <td className="px-4 py-2">
                  {/* Shared element with the detail panel, as in DeviceList. */}
                  {selectedId !== a.id && (
                    <motion.div
                      layoutId={`${layoutPrefix}-${a.id}`}
                      className="pointer-events-none absolute inset-0"
                      aria-hidden
                    />
                  )}
                  <div className="flex min-w-0 items-center gap-3">
                    {a.icon}
                    <Tooltip content={a.hint} overflowOnly>
                      <span className="truncate">{a.name}</span>
                    </Tooltip>
                  </div>
                </td>
                <td className="px-4 py-2 text-right tabular-nums">{bytes(a.bytes_in)}</td>
                <td className="px-4 py-2 text-right tabular-nums">{bytes(a.bytes_out)}</td>
                <td className="px-4 py-2 text-right font-medium tabular-nums">{bytes(total(a))}</td>
                <td className="px-4 py-2">
                  <div
                    role="img"
                    aria-label={`${Math.round(share * 100)}% of total`}
                    className="h-1.5 rounded-full bg-surface-2"
                  >
                    <div className="h-full rounded-full bg-accent" style={{ width: `${share * 100}%` }} />
                  </div>
                </td>
              </motion.tr>
            );
          })}
          {total(other) > 0 && (
            <tr className="text-muted">
              <td className="px-4 py-2">{otherLabel}</td>
              <td className="px-4 py-2 text-right tabular-nums">{bytes(other.bytes_in)}</td>
              <td className="px-4 py-2 text-right tabular-nums">{bytes(other.bytes_out)}</td>
              <td className="px-4 py-2 text-right tabular-nums">{bytes(total(other))}</td>
              <td />
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}
