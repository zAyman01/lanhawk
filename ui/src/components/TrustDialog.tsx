import { useState } from "react";
import { api, errorText } from "../api";
import { displayName } from "../devices";
import { upsertDevice } from "../store";
import type { Device } from "../types";
import { Button } from "./Button";
import { OnlineDot } from "./DeviceList";
import { Dialog } from "./Dialog";
import { Tooltip } from "./Tooltip";

interface Props {
  devices: readonly Device[];
  onDone: () => void;
  onClose: () => void;
}

/** Trusts several devices at once, after showing which. */
export function TrustDialog({ devices, onDone, onClose }: Props) {
  // One that joins while this is open is not among those the user agrees to.
  const [list] = useState(devices);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const what = list.length === 1 ? "this device" : `these ${list.length} devices`;

  const trust = async () => {
    setBusy(true);
    try {
      for (const d of list) upsertDevice(await api.setTrusted(d.id, true));
      onDone();
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };

  return (
    <Dialog title={`Trust ${what}?`} onClose={onClose}>
      <p className="mt-1 text-sm text-muted">
        Trust only what you recognize: Lanhawk does not alert you about trusted devices.
      </p>
      {/* The browser lets the keyboard scroll it. */}
      <ul className="mt-4 max-h-72 overflow-auto rounded-lg border border-line text-sm" aria-label="Devices to trust">
        {list.map((d) => (
          <li key={d.id} className="flex items-center gap-3 border-b border-line px-3 py-2 last:border-0">
            <OnlineDot online={d.online} />
            <Tooltip content={displayName(d)} overflowOnly>
              <span className="flex-1 truncate">{displayName(d)}</span>
            </Tooltip>
            <span className="text-muted tabular-nums">{d.ip}</span>
          </li>
        ))}
      </ul>
      {error && (
        <p role="alert" className="mt-3 text-sm text-bad">
          {error}
        </p>
      )}
      <div className="mt-5 flex justify-end gap-2">
        <Button autoFocus onClick={onClose}>
          Cancel
        </Button>
        <Button look="primary" onClick={() => void trust()} disabled={busy}>
          Trust {what}
        </Button>
      </div>
    </Dialog>
  );
}
