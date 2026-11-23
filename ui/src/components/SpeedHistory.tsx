import { useMemo } from "react";
import type uPlot from "uplot";
import { bps, ms } from "../format";
import { gradeLabel } from "../speed";
import type { SpeedTest } from "../types";
import { Chart, axis, cssVar } from "./Chart";

const timeFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

/** Download and upload over time, plus the last 10 tests. */
export function SpeedHistory({ tests }: { tests: SpeedTest[] }) {
  const options = useMemo<Omit<uPlot.Options, "width" | "height">>(
    () => ({
      ms: 1,
      cursor: { drag: { x: false, y: false } },
      scales: { y: { range: (_u, _min, max) => [0, Math.max(1e6, (max ?? 0) * 1.15)] } },
      axes: [axis(), axis({ size: 64, values: (_u, v) => v.map((n) => bps(n)) })],
      series: [
        {},
        { label: "Download", stroke: cssVar("--accent"), width: 1.5, value: (_u, v) => (v === null ? "—" : bps(v)) },
        { label: "Upload", stroke: cssVar("--good"), width: 1.5, value: (_u, v) => (v === null ? "—" : bps(v)) },
      ],
    }),
    [],
  );
  const data = useMemo<uPlot.AlignedData>(() => {
    const asc = [...tests].reverse();
    return [asc.map((t) => t.ts), asc.map((t) => t.down_bps), asc.map((t) => t.up_bps)];
  }, [tests]);

  if (tests.length === 0) {
    return <p className="text-sm text-muted">No speed tests yet. Run one to start your history.</p>;
  }

  const latest = tests[0]!;
  return (
    <div className="flex flex-col gap-4">
      {tests.length > 1 && (
        <figure>
          <Chart options={options} data={data} height={180} />
          <figcaption className="sr-only">
            {`${tests.length} tests. Latest: download ${bps(latest.down_bps)}, upload ${bps(latest.up_bps)}.`}
          </figcaption>
        </figure>
      )}
      <div className="overflow-x-auto">
        <table className="w-full text-sm">
          <caption className="sr-only">Last 10 speed tests</caption>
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
            {tests.slice(0, 10).map((t) => (
              <tr key={t.id} className="border-t border-line">
                <td className="py-1.5">
                  {timeFmt.format(t.ts)}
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
