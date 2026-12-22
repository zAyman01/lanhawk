import { useEffect, useId, useState } from "react";
import { api, errorText } from "../api";
import { SettingRow, Switch } from "./SettingRow";

/** Start at sign-in. The value is Windows' own, not a stored copy. */
export function AutostartRow() {
  const id = useId();
  const [on, setOn] = useState<boolean | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.getAutostart().then(setOn, (e: unknown) => setError(errorText(e)));
  }, []);

  const change = async (next: boolean) => {
    try {
      await api.setAutostart(next);
      setOn(next);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <SettingRow
      id={id}
      label="Start with Windows"
      hint="Opens in the tray, so alerts reach you. Data is collected either way."
      error={error}
    >
      <Switch id={id} on={on ?? false} disabled={on === null} onChange={(v) => void change(v)} />
    </SettingRow>
  );
}
