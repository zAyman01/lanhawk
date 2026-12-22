import { useState } from "react";
import { Check, Minus, RefreshCw } from "lucide-react";
import { api, errorText } from "../api";
import { ADAPTER_LABEL, useRouter } from "../router";
import { useHelperState } from "../store";
import type { RouterStatus } from "../types";
import { RouterLogin } from "./RouterLogin";

/** The router Lanhawk found, what it offers, and its login. */
export function RouterPanel() {
  const router = useRouter();
  const helper = useHelperState();
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (helper.type === "fallback") {
    return <p className="text-sm text-muted">Router access needs the background service.</p>;
  }
  if (!router) return <div className="h-24 animate-pulse rounded bg-surface-2" />;
  if (!router.gateway) {
    return <p className="text-sm text-muted">No router found. Connect this PC to a network first.</p>;
  }

  const run = async (op: Promise<void>) => {
    try {
      await op;
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const seen = router.detected.find((d) => d.kind === router.adapter);
  const showForm = editing || (router.hint === "add_login" && !router.login);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div aria-live="polite">
          <p className="font-medium">{router.model ?? seen?.detail ?? `Router at ${router.gateway}`}</p>
          <p className="mt-0.5 text-sm text-muted">
            {router.checking ? "Checking…" : `${ADAPTER_LABEL[router.adapter]}, ${router.gateway}`}
          </p>
        </div>
        <div className="flex gap-2 text-sm">
          <button
            type="button"
            disabled={router.checking}
            onClick={() => void run(api.detectRouter())}
            className="flex items-center gap-2 rounded-lg border border-line px-3 py-1.5 hover:bg-surface-2 disabled:opacity-60"
          >
            <RefreshCw className={`size-4 ${router.checking ? "animate-spin" : ""}`} aria-hidden />
            Check again
          </button>
          {router.login ? (
            <>
              <button
                type="button"
                aria-expanded={editing}
                onClick={() => setEditing((v) => !v)}
                className="rounded-lg border border-line px-3 py-1.5 hover:bg-surface-2"
              >
                Change login
              </button>
              <button
                type="button"
                onClick={() => void run(api.clearRouterCredentials())}
                className="rounded-lg border border-line px-3 py-1.5 text-bad hover:bg-surface-2"
              >
                Remove login
              </button>
            </>
          ) : (
            !showForm && (
              <button
                type="button"
                onClick={() => setEditing(true)}
                className="rounded-lg border border-line px-3 py-1.5 hover:bg-surface-2"
              >
                Add login
              </button>
            )
          )}
        </div>
      </div>
      {(error ?? router.error) && (
        <p role="alert" className="text-sm text-bad">
          {error ?? router.error}
        </p>
      )}
      <Abilities router={router} />
      {router.hint === "install_nlbwmon" && <InstallHint />}
      {showForm && (
        <div className="border-t border-line pt-4">
          {router.hint === "add_login" && (
            <p className="mb-4 text-sm text-muted">
              This looks like an OpenWrt router. With its login, Lanhawk can show data use per device.
              The login is stored encrypted on this PC and used only for this router.
            </p>
          )}
          <RouterLogin
            suggested={router.adapter}
            onSaved={() => {
              setEditing(false);
              setError(null);
            }}
          />
        </div>
      )}
    </div>
  );
}

function Abilities({ router }: { router: RouterStatus }) {
  const c = router.capabilities;
  const items: [string, boolean][] = [
    ["Names of connected devices", c.list_clients],
    ["Data use per device", c.client_traffic],
    ["Whole-network internet speed", c.wan_totals],
  ];
  return (
    <ul className="flex flex-wrap gap-x-6 gap-y-1.5 text-sm">
      {items.map(([label, on]) => (
        <li key={label} className={`flex items-center gap-2 ${on ? "" : "text-muted"}`}>
          {on ? (
            <Check className="size-4 text-good" aria-hidden />
          ) : (
            <Minus className="size-4" aria-hidden />
          )}
          {label}
          <span className="sr-only">{on ? "available" : "not available"}</span>
        </li>
      ))}
    </ul>
  );
}

function InstallHint() {
  return (
    <div className="text-sm">
      <p className="text-muted">
        To count data per device, install nlbwmon on the router (System, Software), or run this over SSH:
      </p>
      <code className="mt-2 block rounded-lg bg-surface-2 p-3 text-xs select-text">
        opkg update && opkg install nlbwmon
      </code>
      <p className="mt-2 text-muted">On OpenWrt 25.12 and later: apk update && apk add nlbwmon</p>
    </div>
  );
}
