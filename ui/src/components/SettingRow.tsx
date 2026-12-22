import { useId, useState } from "react";
import { errorText } from "../api";
import { saveSettings, useSettings } from "../settings";
import { useHelperState } from "../store";
import type { Settings } from "../types";

/** A label, an explanation, and one control. */
export function SettingRow({
  id,
  label,
  hint,
  error,
  children,
}: {
  id?: string;
  label: string;
  hint?: React.ReactNode;
  error?: string | null;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-6 py-3">
      <div className="min-w-0">
        {id ? (
          <label htmlFor={id} className="font-medium">
            {label}
          </label>
        ) : (
          <p className="font-medium">{label}</p>
        )}
        {hint && <p className="mt-0.5 text-sm text-muted">{hint}</p>}
        {error && (
          <p role="alert" className="mt-0.5 text-sm text-bad">
            {error}
          </p>
        )}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

export function Switch({
  id,
  on,
  disabled,
  onChange,
}: {
  id: string;
  on: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={on}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={`relative h-6 w-11 rounded-full transition-colors disabled:opacity-60 ${
        on ? "bg-accent" : "bg-line"
      }`}
    >
      <span
        aria-hidden
        className={`absolute top-1 left-1 size-4 rounded-full bg-white transition-transform ${
          on ? "translate-x-5" : ""
        }`}
      />
    </button>
  );
}

/** Reads the helper's settings and saves one change at a time. */
function useSetting() {
  const settings = useSettings();
  const helper = useHelperState();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async (change: Partial<Settings>) => {
    if (!settings) return;
    setBusy(true);
    try {
      await saveSettings({ ...settings, ...change });
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return { settings, save, error, disabled: !settings || busy || helper.type !== "connected" };
}

type KeysOf<V> = { [K in keyof Settings]: Settings[K] extends V ? K : never }[keyof Settings];

export function SettingSwitch({
  name,
  label,
  hint,
}: {
  name: KeysOf<boolean>;
  label: string;
  hint?: string;
}) {
  const id = useId();
  const { settings, save, error, disabled } = useSetting();
  return (
    <SettingRow id={id} label={label} hint={hint} error={error}>
      <Switch
        id={id}
        on={settings?.[name] ?? false}
        disabled={disabled}
        onChange={(on) => void save({ [name]: on })}
      />
    </SettingRow>
  );
}

/** `null` is offered as an ordinary option. */
export function SettingSelect<K extends keyof Settings>({
  name,
  label,
  hint,
  options,
}: {
  name: K;
  label: string;
  hint?: string;
  options: readonly (readonly [Settings[K], string])[];
}) {
  const id = useId();
  const { settings, save, error, disabled } = useSetting();
  return (
    <SettingRow id={id} label={label} hint={hint} error={error}>
      <select
        id={id}
        disabled={disabled}
        value={settings ? options.findIndex(([v]) => v === settings[name]) : -1}
        onChange={(e) => void save({ [name]: options[Number(e.target.value)]![0] } as Partial<Settings>)}
        className="rounded-lg border border-line bg-surface-2 px-2 py-1.5 text-sm disabled:opacity-60"
      >
        {options.map(([, text], i) => (
          <option key={text} value={i}>
            {text}
          </option>
        ))}
      </select>
    </SettingRow>
  );
}
