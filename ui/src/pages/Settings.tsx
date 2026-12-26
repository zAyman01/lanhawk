import { useEffect, useId } from "react";
import { AutostartRow } from "../components/AutostartRow";
import { Button } from "../components/Button";
import { DataPlanSettings } from "../components/DataPlanSettings";
import { NetworkSettings } from "../components/NetworkSettings";
import { NotificationSettings } from "../components/NotificationSettings";
import { card, Page } from "../components/Page";
import { RouterPanel } from "../components/RouterPanel";
import { Segmented } from "../components/Segmented";
import { SettingRow, SettingSelect, Switch } from "../components/SettingRow";
import { SpeedSchedule } from "../components/SpeedSchedule";
import { UpdateRow } from "../components/UpdateRow";
import type { PageProps } from "../pages";
import { ACCENTS, setPrefs, usePrefs, type Accent } from "../prefs";
import { ADAPTER_LABEL } from "../router";
import { useHelperState } from "../store";
import type { AdapterKind } from "../types";

const THEME_OPTIONS = [
  { id: "system", label: "Same as Windows" },
  { id: "dark", label: "Dark" },
  { id: "light", label: "Light" },
] as const;

const ACCENT_LABEL: Record<Accent, string> = {
  sky: "Sky",
  violet: "Violet",
  emerald: "Emerald",
  amber: "Amber",
  rose: "Rose",
};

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

export function Settings({ view }: PageProps) {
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
            <Segmented
              label="Theme"
              options={THEME_OPTIONS}
              value={prefs.theme}
              onChange={(theme) => setPrefs({ theme })}
            />
          </SettingRow>
          <SettingRow label="Accent color">
            <AccentPicker value={prefs.accent} />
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
            <Button onClick={() => setPrefs({ onboarded: false })}>Show guide</Button>
          </SettingRow>
        </Group>
      </Page>
    </div>
  );
}

function AccentPicker({ value }: { value: Accent }) {
  const name = useId();
  return (
    <fieldset className="flex gap-2">
      <legend className="sr-only">Accent color</legend>
      {ACCENTS.map((a) => (
        <label
          key={a}
          title={ACCENT_LABEL[a]}
          className="grid size-8 cursor-pointer place-items-center rounded-full border-2 border-transparent forced-color-adjust-none has-checked:border-fg has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-accent"
        >
          <input
            type="radio"
            name={name}
            value={a}
            checked={value === a}
            onChange={() => setPrefs({ accent: a })}
            className="sr-only"
            aria-label={ACCENT_LABEL[a]}
          />
          <span className="size-5 rounded-full" style={{ background: `var(--accent-${a})` }} aria-hidden />
        </label>
      ))}
    </fieldset>
  );
}
