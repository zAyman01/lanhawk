import { useState } from "react";
import { api, errorText } from "../api";
import { useHelperState } from "../store";
import type { UpdateState } from "../types";
import { useUpdate } from "../update";
import { Button } from "./Button";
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
  const needsService = state.type === "available" && helper.type !== "connected";
  return (
    <>
      <SettingRow
        label={`Version ${update.current}`}
        hint={
          <span aria-live="polite">
            {text(state)}
            {needsService && " Connect the background service to install updates."}
          </span>
        }
        error={error}
      >
        {state.type === "available" ? (
          <div className="flex items-center gap-2">
            <Button onClick={() => void run(api.openReleasePage(state.data.version))}>Release notes</Button>
            <Button
              look="primary"
              // Only the service can install.
              disabled={needsService}
              onClick={() => void run(api.installUpdate())}
            >
              Update now
            </Button>
          </div>
        ) : (
          state.type !== "off" && (
            <Button disabled={busy} onClick={() => void run(api.checkUpdate())}>
              Check now
            </Button>
          )
        )}
      </SettingRow>
      {state.type === "available" && state.data.notes && (
        <div className="pb-3">
          <div className="max-h-40 overflow-auto whitespace-pre-wrap select-text rounded-lg border border-line bg-surface-2 p-3 text-xs leading-relaxed text-muted">
            {state.data.notes}
          </div>
        </div>
      )}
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
