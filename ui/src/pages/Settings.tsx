import { useId } from "react";
import { AutostartRow } from "../components/AutostartRow";
import { RouterPanel } from "../components/RouterPanel";
import { Segmented } from "../components/Segmented";
import { SettingRow, SettingSelect, SettingSwitch, Switch } from "../components/SettingRow";
import { UpdateRow } from "../components/UpdateRow";
import { ACCENTS, setPrefs, usePrefs, type Accent } from "../prefs";
import { useHelperState } from "../store";
import type { AdapterKind } from "../types";

const THEME_OPTIONS = [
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

const SPEED = [
  [null, "Off"],
  [1, "Every hour"],
  [3, "Every 3 hours"],
  [6, "Every 6 hours"],
  [12, "Every 12 hours"],
  [24, "Every day"],
] as const;

const ADAPTERS: readonly (readonly [AdapterKind | null, string])[] = [
  [null, "Automatic"],
  ["openwrt", "OpenWrt"],
  ["snmp", "SNMP"],
  ["upnp_igd", "UPnP"],
  ["passive", "Don't use the router"],
];

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="rounded-card border border-line bg-surface p-5">
      <h2 id={id} className="text-lg font-semibold">
        {title}
      </h2>
      <div className="mt-2 divide-y divide-line">{children}</div>
    </section>
  );
}

export function Settings() {
  const prefs = usePrefs();
  const helper = useHelperState();
  const effects = useId();
  return (
    <section aria-labelledby="page-title" className="flex max-w-4xl flex-col gap-6">
      <div>
        <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
          Settings
        </h1>
        {helper.type === "fallback" && (
          <p className="mt-1 text-sm text-warn">
            The background service isn't running, so most settings can't be changed right now.
          </p>
        )}
      </div>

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

      <Group title="Router">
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

      <Group title="Monitoring">
        <SettingSelect
          name="scan_interval_secs"
          label="Scan the network every"
          hint="Shorter finds new devices sooner."
          options={SCAN}
        />
        <SettingSelect
          name="speedtest_every_hours"
          label="Automatic speed tests"
          hint="Each test uses real data on your connection."
          options={SPEED}
        />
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
        <SettingSwitch
          name="notify_new_device"
          label="New devices"
          hint="When something joins your network for the first time."
        />
        <SettingSwitch
          name="notify_untrusted"
          label="Untrusted devices"
          hint="When a device you haven't trusted comes back online."
        />
      </Group>

      <Group title="App">
        <AutostartRow />
        <UpdateRow />
        <SettingRow label="First-run guide" hint="Go through the setup steps again.">
          <button
            type="button"
            onClick={() => setPrefs({ onboarded: false })}
            className="rounded-lg border border-line px-3 py-1.5 text-sm hover:bg-surface-2"
          >
            Show guide
          </button>
        </SettingRow>
      </Group>
    </section>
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
          className="grid size-8 cursor-pointer place-items-center rounded-full border-2 border-transparent has-checked:border-fg has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-accent"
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
