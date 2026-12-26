import { useMemo } from "react";
import { align } from "../chartData";
import { bps, clock, ms, shortDate } from "../format";
import { gradeLabel } from "../speed";
import type { SpeedTest } from "../types";
import { LineChart, type Line } from "./LineChart";

const LINES: readonly Line[] = [
  { label: "Download", color: 0 },
  { label: "Upload", color: 1 },
];
const SHOWN = 10;

/** Download and upload over time, plus the last tests as a table. */
export function SpeedHistory({ tests }: { tests: readonly SpeedTest[] }) {
  // Tests run when the user likes, so no pause between them is a gap.
  const data = useMemo(
    () =>
      align(
        [tests.map((t) => ({ x: t.ts, y: t.down_bps })), tests.map((t) => ({ x: t.ts, y: t.up_bps }))],
        Infinity,
      ),
    [tests],
  );
  const latest = tests[0];
  if (!latest) return <p className="text-sm text-muted">No speed tests yet. Run one to start your history.</p>;

  return (
    <div className="flex flex-col gap-4">
      {tests.length > 1 && (
        <LineChart
          lines={LINES}
          data={data}
          format={bps}
          floor={1e6}
          height={200}
          summary={`${tests.length} tests. Latest: download ${bps(latest.down_bps)}, upload ${bps(latest.up_bps)}.`}
        />
      )}
      <div className="overflow-x-auto">
        <table className="w-full text-sm">
          <caption className="sr-only">Last {SHOWN} speed tests</caption>
          <thead className="text-left text-muted">
            <tr>
              <th className="py-1.5 font-normal">Time</th>
              <th className="py-1.5 text-right font-normal">Download</th>
              <th className="py-1.5 text-right font-normal">Upload</th>
              <th className="py-1.5 text-right font-normal">Latency</th>
              <th className="py-1.5 text-right font-normal">Loaded</th>
              <th className="py-1.5 text-right font-normal">Grade</th>
            </tr>
          </thead>
          <tbody className="tabular-nums">
            {tests.slice(0, SHOWN).map((t) => (
              <tr key={t.id} className="border-t border-line">
                <td className="py-1.5">
                  {shortDate(t.ts)}, {clock(t.ts)}
                  {t.trigger === "scheduled" && (
                    <span className="ml-2 rounded bg-surface-2 px-1.5 py-0.5 text-xs text-muted">Scheduled</span>
                  )}
                </td>
                <td className="py-1.5 text-right">{bps(t.down_bps)}</td>
                <td className="py-1.5 text-right">{bps(t.up_bps)}</td>
                <td className="py-1.5 text-right">{ms(t.latency_ms)}</td>
                <td className="py-1.5 text-right">{ms(t.loaded_latency_ms)}</td>
                <td className="py-1.5 text-right font-medium">{gradeLabel[t.grade]}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
