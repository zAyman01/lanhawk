import { Database, MonitorSmartphone, Router, Unplug, UserSearch, type LucideIcon } from "lucide-react";
import { entryText, type Entry } from "../activityLog";
import { displayName } from "../devices";
import { ago, clock } from "../format";
import type { Go } from "../pages";
import { useDevices } from "../store";

function look(e: Entry): { icon: LucideIcon; tone: string } {
  switch (e.type) {
    case "device":
      return e.kind === "new_device"
        ? { icon: MonitorSmartphone, tone: "text-accent" }
        : { icon: UserSearch, tone: "text-warn" };
    case "data":
      return { icon: Database, tone: e.percent >= 100 ? "text-bad" : "text-warn" };
    case "outage":
      return { icon: e.outage.scope === "router" ? Router : Unplug, tone: "text-bad" };
  }
}

/** Names devices as they are called now; the log keeps only their ids. */
export function useNameOf(): (device: number) => string {
  const devices = useDevices();
  return (id) => {
    const d = devices.find((x) => x.id === id);
    return d ? displayName(d) : "A device";
  };
}

interface Props {
  entries: readonly Entry[];
  go: Go;
  /** "clock" for lists below a date, "ago" for the latest entries of any day. */
  time: "clock" | "ago";
}

/** What happened, one line each; a device's line opens the device. */
export function ActivityList({ entries, go, time }: Props) {
  const nameOf = useNameOf();
  return (
    <ul className="divide-y divide-line">
      {entries.map((e) => {
        const { icon: Icon, tone } = look(e);
        const { title, detail } = entryText(e, nameOf);
        const line = (
          <>
            <Icon className={`size-5 shrink-0 ${tone}`} aria-hidden />
            <span className="min-w-0 flex-1">
              <span className="block truncate">{title}</span>
              {detail && <span className="block truncate text-muted">{detail}</span>}
            </span>
            <time dateTime={new Date(e.ts).toISOString()} className="shrink-0 text-muted tabular-nums">
              {time === "ago" ? ago(e.ts) : clock(e.ts)}
            </time>
          </>
        );
        return (
          <li key={e.key} className="text-sm">
            {e.type === "device" ? (
              <button
                type="button"
                onClick={() => go("devices", `${e.device}`)}
                className="flex w-full items-center gap-4 px-2 py-2.5 text-left hover:bg-surface-2"
              >
                {line}
              </button>
            ) : (
              <div className="flex items-center gap-4 px-2 py-2.5">{line}</div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
