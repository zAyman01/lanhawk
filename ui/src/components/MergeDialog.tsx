import { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import type { Device } from "../types";
import { displayName } from "../store";
import { OnlineDot } from "./DeviceList";

/** Picks the device that `from` merges into. Search by name or MAC. */
export function MergeDialog({
  from,
  devices,
  onPick,
  onClose,
}: {
  from: Device;
  devices: Device[];
  onPick: (into: Device) => void;
  onClose: () => void;
}) {
  const [q, setQ] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  const matches = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return devices
      .filter((d) => d.id !== from.id)
      .filter(
        (d) =>
          !needle ||
          displayName(d).toLowerCase().includes(needle) ||
          d.mac.includes(needle) ||
          (d.hostname ?? "").toLowerCase().includes(needle),
      )
      .slice(0, 50);
  }, [q, devices, from.id]);

  return (
    <div
      className="fixed inset-0 z-50 grid place-items-center bg-black/50"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <motion.div
        role="dialog"
        aria-modal="true"
        aria-labelledby="merge-title"
        initial={{ opacity: 0, scale: 0.97 }}
        animate={{ opacity: 1, scale: 1 }}
        className="w-[28rem] rounded-card border border-line bg-surface p-5 shadow-2xl"
      >
        <h2 id="merge-title" className="text-lg font-semibold">
          Merge {displayName(from)} into…
        </h2>
        <p className="mt-1 text-sm text-muted">
          Use this when one device shows up twice, for example after its private address changed.
          History is combined.
        </p>
        <input
          ref={input}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Search by name or MAC"
          aria-label="Search devices"
          className="mt-4 w-full rounded-lg border border-line bg-surface-2 px-3 py-2 text-sm outline-none focus:border-accent"
        />
        <ul className="mt-3 max-h-72 overflow-auto" aria-label="Devices">
          {matches.map((d) => (
            <li key={d.id}>
              <button
                type="button"
                onClick={() => onPick(d)}
                className="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm hover:bg-surface-2"
              >
                <OnlineDot online={d.online} />
                <span className="flex-1 truncate">{displayName(d)}</span>
                <span className="font-mono text-xs text-muted">{d.mac}</span>
              </button>
            </li>
          ))}
          {matches.length === 0 && <li className="px-3 py-2 text-sm text-muted">No matches.</li>}
        </ul>
        <div className="mt-4 flex justify-end">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg px-3 py-1.5 text-sm text-muted hover:text-fg"
          >
            Cancel
          </button>
        </div>
      </motion.div>
    </div>
  );
}
