import { internetState } from "../health";
import { useSeries } from "../metrics";
import { ADAPTER_LABEL, useRouter } from "../router";
import { useHelperState } from "../store";
import { useUpdate } from "../update";
import type { Go } from "../pages";
import type { HelperState, RouterStatus } from "../types";

type Tone = "good" | "warn" | "bad" | "muted";
interface State {
  value: string;
  tone: Tone;
}

/** Top status bar: internet, background service, router, and a waiting update. */
export function StatusBar({ go }: { go: Go }) {
  const helper = useHelperState();
  const router = useRouter();
  const update = useUpdate()?.state;
  return (
    <header className="flex h-12 shrink-0 items-center gap-6 border-b border-line px-8 text-sm text-muted">
      <Status label="Internet" {...internet[internetState(useSeries())]} />
      <Status label="Service" {...helperStatus(helper)} />
      <Status label="Router" {...routerStatus(router)} />
      {update?.type === "available" && (
        <button
          type="button"
          onClick={() => go("settings")}
          className="ml-auto rounded-lg bg-accent/10 px-3 py-1 font-medium text-accent hover:bg-accent/15"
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

function routerStatus(r: RouterStatus | null): State {
  if (!r?.gateway) return { value: "Not detected", tone: "muted" };
  if (r.checking) return { value: "Checking…", tone: "muted" };
  const value = ADAPTER_LABEL[r.adapter];
  if (r.error) return { value, tone: "warn" };
  return { value, tone: r.adapter === "passive" ? "muted" : "good" };
}

const dot: Record<Tone, string> = {
  good: "bg-good",
  warn: "bg-warn",
  bad: "bg-bad",
  muted: "bg-muted",
};

function Status({ label, value, tone }: { label: string } & State) {
  return (
    <span className="flex items-center gap-2">
      <span className={`size-2 rounded-full ${dot[tone]}`} aria-hidden />
      {label}: <span className="text-fg">{value}</span>
    </span>
  );
}
