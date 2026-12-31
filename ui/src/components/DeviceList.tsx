import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { motion, useReducedMotionConfig } from "framer-motion";
import { ArrowDown, ArrowUp, Pin } from "lucide-react";
import type { Device } from "../types";
import { displayName, isNew } from "../devices";
import { ago, ipKey, typeLabel } from "../format";
import { duration, ease } from "../motion";
import { cardSurface } from "./Page";
import { Tooltip } from "./Tooltip";

type SortKey = "name" | "ip" | "vendor" | "type" | "last_seen";

/** Shown only where the list is wide enough; the details have them, too. */
const medium = "hidden @lg:table-cell";
const wide = "hidden @3xl:table-cell";

const columns: { key: SortKey; label: string; className?: string }[] = [
  { key: "name", label: "Name", className: "w-3/5 @3xl:w-2/5" },
  { key: "ip", label: "IP" },
  { key: "vendor", label: "Maker", className: wide },
  { key: "type", label: "Type", className: medium },
  { key: "last_seen", label: "Last seen", className: medium },
];

function sortValue(d: Device, key: SortKey): string | number {
  switch (key) {
    case "name":
      return displayName(d).toLowerCase();
    case "ip":
      return ipKey(d.ip);
    case "vendor":
      return (d.vendor ?? "~").toLowerCase();
    case "type":
      return typeLabel[d.device_type];
    case "last_seen":
      // Online devices count as seen now.
      return d.online ? Number.MAX_SAFE_INTEGER : d.last_seen;
  }
}

const STAGGER = 0.03;

export function DeviceList({
  devices,
  selectedId,
  onOpen,
}: {
  devices: Device[];
  selectedId: number | null;
  onOpen: (id: number) => void;
}) {
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({
    key: "last_seen",
    desc: true,
  });
  const [focusIdx, setFocusIdx] = useState(0);
  const rows = useRef<(HTMLTableRowElement | null)[]>([]);
  const reduce = useReducedMotionConfig();
  const now = Date.now();

  const sorted = useMemo(() => {
    const dir = sort.desc ? -1 : 1;
    return [...devices].sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      const x = sortValue(a, sort.key);
      const y = sortValue(b, sort.key);
      if (x < y) return -dir;
      if (x > y) return dir;
      return a.id - b.id;
    });
  }, [devices, sort]);

  // Filtering can leave fewer rows than the one that had the focus.
  const reachable = Math.min(focusIdx, sorted.length - 1);

  const focusRow = (i: number) => {
    const next = Math.max(0, Math.min(sorted.length - 1, i));
    setFocusIdx(next);
    rows.current[next]?.focus();
  };

  const onKey = (e: KeyboardEvent, i: number, id: number) => {
    if (e.key === "ArrowDown") focusRow(i + 1);
    else if (e.key === "ArrowUp") focusRow(i - 1);
    else if (e.key === "Home") focusRow(0);
    else if (e.key === "End") focusRow(sorted.length - 1);
    else if (e.key === "Enter" || e.key === " ") onOpen(id);
    else return;
    e.preventDefault();
  };

  if (devices.length === 0) {
    return (
      <div className={`grid place-items-center p-16 text-muted ${cardSurface}`}>
        Looking for devices… the first scan takes up to a minute.
      </div>
    );
  }

  return (
    <div className={`@container overflow-hidden ${cardSurface}`}>
      <table className="w-full border-collapse text-sm">
        <thead className="text-left text-muted">
          <tr className="border-b border-line">
            {columns.map((c) => {
              const active = sort.key === c.key;
              return (
                <th
                  key={c.key}
                  scope="col"
                  aria-sort={active ? (sort.desc ? "descending" : "ascending") : "none"}
                  className={`px-4 py-2 font-medium whitespace-nowrap ${c.className ?? ""}`}
                >
                  <button
                    type="button"
                    className="-my-1 flex min-w-6 items-center gap-1 py-1 hover:text-fg"
                    onClick={() =>
                      setSort((s) => ({ key: c.key, desc: s.key === c.key ? !s.desc : false }))
                    }
                  >
                    {c.label}
                    {active &&
                      (sort.desc ? (
                        <ArrowDown className="size-3" aria-hidden />
                      ) : (
                        <ArrowUp className="size-3" aria-hidden />
                      ))}
                  </button>
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {sorted.map((d, i) => (
            <motion.tr
              key={d.id}
              ref={(el: HTMLTableRowElement | null) => {
                rows.current[i] = el;
              }}
              initial={{ opacity: 0, y: 4 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{
                duration: duration.base,
                ease,
                delay: reduce ? 0 : Math.min(i, 20) * STAGGER,
              }}
              tabIndex={i === reachable ? 0 : -1}
              aria-selected={d.id === selectedId}
              onFocus={() => setFocusIdx(i)}
              onClick={() => onOpen(d.id)}
              onKeyDown={(e) => onKey(e, i, d.id)}
              className={`relative cursor-pointer border-b border-line last:border-0 hover:bg-surface-2 ${
                d.id === selectedId ? "bg-surface-2" : ""
              }`}
            >
              {/* No width of its own, so a long name is cut instead of widening the table. */}
              <td className="max-w-0 px-4 py-2.5">
                {/* Shared element with the detail panel: an invisible
                    backdrop the panel grows out of. It unmounts while the
                    panel is open so the row itself stays visible. */}
                {d.id !== selectedId && (
                  <motion.div
                    layoutId={`device-${d.id}`}
                    className="pointer-events-none absolute inset-0"
                    aria-hidden
                  />
                )}
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="flex max-w-full items-center gap-2">
                    <OnlineDot online={d.online} />
                    <Tooltip content={displayName(d)} overflowOnly>
                      <span className="truncate font-medium text-fg">{displayName(d)}</span>
                    </Tooltip>
                    {d.pinned && <Pin className="size-3 shrink-0 text-muted" role="img" aria-label="Pinned" />}
                  </span>
                  {d.private_mac && <Badge tone="muted">Private MAC</Badge>}
                  {isNew(d, now) && <Badge tone="accent">New</Badge>}
                  {!d.trusted && <Badge tone="warn">Untrusted</Badge>}
                </span>
              </td>
              <td className="px-4 py-2.5 tabular-nums">{d.ip ?? "—"}</td>
              <td className={`px-4 py-2.5 text-muted ${wide}`}>{d.vendor ?? "—"}</td>
              <td className={`px-4 py-2.5 text-muted ${medium}`}>{typeLabel[d.device_type]}</td>
              <td className={`px-4 py-2.5 whitespace-nowrap text-muted ${medium}`}>
                {d.online ? "Online" : ago(d.last_seen, now)}
              </td>
            </motion.tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function OnlineDot({ online }: { online: boolean }) {
  return (
    <span
      className={`size-2 shrink-0 rounded-full ${online ? "bg-good" : "bg-muted"}`}
      role="img"
      aria-label={online ? "Online" : "Offline"}
    />
  );
}

const tones = {
  muted: "border-line text-muted",
  accent: "border-accent/40 text-accent",
  warn: "border-warn/40 text-warn",
} as const;

export function Badge({ tone, children }: { tone: keyof typeof tones; children: string }) {
  return (
    <span className={`rounded-full border px-1.5 py-px text-[11px] leading-4 whitespace-nowrap ${tones[tone]}`}>
      {children}
    </span>
  );
}
