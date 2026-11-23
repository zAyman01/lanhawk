import { useState } from "react";
import { errorText } from "../api";
import { saveSettings, useSettings } from "../settings";

const OPTIONS: readonly [number | null, string][] = [
  [null, "Off"],
  [1, "Every hour"],
  [3, "Every 3 hours"],
  [6, "Every 6 hours"],
  [12, "Every 12 hours"],
  [24, "Every day"],
];

/** Automatic speed test interval, saved to the helper. */
export function ScheduleSelect({ disabled }: { disabled: boolean }) {
  const settings = useSettings();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const change = async (raw: string) => {
    if (!settings) return;
    setBusy(true);
    try {
      await saveSettings({ ...settings, speedtest_every_hours: raw === "off" ? null : Number(raw) });
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <label htmlFor="speed-schedule" className="text-sm text-muted">
        Automatic tests
      </label>
      <select
        id="speed-schedule"
        value={settings?.speedtest_every_hours?.toString() ?? "off"}
        disabled={disabled || !settings || busy}
        onChange={(e) => void change(e.target.value)}
        className="ml-3 rounded-lg border border-line bg-surface-2 px-2 py-1 text-sm disabled:opacity-60"
      >
        {OPTIONS.map(([v, label]) => (
          <option key={label} value={v?.toString() ?? "off"}>
            {label}
          </option>
        ))}
      </select>
      {error && <p className="mt-1 text-sm text-bad">{error}</p>}
    </div>
  );
}
