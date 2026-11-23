import { DnsTiles } from "../components/DnsTiles";
import { HistoryChart } from "../components/HistoryChart";
import { ProbeHostInput } from "../components/ProbeHostInput";
import { ProbeTiles } from "../components/ProbeTiles";
import { WifiPanel } from "../components/WifiPanel";
import { useLiveMode } from "../live";

export function Metrics() {
  useLiveMode();
  return (
    <section aria-labelledby="page-title" className="flex flex-col gap-6">
      <div>
        <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
          Metrics
        </h1>
        <p className="mt-1 text-muted">Latency, jitter, loss, DNS and Wi-Fi.</p>
      </div>
      <HistoryChart />
      <ProbeTiles />
      <DnsTiles />
      <WifiPanel />
      <ProbeHostInput />
    </section>
  );
}
