import { useMemo, useState } from "react";
import { ActivityList, useNameOf } from "../components/ActivityList";
import { ExportButton } from "../components/ExportButton";
import { Notice } from "../components/Notice";
import { card, Page } from "../components/Page";
import { Segmented } from "../components/Segmented";
import { ACTIVITY_DAYS, useActivity } from "../activity";
import { ACTIVITY_FILTERS, byDay, downtime, entries, entryText, type ActivityFilter } from "../activityLog";
import { localStamp } from "../csv";
import { dayLabel, span } from "../format";
import type { PageProps } from "../pages";
import { useHelperState } from "../store";

const PERIODS = [
  { id: "7", label: "7 days" },
  { id: "30", label: "30 days" },
  { id: `${ACTIVITY_DAYS}`, label: "1 year" },
] as const;

/** Local midnight `days` days back: a period begins with a whole day. */
function since(days: number): number {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - days);
  return d.getTime();
}

export function Activity({ go }: PageProps) {
  const activity = useActivity();
  const helper = useHelperState();
  const nameOf = useNameOf();
  const [filter, setFilter] = useState<ActivityFilter>("all");
  const [period, setPeriod] = useState("7");
  const days = Number(period);
  const list = useMemo(() => (activity ? entries(activity, filter, since(days)) : null), [activity, filter, days]);

  return (
    <Page
      title="Activity"
      text="Devices, outages and data use, as Lanhawk noticed them."
      controls={
        <>
          <Segmented label="Show" options={ACTIVITY_FILTERS} value={filter} onChange={setFilter} />
          <Segmented label="Period" options={PERIODS} value={period} onChange={setPeriod} />
          <ExportButton
            name="activity"
            header={["Time", "What", "Details", "Until"]}
            rows={() =>
              (list ?? []).map((e) => {
                const { title, detail } = entryText(e, nameOf);
                const end = e.type === "outage" ? e.outage.end : null;
                return [localStamp(e.ts), title, detail, end === null ? null : localStamp(end)];
              })
            }
            disabled={!list?.length}
          />
        </>
      }
    >
      {helper.type === "fallback" ? (
        <Notice>The background service records what happens. Repair it from the banner above.</Notice>
      ) : !activity || !list ? (
        <div className="h-64 animate-pulse rounded-card bg-surface" />
      ) : (
        <>
          {filter !== "devices" && <Outages from={since(days)} />}
          {list.length === 0 ? (
            <Notice>
              {filter === "devices"
                ? "No new or untrusted devices in this period."
                : "Nothing happened in this period."}
            </Notice>
          ) : (
            byDay(list).map(({ day, entries }) => (
              // Days outside the window are not drawn: a year can hold thousands of lines.
              <section
                key={day}
                aria-labelledby={`day-${day}`}
                className={`${card} [contain-intrinsic-size:auto_12rem] [content-visibility:auto]`}
              >
                <h2 id={`day-${day}`} className="mb-2 px-2 font-medium">
                  {dayLabel(day)}
                </h2>
                <ActivityList entries={entries} go={go} time="clock" />
              </section>
            ))
          )}
        </>
      )}
    </Page>
  );
}

/** How long the connection was down in the period. */
function Outages({ from }: { from: number }) {
  const outages = useActivity()?.outages ?? [];
  const now = Date.now();
  const { count, total, longest } = downtime(outages, from, now);
  return (
    <p className="text-sm">
      {count === 0
        ? "Lanhawk noticed no outage in this period."
        : count === 1
          ? `The internet connection dropped once, for ${span(total)}.`
          : `The internet connection dropped ${count} times, for ${span(total)} in total. The longest took ${span(longest)}.`}
    </p>
  );
}
