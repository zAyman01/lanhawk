import { useEffect, useMemo, useState } from "react";
import { api, errorText, onResync } from "../api";
import { align, lossByStart } from "../chartData";
import { DAY, HOUR, ms, pct } from "../format";
import { pingTargets, targetLabel } from "../metrics";
import type { RollupBucket, SampleRollup } from "../types";
import { LatencyChart } from "./LatencyChart";
import { LineChart } from "./LineChart";
import { card } from "./Page";
import { Segmented } from "./Segmented";

interface Range {
  id: string;
  label: string;
  days: number;
  bucket: RollupBucket;
}

const HISTORY: readonly Range[] = [
  { id: "24h", label: "24 h", days: 1, bucket: "hour" },
  { id: "7d", label: "7 days", days: 7, bucket: "hour" },
  { id: "30d", label: "30 days", days: 30, bucket: "day" },
  { id: "1y", label: "1 year", days: 365, bucket: "day" },
];

const LIVE = { id: "live", label: "Live" };

/** Apart from the targets' colours, which start at 0. */
const LOSS_COLOR = 7;

const lossText = (percent: number) => pct(percent / 100);

function historySummary(ping: readonly SampleRollup[], label: string): string {
  const parts = [...new Set(ping.map((r) => r.target))].map((t) => {
    const rows = ping.filter((r) => r.target === t && r.avg_ms !== null);
    const answered = rows.reduce((a, r) => a + (r.count - r.lost), 0);
    const sum = rows.reduce((a, r) => a + r.avg_ms! * (r.count - r.lost), 0);
    return `${targetLabel(t)} average ${ms(answered > 0 ? sum / answered : null)}`;
  });
  const total = ping.reduce((a, r) => a + r.count, 0);
  const lost = ping.reduce((a, r) => a + r.lost, 0);
  return `Last ${label}: ${parts.join(", ")}. Loss ${pct(total ? lost / total : null)}.`;
}

/** Average latency and loss per hour or day. */
function History({ range }: { range: Range }) {
  const [rows, setRows] = useState<SampleRollup[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const load = () => {
      const to = Date.now();
      api.sampleRollups(range.bucket, to - range.days * DAY, to).then(
        (r) => live && (setRows(r.filter((x) => x.kind === "ping")), setError(null)),
        (e: unknown) => live && setError(errorText(e)),
      );
    };
    load();
    const unlisten = onResync(load);
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [range]);

  const targets = useMemo(() => pingTargets((rows ?? []).map((r) => r.target)), [rows]);
  // A bucket is missing when this PC was off. A day can have 25 hours.
  const gap = (range.bucket === "day" ? DAY : HOUR) * 1.5;
  const latency = useMemo(
    () =>
      align(
        targets.map((t) => (rows ?? []).filter((r) => r.target === t).map((r) => ({ x: r.start, y: r.avg_ms }))),
        gap,
      ),
    [rows, targets, gap],
  );
  const loss = useMemo(() => align([lossByStart(rows ?? [])], gap), [rows, gap]);

  if (error) return <p className="py-8 text-sm text-bad">{error}</p>;
  if (!rows) return <div className="h-[220px] animate-pulse rounded bg-surface-2" />;
  if (rows.length === 0) {
    return (
      <p className="grid h-[220px] place-items-center text-sm text-muted">
        {range.bucket === "hour"
          ? "No history yet. The background service adds to it every hour."
          : "No history yet. The background service adds to it every day."}
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-4">
      <LineChart
        lines={targets.map((t, i) => ({ label: targetLabel(t), color: i }))}
        data={latency}
        format={ms}
        floor={10}
        summary={historySummary(rows, range.label)}
      />
      <div>
        <h3 className="mb-2 text-sm font-medium">Packet loss, all targets</h3>
        <LineChart
          lines={[{ label: "Loss", color: LOSS_COLOR }]}
          data={loss}
          format={lossText}
          floor={5}
          area
          height={110}
          summary="Packet loss over the same time."
        />
      </div>
    </div>
  );
}

/** Latency now and over time. */
export function HistoryChart() {
  const [id, setId] = useState(LIVE.id);
  const range = HISTORY.find((r) => r.id === id);
  return (
    <div className={card}>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <h2 className="font-medium">Latency</h2>
        <Segmented label="Time range" options={[LIVE, ...HISTORY]} value={id} onChange={setId} />
      </div>
      {range ? <History key={range.id} range={range} /> : <LatencyChart />}
    </div>
  );
}
