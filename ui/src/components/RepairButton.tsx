import { useState } from "react";
import { api, errorText } from "../api";

/** Repairs the background service. `onError` gets null once that worked. */
export function RepairButton({ onError }: { onError: (text: string | null) => void }) {
  const [busy, setBusy] = useState(false);

  const repair = async () => {
    setBusy(true);
    onError(null);
    try {
      await api.repairHelper();
      onError(null);
    } catch (e) {
      onError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <button
      type="button"
      disabled={busy}
      onClick={() => void repair()}
      className="rounded-lg border border-warn/50 px-3 py-1 text-sm font-medium text-warn hover:bg-warn/10 disabled:opacity-50"
    >
      {busy ? "Repairing…" : "Repair"}
    </button>
  );
}
