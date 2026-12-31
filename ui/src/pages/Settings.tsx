import { useEffect, useId } from "react";
import { AccentPicker, ThemePicker } from "../components/AppearanceControls";
import { AutostartRow } from "../components/AutostartRow";
import { Button } from "../components/Button";
import { DataPlanSettings } from "../components/DataPlanSettings";
import { NetworkSettings } from "../components/NetworkSettings";
import { NotificationSettings } from "../components/NotificationSettings";
import { card, Page } from "../components/Page";
import { RouterPanel } from "../components/RouterPanel";
import { SettingRow, SettingSelect, Switch } from "../components/SettingRow";
import { SpeedSchedule } from "../components/SpeedSchedule";
import { UpdateRow } from "../components/UpdateRow";
import type { PageProps } from "../pages";
import { setPrefs, usePrefs } from "../prefs";
import { ADAPTER_LABEL } from "../router";
import { useHelperState } from "../store";
import type { AdapterKind } from "../types";

const SCAN = [
  [30, "30 seconds"],
  [60, "1 minute"],
  [120, "2 minutes"],
  [300, "5 minutes"],
  [600, "10 minutes"],
] as const;

const RAW = [
  [1, "1 day"],
  [3, "3 days"],
  [7, "7 days"],
  [14, "14 days"],
  [30, "30 days"],
] as const;

const HOURLY = [
  [30, "30 days"],
  [90, "90 days"],
  [180, "6 months"],
  [365, "1 year"],
] as const;

const ADAPTERS: readonly (readonly [AdapterKind | null, string])[] = [
  [null, "Automatic"],
  ...(["ssh", "fritzbox", "mikrotik", "zte", "snmp", "upnp_igd"] as const).map(
    (kind) => [kind, ADAPTER_LABEL[kind]] as const,
  ),
  ["passive", "Don't use the router"],
];

/** Groups other pages link to. */
type GroupId = "router" | "data" | "monitoring";

function Group({ id, title, children }: { id?: GroupId; title: string; children: React.ReactNode }) {
  const heading = useId();
  return (
    <section id={id && `settings-${id}`} aria-labelledby={heading} className={`${card} scroll-mt-8`}>
      <h2 id={heading} tabIndex={-1} className="text-lg font-semibold outline-none">
        {title}
      </h2>
      <div className="mt-2 divide-y divide-line">{children}</div>
    </section>
  );
}

export function Settings({ view, onShowGuide }: PageProps) {
  const prefs = usePrefs();
  const helper = useHelperState();
  const effects = useId();

  // Shows the group another page linked to.
  useEffect(() => {
    const group = view ? document.getElementById(`settings-${view}`) : null;
    group?.scrollIntoView();
    group?.querySelector("h2")?.focus({ preventScroll: true });
  }, [view]);

  return (
    <div className="max-w-4xl">
      <Page
        title="Settings"
        text={
          helper.type === "fallback" ? (
            <span className="text-warn">
              The background service isn't connected, so most settings can't be changed right now.
            </span>
          ) : undefined
        }
      >
        <Group title="Appearance">
          <SettingRow label="Theme">
            <ThemePicker />
          </SettingRow>
          <SettingRow label="Accent color">
            <AccentPicker />
          </SettingRow>
          <SettingRow
            id={effects}
            label="Low effects"
            hint="Stops the map animation and most motion. Easier on older graphics."
          >
            <Switch id={effects} on={prefs.lowEffects} onChange={(lowEffects) => setPrefs({ lowEffects })} />
          </SettingRow>
        </Group>

        <Group id="router" title="Router">
          <div className="py-3">
            <RouterPanel />
          </div>
          <SettingSelect
            name="router_adapter"
            label="Connection method"
            hint="Automatic picks the one that offers the most."
            options={ADAPTERS}
          />
        </Group>

        <Group id="data" title="Data plan">
          <DataPlanSettings />
        </Group>

        <Group id="monitoring" title="Monitoring">
          <NetworkSettings />
          <SettingSelect
            name="scan_interval_secs"
            label="Scan the network every"
            hint="Shorter finds new devices sooner."
            options={SCAN}
          />
          <SpeedSchedule />
          <SettingSelect
            name="raw_keep_days"
            label="Keep every measurement for"
            hint="Older ones are kept as hourly averages."
            options={RAW}
          />
          <SettingSelect
            name="hourly_keep_days"
            label="Keep hourly data for"
            hint="Daily totals are kept forever."
            options={HOURLY}
          />
        </Group>

        <Group title="Notifications">
          <NotificationSettings />
        </Group>

        <Group title="App">
          <AutostartRow />
          <UpdateRow />
          <SettingRow label="First-run guide" hint="Go through the setup steps again.">
            <Button onClick={() => (onShowGuide ? onShowGuide() : setPrefs({ onboarded: false }))}>
              Show guide
            </Button>
          </SettingRow>
        </Group>
      </Page>
    </div>
  );
}
