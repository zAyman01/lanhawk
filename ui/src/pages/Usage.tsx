import { useMemo, useRef, useState } from "react";
import { LayoutGroup } from "framer-motion";
import { AppDetail } from "../components/AppDetail";
import { AppList } from "../components/AppList";
import { UsageChart } from "../components/UsageChart";
import { bytes } from "../format";
import { useHelperState } from "../store";
import type { UsageRange } from "../types";
import { fillBuckets, rangeStart, useUsage } from "../usage";

const RANGES: readonly { id: UsageRange; label: string }[] = [
  { id: "today", label: "Today" },
  { id: "week", label: "7 days" },
  { id: "month", label: "30 days" },
];

/** Radio group with arrow-key movement, like a native one. */
function RangeSwitch({ value, onChange }: { value: UsageRange; onChange: (r: UsageRange) => void }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const move = (from: number, step: number) => {
    const i = (from + step + RANGES.length) % RANGES.length;
    onChange(RANGES[i]!.id);
    refs.current[i]?.focus();
  };
  return (
    <div role="radiogroup" aria-label="Time range" className="flex rounded-lg bg-surface-2 p-0.5 text-sm">
      {RANGES.map((r, i) => (
        <button
          key={r.id}
          ref={(el) => {
            refs.current[i] = el;
          }}
          type="button"
          role="radio"
          aria-checked={value === r.id}
          tabIndex={value === r.id ? 0 : -1}
          onClick={() => onChange(r.id)}
          onKeyDown={(e) => {
            if (e.key === "ArrowRight" || e.key === "ArrowDown") {
              e.preventDefault();
              move(i, 1);
            } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
              e.preventDefault();
              move(i, -1);
            }
          }}
          className={`rounded-md px-3 py-1 ${value === r.id ? "bg-surface text-fg shadow-sm" : "text-muted hover:text-fg"}`}
        >
          {r.label}
        </button>
      ))}
    </div>
  );
}

function Notice({ children }: { children: React.ReactNode }) {
  return (
    <div className="grid place-items-center rounded-card border border-dashed border-line bg-surface p-12 text-center text-muted">
      {children}
    </div>
  );
}

export function Usage() {
  const [range, setRange] = useState<UsageRange>("today");
  const [selected, setSelected] = useState<number | null>(null);
  const helper = useHelperState();
  const { summary, series, loading, error } = useUsage(range);

  const filled = useMemo(
    () => (series ? fillBuckets(series, rangeStart(range), Date.now()) : null),
    [series, range],
  );
  const app = summary?.apps.find((a) => a.app_id === selected) ?? null;
  const total = summary
    ? summary.apps.reduce((a, x) => a + x.bytes_in + x.bytes_out, 0) +
      summary.other.bytes_in +
      summary.other.bytes_out
    : 0;

  let body: React.ReactNode;
  if (helper.type === "fallback") {
    body = <Notice>Usage history needs the background service. Repair it from the banner above.</Notice>;
  } else if (error) {
    body = <p className="text-sm text-bad">{error}</p>;
  } else if (!summary || !filled) {
    body = <div className="h-[240px] animate-pulse rounded-card bg-surface" />;
  } else if (!summary.collecting && summary.apps.length === 0) {
    body = <Notice>Lanhawk can't read network activity right now. It will retry automatically.</Notice>;
  } else if (summary.apps.length === 0) {
    body = <Notice>No network activity recorded yet.</Notice>;
  } else {
    body = (
      <div className="flex flex-col gap-6">
        {!summary.collecting && (
          <p className="text-sm text-warn">
            Lanhawk can't read network activity right now; showing what was recorded. It will retry
            automatically.
          </p>
        )}
        <div className="rounded-card border border-line bg-surface p-5">
          <UsageChart series={filled} />
        </div>
        <LayoutGroup>
          <div className="flex items-start gap-6">
            <div className="min-w-0 flex-1">
              <AppList apps={summary.apps} other={summary.other} selectedId={selected} onOpen={setSelected} />
            </div>
            {app && <AppDetail key={app.app_id} app={app} range={range} onClose={() => setSelected(null)} />}
          </div>
        </LayoutGroup>
      </div>
    );
  }

  return (
    <section aria-labelledby="page-title" aria-busy={loading} className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
            Usage
          </h1>
          <p className="mt-1 text-muted">
            {summary && total > 0 ? `${bytes(total)} used by apps on this PC.` : "Data use by app on this PC."}
          </p>
        </div>
        <RangeSwitch value={range} onChange={setRange} />
      </div>
      {body}
    </section>
  );
}
