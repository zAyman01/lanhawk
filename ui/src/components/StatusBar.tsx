import { internetState } from "../health";
import { useSeries } from "../metrics";
import { useScanState } from "../networks";
import { ADAPTER_LABEL, useRouter } from "../router";
import { notScanned } from "../scanState";
import { useHelperState } from "../store";
import { useUpdate } from "../update";
import type { Go } from "../pages";
import type { HelperState, RouterStatus } from "../types";
import { Tooltip } from "./Tooltip";

type Tone = "good" | "warn" | "bad" | "muted";
interface State {
  value: string;
  tone: Tone;
}

/** Top status bar: internet, background service, router, and a waiting update. */
export function StatusBar({ go }: { go: Go }) {
  const helper = useHelperState();
  const router = useRouter();
  const blocked = notScanned(useScanState()) !== null;
  const update = useUpdate()?.state;
  return (
    <header className="flex min-h-12 shrink-0 flex-wrap items-center gap-x-6 border-b border-line px-4 py-2 text-sm text-muted sm:px-8">
      <Status label="Internet" {...internet[internetState(useSeries())]} />
      <Status label="Service" {...helperStatus(helper)} />
      <Tooltip content={blocked ? "Scan settings" : "Router settings"} side="bottom">
        <button
          type="button"
          onClick={() => go("settings", blocked ? "monitoring" : "router")}
          className="min-w-0 rounded py-1 underline-offset-4 hover:underline"
        >
          <Status label="Router" {...(blocked ? NOT_SCANNED : routerStatus(router))} />
        </button>
      </Tooltip>
      {update?.type === "available" && (
        <button
          type="button"
          onClick={() => go("settings")}
          className="ml-auto rounded-lg border border-transparent bg-accent/10 px-3 py-0.5 font-medium whitespace-nowrap text-accent hover:bg-accent/15"
        >
          Update to {update.data.version}
        </button>
      )}
    </header>
  );
}

const internet: Record<ReturnType<typeof internetState>, State> = {
  online: { value: "Online", tone: "good" },
  offline: { value: "Offline", tone: "bad" },
  unknown: { value: "Checking…", tone: "muted" },
};

function helperStatus(h: HelperState): State {
  switch (h.type) {
    case "connected":
      return { value: "Connected", tone: "good" };
    case "fallback":
      return { value: "Live only", tone: "warn" };
    case "connecting":
      return { value: "Connecting…", tone: "muted" };
  }
}

const NOT_SCANNED: State = { value: "Not scanned", tone: "muted" };

function routerStatus(r: RouterStatus | null): State {
  if (!r?.gateway) return { value: "Not detected", tone: "muted" };
  if (r.checking) return { value: "Checking…", tone: "muted" };
  if (r.error) return { value: "Problem", tone: "warn" };
  if (r.adapter === "passive") return { value: r.hint === "add_login" ? "Add its login" : "No access", tone: "muted" };
  return { value: r.model ?? ADAPTER_LABEL[r.adapter], tone: "good" };
}

const dot: Record<Tone, string> = {
  good: "bg-good",
  warn: "bg-warn",
  bad: "bg-bad",
  muted: "bg-muted",
};

function Status({ label, value, tone }: { label: string } & State) {
  return (
    <span className="flex items-center gap-2 whitespace-nowrap">
      <span className={`size-2 shrink-0 rounded-full ${dot[tone]}`} aria-hidden />
      {label}: <span className="truncate text-fg">{value}</span>
    </span>
  );
}
