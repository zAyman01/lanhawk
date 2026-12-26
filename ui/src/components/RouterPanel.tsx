import { useState } from "react";
import { Check, ExternalLink, Minus, RefreshCw } from "lucide-react";
import { api, errorText } from "../api";
import { span } from "../format";
import { useScanState } from "../networks";
import { ADAPTER_LABEL, useRouter } from "../router";
import { routerName } from "../routerKinds";
import { notScanned } from "../scanState";
import { useHelperState } from "../store";
import type { RouterStatus } from "../types";
import { Button } from "./Button";
import { RouterLogin } from "./RouterLogin";

/** The router Lanhawk found, what it offers, and its login. */
export function RouterPanel() {
  const router = useRouter();
  const helper = useHelperState();
  const blocked = notScanned(useScanState()) !== null;
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (helper.type === "fallback") {
    return <p className="text-sm text-muted">Router access needs the background service.</p>;
  }
  if (blocked) {
    return (
      <div className="flex flex-wrap items-center justify-between gap-4">
        <p className="text-sm text-muted">This network is not scanned, so Lanhawk does not look at its router.</p>
        <OpenRouterPage onError={setError} />
        {error && (
          <p role="alert" className="w-full text-sm text-bad">
            {error}
          </p>
        )}
      </div>
    );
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

  const wanted = router.hint === "add_login" && !router.login;
  const showForm = editing || wanted;
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div aria-live="polite">
          <p className="font-medium">{routerName(router)}</p>
          <p className="mt-0.5 text-sm text-muted">
            {router.checking ? "Checking…" : `${ADAPTER_LABEL[router.adapter]}, ${router.gateway}`}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          {router.admin_page && <OpenRouterPage onError={setError} />}
          <Button disabled={router.checking} onClick={() => void run(api.detectRouter())}>
            <RefreshCw className={`size-4 ${router.checking ? "animate-spin" : ""}`} aria-hidden />
            Check again
          </Button>
          {router.login ? (
            <>
              <Button aria-expanded={editing} onClick={() => setEditing((v) => !v)}>
                Change login
              </Button>
              <Button look="danger" onClick={() => void run(api.clearRouterCredentials())}>
                Remove login
              </Button>
            </>
          ) : (
            !wanted && (
              <Button aria-expanded={editing} onClick={() => setEditing((v) => !v)}>
                Add login
              </Button>
            )
          )}
        </div>
      </div>
      {(error ?? router.error) && (
        <p role="alert" className="text-sm text-bad">
          {error ?? router.error}
        </p>
      )}
      <Facts router={router} />
      <Abilities router={router} />
      {router.hint === "install_nlbwmon" && <InstallHint />}
      {showForm && (
        <div className="border-t border-line pt-4">
          <RouterLogin
            // A new detection can recognize another router.
            key={router.detected[0]?.kind}
            router={router}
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

/** Opens the router's own settings page in the browser. */
export function OpenRouterPage({ onError }: { onError: (text: string | null) => void }) {
  return (
    <Button
      onClick={() =>
        api.openRouterPage().then(
          () => onError(null),
          (e: unknown) => onError(errorText(e)),
        )
      }
    >
      <ExternalLink className="size-4" aria-hidden />
      Open router page
    </Button>
  );
}

function Facts({ router }: { router: RouterStatus }) {
  const facts: [string, string | null][] = [
    ["Maker", router.maker === routerName(router) ? null : router.maker],
    ["Version", router.firmware],
    ["Running for", router.uptime_secs === null ? null : span(router.uptime_secs * 1_000)],
    ["Internet address", router.external_ip],
    ["Connected devices", router.clients === null ? null : `${router.clients}`],
  ];
  const known = facts.filter(([, v]) => v !== null);
  if (known.length === 0) return null;
  return (
    <dl className="flex flex-wrap gap-x-8 gap-y-2 text-sm">
      {known.map(([k, v]) => (
        <div key={k}>
          <dt className="text-muted">{k}</dt>
          <dd className="select-text">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

function Abilities({ router }: { router: RouterStatus }) {
  const c = router.capabilities;
  const items: [string, boolean][] = [
    ["Names of connected devices", c.list_clients],
    ["Data use per device", c.client_traffic],
    ["Internet speed and data use of the whole network", c.wan_totals],
    ["Ports open to the internet", router.port_forwards !== null],
  ];
  return (
    <ul className="flex flex-wrap gap-x-6 gap-y-1.5 text-sm">
      {items.map(([label, on]) => (
        <li key={label} className={`flex items-center gap-2 ${on ? "" : "text-muted"}`}>
          {on ? <Check className="size-4 text-good" aria-hidden /> : <Minus className="size-4" aria-hidden />}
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
