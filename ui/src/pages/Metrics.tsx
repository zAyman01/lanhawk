import { DnsTiles } from "../components/DnsTiles";
import { HistoryChart } from "../components/HistoryChart";
import { card, Page } from "../components/Page";
import { ProbeTiles } from "../components/ProbeTiles";
import { SettingInput } from "../components/SettingRow";
import { WifiPanel } from "../components/WifiPanel";
import { useLiveMode } from "../live";

export function Metrics() {
  useLiveMode();
  return (
    <Page title="Metrics" text="Latency, jitter, loss, DNS and Wi-Fi.">
      <HistoryChart />
      <ProbeTiles />
      <DnsTiles />
      <WifiPanel />
      <div className={`${card} py-2`}>
        <SettingInput
          name="probe_host"
          label="Extra host to ping"
          hint="A game server, VPN endpoint or website you care about."
          parse={String}
          type="text"
          inputMode="url"
          spellCheck={false}
          maxLength={100}
          placeholder="example.com or 203.0.113.7"
          className="w-72"
        />
      </div>
    </Page>
  );
}
