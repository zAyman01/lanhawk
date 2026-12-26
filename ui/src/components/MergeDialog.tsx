import { useMemo, useState } from "react";
import { displayName, matches } from "../devices";
import type { Device } from "../types";
import { Button } from "./Button";
import { OnlineDot } from "./DeviceList";
import { Dialog } from "./Dialog";
import { field } from "./Page";

const SHOWN = 50;

/** Picks the device that `from` merges into. */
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
  const [query, setQuery] = useState("");
  const found = useMemo(
    () => devices.filter((d) => d.id !== from.id && matches(d, query)).slice(0, SHOWN),
    [query, devices, from.id],
  );
  return (
    <Dialog title={`Merge ${displayName(from)} into…`} onClose={onClose}>
      <p className="mt-1 text-sm text-muted">
        Use this when one device shows up twice, for example after its private address changed. History is
        combined, and this can't be undone.
      </p>
      <input
        type="search"
        autoFocus
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        placeholder="Name, maker or address"
        aria-label="Search devices"
        className={`mt-4 w-full ${field}`}
      />
      <ul className="mt-3 h-72 overflow-auto" aria-label="Devices">
        {found.map((d) => (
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
        {found.length === 0 && <li className="px-3 py-2 text-sm text-muted">No device matches.</li>}
      </ul>
      <div className="mt-4 flex justify-end">
        <Button onClick={onClose}>Cancel</Button>
      </div>
    </Dialog>
  );
}
