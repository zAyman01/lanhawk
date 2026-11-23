import { useHelperState } from "../store";
import type { HelperState } from "../types";

/** Top status bar. Internet and Router arrive in later milestones. */
export function StatusBar() {
  const helper = useHelperState();
  return (
    <header className="flex h-12 shrink-0 items-center gap-6 border-b border-line px-8 text-sm text-muted">
      <Status label="Internet" value="Unknown" tone="muted" />
      <Status label="Helper" {...helperStatus(helper)} />
      <Status label="Router" value="Not detected" tone="muted" />
    </header>
  );
}

type Tone = "good" | "warn" | "muted";

function helperStatus(h: HelperState): { value: string; tone: Tone } {
  switch (h.type) {
    case "connected":
      return { value: "Connected", tone: "good" };
    case "fallback":
      return { value: "Live only", tone: "warn" };
    case "connecting":
      return { value: "Connecting…", tone: "muted" };
  }
}

const dot: Record<Tone, string> = { good: "bg-good", warn: "bg-warn", muted: "bg-muted" };

function Status({ label, value, tone }: { label: string; value: string; tone: Tone }) {
  return (
    <span className="flex items-center gap-2">
      <span className={`size-2 rounded-full ${dot[tone]}`} aria-hidden />
      {label}: <span className="text-fg">{value}</span>
    </span>
  );
}
