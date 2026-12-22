import { useState } from "react";
import { api, errorText } from "../api";
import { useHelperState } from "../store";
import type { UpdateState } from "../types";
import { useUpdate } from "../update";
import { SettingRow, SettingSwitch } from "./SettingRow";

function text(s: UpdateState): string {
  switch (s.type) {
    case "off":
      return "This build doesn't update itself.";
    case "idle":
      return "Not checked yet.";
    case "checking":
      return "Checking…";
    case "up_to_date":
      return "Up to date.";
    case "available":
      return `Version ${s.data.version} is available. Lanhawk closes for a moment to install it.`;
    case "downloading": {
      const f = s.data.fraction;
      return `Downloading ${s.data.version}${f === null ? "…" : `, ${Math.round(f * 100)}%`}`;
    }
    case "installing":
      return `Installing ${s.data.version}. Lanhawk will reopen by itself.`;
    case "failed":
      return s.data.reason;
  }
}

/** Version, update check and install. */
export function UpdateRow() {
  const update = useUpdate();
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);
  if (!update) return null;
  const { state } = update;

  const run = (op: Promise<void>) =>
    op.then(
      () => setError(null),
      (e: unknown) => setError(errorText(e)),
    );

  const busy = state.type === "checking" || state.type === "downloading" || state.type === "installing";
  return (
    <>
      <SettingRow
        label={`Version ${update.current}`}
        hint={<span aria-live="polite">{text(state)}</span>}
        error={error}
      >
        {state.type === "available" ? (
          <button
            type="button"
            // Only the service can install.
            disabled={helper.type !== "connected"}
            onClick={() => void run(api.installUpdate())}
            className="rounded-lg bg-accent/10 px-3 py-1.5 text-sm font-medium text-accent hover:bg-accent/15 disabled:opacity-60"
          >
            Update now
          </button>
        ) : (
          state.type !== "off" && (
            <button
              type="button"
              disabled={busy}
              onClick={() => void run(api.checkUpdate())}
              className="rounded-lg border border-line px-3 py-1.5 text-sm hover:bg-surface-2 disabled:opacity-60"
            >
              Check now
            </button>
          )
        )}
      </SettingRow>
      {state.type !== "off" && (
        <SettingSwitch
          name="check_updates"
          label="Check for updates"
          hint="Asks GitHub once a day whether a newer version exists. Nothing about you or your network is sent."
        />
      )}
    </>
  );
}
