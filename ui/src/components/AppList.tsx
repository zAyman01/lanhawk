import { useMemo, useState } from "react";
import { motion } from "framer-motion";
import { ArrowDown, ArrowUp } from "lucide-react";
import { bytes } from "../format";
import type { AppUsage, ByteCounts } from "../types";
import { AppIcon } from "./AppIcon";

type SortKey = "name" | "in" | "out" | "total";

const total = (a: { bytes_in: number; bytes_out: number }) => a.bytes_in + a.bytes_out;

const COLUMNS: readonly { key: SortKey; label: string; numeric: boolean }[] = [
  { key: "name", label: "App", numeric: false },
  { key: "in", label: "Down", numeric: true },
  { key: "out", label: "Up", numeric: true },
  { key: "total", label: "Total", numeric: true },
];

function value(a: AppUsage, key: SortKey): number | string {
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
  apps: AppUsage[];
  other: ByteCounts;
  selectedId: number | null;
  onOpen: (id: number) => void;
}

/** Sortable app table; a row opens the app's detail. */
export function AppList({ apps, other, selectedId, onOpen }: Props) {
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: "total", desc: true });
  const grand = apps.reduce((a, x) => a + total(x), 0) + total(other);

  const rows = useMemo(() => {
    const dir = sort.desc ? -1 : 1;
    return [...apps].sort((a, b) => {
      const x = value(a, sort.key);
      const y = value(b, sort.key);
      return (x < y ? -1 : x > y ? 1 : 0) * dir || a.name.localeCompare(b.name);
    });
  }, [apps, sort]);

  const toggle = (key: SortKey) =>
    setSort((s) => (s.key === key ? { key, desc: !s.desc } : { key, desc: key !== "name" }));

  return (
    <div className="overflow-hidden rounded-card border border-line bg-surface">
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
                  className="inline-flex items-center gap-1 hover:text-fg"
                >
                  {c.label}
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
                key={a.app_id}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ delay: Math.min(i, 12) * 0.02 }}
                tabIndex={0}
                aria-selected={selectedId === a.app_id}
                onClick={() => onOpen(a.app_id)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    onOpen(a.app_id);
                  }
                }}
                className={`cursor-pointer border-b border-line last:border-0 outline-none hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:ring-2 focus-visible:ring-accent ${selectedId === a.app_id ? "bg-surface-2" : ""}`}
              >
                <td className="px-4 py-2">
                  <motion.div layoutId={`app-${a.app_id}`} className="flex min-w-0 items-center gap-3">
                    <AppIcon path={a.path} />
                    <span className="truncate" title={a.path ?? undefined}>
                      {a.name}
                    </span>
                  </motion.div>
                </td>
                <td className="px-4 py-2 text-right tabular-nums">{bytes(a.bytes_in)}</td>
                <td className="px-4 py-2 text-right tabular-nums">{bytes(a.bytes_out)}</td>
                <td className="px-4 py-2 text-right font-medium tabular-nums">{bytes(total(a))}</td>
                <td className="px-4 py-2">
                  <div className="h-1.5 rounded-full bg-surface-2" aria-label={`${Math.round(share * 100)}% of total`}>
                    <div className="h-full rounded-full bg-accent" style={{ width: `${share * 100}%` }} />
                  </div>
                </td>
              </motion.tr>
            );
          })}
          {total(other) > 0 && (
            <tr className="text-muted">
              <td className="px-4 py-2">Other apps</td>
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
