import { useEffect, useState } from "react";
import { errorText } from "../api";
import { saveSettings, useSettings } from "../settings";
import { useHelperState } from "../store";

const MAX = 100;
const NEEDS_SERVICE = "Needs the background service. Repair it to save changes.";

/** The extra host to ping, saved to the helper on Enter or blur. */
export function ProbeHostInput() {
  const settings = useSettings();
  const helper = useHelperState();
  const saved = settings?.probe_host ?? "";
  const [text, setText] = useState(saved);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const offline = helper.type === "fallback";

  useEffect(() => setText(saved), [saved]);

  const save = async () => {
    const host = text.trim();
    if (!settings || host === saved) return;
    setBusy(true);
    try {
      await saveSettings({ ...settings, probe_host: host || null });
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="rounded-card border border-line bg-surface p-5">
      <label htmlFor="probe-host" className="font-medium">
        Extra host to ping
      </label>
      <p className="mt-0.5 text-sm text-muted">A game server, VPN endpoint or website you care about.</p>
      <input
        id="probe-host"
        type="text"
        inputMode="url"
        spellCheck={false}
        maxLength={MAX}
        placeholder="example.com or 203.0.113.7"
        value={text}
        disabled={helper.type !== "connected" || !settings || busy}
        aria-invalid={error ? true : undefined}
        aria-describedby={error || offline ? "probe-host-note" : undefined}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => void save()}
        onKeyDown={(e) => {
          if (e.key === "Enter") void save();
          if (e.key === "Escape") setText(saved);
        }}
        className="mt-3 w-full max-w-md rounded-lg border border-line bg-surface-2 px-3 py-2 text-sm select-text placeholder:text-muted disabled:opacity-60"
      />
      {(error || offline) && (
        <p id="probe-host-note" className={`mt-2 text-sm ${error ? "text-bad" : "text-muted"}`}>
          {error ?? NEEDS_SERVICE}
        </p>
      )}
    </div>
  );
}
