import { useState } from "react";
import { api, errorText } from "../api";
import { ExportButton } from "../components/ExportButton";
import { card, Page } from "../components/Page";
import { SpeedGauge } from "../components/SpeedGauge";
import { SpeedHistory } from "../components/SpeedHistory";
import { SpeedSchedule } from "../components/SpeedSchedule";
import { localStamp } from "../csv";
import { bps, ms } from "../format";
import { gradeExplanation, gradeLabel, markStarted, useSpeedHistory, useSpeedRun } from "../speed";
import { useHelperState } from "../store";
import type { SpeedTest } from "../types";

const tile = "rounded-card border border-line bg-surface p-4";

function ResultCards({ t }: { t: SpeedTest }) {
  const cards: [string, string][] = [
    ["Download", bps(t.down_bps)],
    ["Upload", bps(t.up_bps)],
    ["Latency", ms(t.latency_ms)],
    ["Loaded latency", ms(t.loaded_latency_ms)],
  ];
  return (
    <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
      {cards.map(([k, v]) => (
        <div key={k} className={tile}>
          <div className="text-sm text-muted">{k}</div>
          <div className="mt-1 text-xl font-semibold tabular-nums">{v}</div>
        </div>
      ))}
      <div className={`${tile} col-span-2 lg:col-span-1`}>
        <div className="text-sm text-muted">Bufferbloat</div>
        <div className="mt-1 text-xl font-semibold">
          <span className="sr-only">Grade </span>
          {gradeLabel[t.grade]}
        </div>
        <div className="mt-0.5 text-xs text-muted">{gradeExplanation(t)}</div>
      </div>
    </div>
  );
}

export function Speed() {
  const run = useSpeedRun();
  const history = useSpeedHistory();
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const connected = helper.type === "connected";
  const running = run.type === "running";
  const shown = run.type === "finished" ? run.result : (history[0] ?? null);

  const startTest = async () => {
    setBusy(true);
    try {
      markStarted(await api.startSpeedTest());
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const cancel = async () => {
    try {
      await api.cancelSpeedTest();
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <Page
      title="Speed"
      text="How fast your internet connection is, now and over time."
      controls={
        <ExportButton
          name="speed-tests"
          header={["Time", "Download (bit/s)", "Upload (bit/s)", "Latency (ms)", "Loaded latency (ms)", "Grade", "Started by"]}
          rows={() =>
            history.map((t) => [
              localStamp(t.ts),
              Math.round(t.down_bps),
              Math.round(t.up_bps),
              t.latency_ms,
              t.loaded_latency_ms,
              gradeLabel[t.grade],
              t.trigger === "scheduled" ? "Schedule" : "You",
            ])
          }
          disabled={history.length === 0}
        />
      }
    >
      <div className={card}>
        <SpeedGauge state={run} lastDown={history[0]?.down_bps ?? null} />
        <div className="mt-4 flex flex-col items-center gap-2">
          {running ? (
            <button
              type="button"
              onClick={() => void cancel()}
              disabled={!connected}
              className="rounded-lg border border-line bg-surface-2 px-5 py-2 font-medium hover:border-bad disabled:opacity-50"
            >
              Cancel
            </button>
          ) : (
            <button
              type="button"
              onClick={() => void startTest()}
              disabled={!connected || busy}
              className="rounded-lg bg-accent px-5 py-2 font-medium text-bg hover:opacity-90 disabled:opacity-50"
            >
              Start test
            </button>
          )}
          <p role="status" className="text-sm">
            {run.type === "cancelled" && <span className="text-muted">Cancelled.</span>}
            {run.type === "failed" && <span className="text-bad">Test failed: {run.reason}</span>}
            {error && <span className="text-bad">{error}</span>}
            {helper.type === "fallback" && (
              <span className="text-muted">Speed tests need the background service. Repair it from the banner above.</span>
            )}
          </p>
          <p className="max-w-prose text-center text-xs text-muted">
            Tests use Cloudflare's speed test servers and send real traffic over your connection.
          </p>
        </div>
      </div>

      {shown && <ResultCards t={shown} />}

      <div className={card}>
        <h2 className="mb-4 font-medium">History</h2>
        <SpeedHistory tests={history} />
      </div>

      <div className={`${card} py-2`}>
        <SpeedSchedule />
      </div>
    </Page>
  );
}
