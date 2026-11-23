import { useState } from "react";
import { api, errorText } from "../api";
import { ScheduleSelect } from "../components/ScheduleSelect";
import { SpeedGauge } from "../components/SpeedGauge";
import { SpeedHistory } from "../components/SpeedHistory";
import { bps, ms } from "../format";
import { gradeExplanation, gradeLabel, markStarted, useSpeedHistory, useSpeedRun } from "../speed";
import { useHelperState } from "../store";
import type { SpeedTest } from "../types";

const NEEDS_SERVICE = "Needs the background service. Repair it to save changes.";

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
        <div key={k} className="rounded-card border border-line bg-surface p-4">
          <div className="text-sm text-muted">{k}</div>
          <div className="mt-1 text-xl font-semibold tabular-nums">{v}</div>
        </div>
      ))}
      <div className="col-span-2 rounded-card border border-line bg-surface p-4 lg:col-span-1">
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
    <section aria-labelledby="page-title" className="flex flex-col gap-6">
      <div>
        <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
          Speed
        </h1>
        <p className="mt-1 text-muted">Speed tests and history.</p>
      </div>

      <div className="rounded-card border border-line bg-surface p-6">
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
            {helper.type === "fallback" && <span className="text-muted">{NEEDS_SERVICE}</span>}
          </p>
        </div>
      </div>

      {shown && <ResultCards t={shown} />}

      <div className="rounded-card border border-line bg-surface p-5">
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
          <h2 className="font-medium">History</h2>
          <ScheduleSelect disabled={!connected} />
        </div>
        <SpeedHistory tests={history} />
      </div>

      <p className="text-xs text-muted">
        Tests use Cloudflare's speed test servers and send real traffic over your connection.
      </p>
    </section>
  );
}
