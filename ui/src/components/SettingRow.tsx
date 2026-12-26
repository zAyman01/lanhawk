import { useEffect, useId, useState } from "react";
import { errorText } from "../api";
import { saveSettings, useSettings } from "../settings";
import { useHelperState } from "../store";
import type { Settings } from "../types";
import { field } from "./Page";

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
      className={`relative h-6 w-11 rounded-full border transition-colors disabled:opacity-60 ${
        on ? "border-accent bg-accent" : "border-edge"
      }`}
    >
      <span
        aria-hidden
        className={`absolute top-[3px] left-[3px] size-4 rounded-full transition ${on ? "translate-x-5 bg-bg" : "bg-muted"}`}
      />
    </button>
  );
}

/** The helper's settings, and saving one of them. */
function useSetting() {
  const settings = useSettings();
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);
  const save = async (change: Partial<Settings>) => {
    try {
      await saveSettings(change);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };
  return { settings, save, error, disabled: !settings || helper.type !== "connected" };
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
        className={field}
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

interface InputProps<K extends keyof Settings>
  extends Omit<React.ComponentProps<"input">, "id" | "name" | "value" | "disabled"> {
  name: K;
  label: string;
  hint?: string;
  /** Text typed by the user to the setting; empty text is always null. */
  parse: (text: string) => Settings[K];
  unit?: string;
}

/** A setting to type in, saved on Enter or when the field loses the focus. */
export function SettingInput<K extends "probe_host" | "data_limit_gb">({
  name,
  label,
  hint,
  parse,
  unit,
  className = "",
  ...input
}: InputProps<K>) {
  const id = useId();
  const { settings, save, error, disabled } = useSetting();
  const saved = settings?.[name]?.toString() ?? "";
  const [text, setText] = useState(saved);
  const [invalid, setInvalid] = useState<string | null>(null);

  useEffect(() => setText(saved), [saved]);

  const commit = (el: HTMLInputElement) => {
    const next = text.trim();
    const ok = el.checkValidity();
    setInvalid(ok ? null : el.validationMessage);
    if (ok && next !== saved) void save({ [name]: next ? parse(next) : null } as Partial<Settings>);
  };

  return (
    <SettingRow id={id} label={label} hint={hint} error={invalid ?? error}>
      <span className="flex items-center gap-2 text-sm">
        <input
          {...input}
          id={id}
          value={text}
          disabled={disabled}
          aria-invalid={(invalid ?? error) ? true : undefined}
          onChange={(e) => setText(e.target.value)}
          onBlur={(e) => commit(e.currentTarget)}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit(e.currentTarget);
            if (e.key === "Escape") {
              setText(saved);
              setInvalid(null);
            }
          }}
          className={`${field} ${className}`}
        />
        {unit}
      </span>
    </SettingRow>
  );
}
