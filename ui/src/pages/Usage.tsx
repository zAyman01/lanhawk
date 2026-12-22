import { useMemo, useState } from "react";
import { LayoutGroup } from "framer-motion";
import { AppIcon } from "../components/AppIcon";
import { DeviceIcon } from "../components/DeviceIcon";
import { Notice } from "../components/Notice";
import { Segmented } from "../components/Segmented";
import { UsageChart } from "../components/UsageChart";
import { UsageDetail, type UsageKind } from "../components/UsageDetail";
import { UsageTable, type UsageRow } from "../components/UsageTable";
import { bytes } from "../format";
import type { Go } from "../pages";
import { useRouter } from "../router";
import { displayName, useDevices, useHelperState } from "../store";
import type { ByteCounts, RouterStatus, UsageRange, UsageSeries } from "../types";
import { useDeviceUsage, useUsage } from "../usage";
import { fillBuckets, rangeStart, total } from "../usageMath";

const RANGES = [
  { id: "today", label: "Today" },
  { id: "week", label: "7 days" },
  { id: "month", label: "30 days" },
] as const;

const KINDS = [
  { id: "app", label: "Apps" },
  { id: "device", label: "Devices" },
] as const;

export function Usage({ go }: { go: Go }) {
  const [range, setRange] = useState<UsageRange>("today");
  const [kind, setKind] = useState<UsageKind>("app");
  const helper = useHelperState();

  let body: React.ReactNode;
  if (helper.type === "fallback") {
    body = <Notice>Usage history needs the background service. Repair it from the banner above.</Notice>;
  } else if (kind === "app") {
    body = <AppsUsage range={range} />;
  } else {
    body = <DevicesUsage range={range} go={go} />;
  }

  return (
    <section aria-labelledby="page-title" className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
            Usage
          </h1>
          <p className="mt-1 text-muted">
            {kind === "app" ? "Data use by app on this PC." : "Data use by device, as your router counts it."}
          </p>
        </div>
        <div className="flex gap-3">
          <Segmented label="Usage by" options={KINDS} value={kind} onChange={setKind} />
          <Segmented label="Time range" options={RANGES} value={range} onChange={setRange} />
        </div>
      </div>
      {body}
    </section>
  );
}

const Loading = () => <div className="h-[240px] animate-pulse rounded-card bg-surface" />;

function AppsUsage({ range }: { range: UsageRange }) {
  const { data, error } = useUsage(range);
  const rows = useMemo<UsageRow[]>(
    () =>
      (data?.summary.apps ?? []).map((a) => ({
        id: a.app_id,
        name: a.name,
        icon: <AppIcon path={a.path} />,
        hint: a.path ?? undefined,
        bytes_in: a.bytes_in,
        bytes_out: a.bytes_out,
      })),
    [data],
  );
  if (error) return <p className="text-sm text-bad">{error}</p>;
  if (!data) return <Loading />;
  const { summary, series } = data;
  if (rows.length === 0) {
    return (
      <Notice>
        {summary.collecting
          ? "No network activity recorded yet."
          : "Lanhawk can't read network activity right now. It will retry automatically."}
      </Notice>
    );
  }
  return (
    <>
      {!summary.collecting && (
        <p className="text-sm text-warn">
          Lanhawk can't read network activity right now; showing what was recorded. It will retry
          automatically.
        </p>
      )}
      <Breakdown
        kind="app"
        rows={rows}
        nameLabel="App"
        other={summary.other}
        otherLabel="Other apps"
        series={series}
        range={range}
      />
    </>
  );
}

function DevicesUsage({ range, go }: { range: UsageRange; go: Go }) {
  const { data, error } = useDeviceUsage(range);
  const devices = useDevices();
  const router = useRouter();
  const rows = useMemo<UsageRow[]>(() => {
    const byId = new Map(devices.map((d) => [d.id, d]));
    return (data?.devices ?? []).flatMap((u) => {
      const d = byId.get(u.device_id);
      if (!d) return [];
      return [
        {
          id: d.id,
          name: displayName(d),
          icon: <DeviceIcon type={d.device_type} className="size-5 text-muted" />,
          hint: d.ip ?? d.mac,
          bytes_in: u.bytes_in,
          bytes_out: u.bytes_out,
        },
      ];
    });
  }, [data, devices]);
  if (error) return <p className="text-sm text-bad">{error}</p>;
  if (!data || !router) return <Loading />;
  // Recorded history stays visible even if the router stopped reporting.
  if (rows.length === 0) return <DevicesNotice router={router} go={go} />;
  return <Breakdown kind="device" rows={rows} nameLabel="Device" series={data.series} range={range} />;
}

/** Why there is no per-device usage, and what would change that. */
function DevicesNotice({ router, go }: { router: RouterStatus; go: Go }) {
  const setup = (
    <button
      type="button"
      onClick={() => go("settings")}
      className="rounded-lg bg-accent/10 px-4 py-2 text-sm font-medium text-accent hover:bg-accent/15"
    >
      Router settings
    </button>
  );
  if (router.capabilities.client_traffic) {
    return <Notice>Counting has started. The first numbers appear within two minutes of traffic.</Notice>;
  }
  if (router.error) {
    return (
      <Notice>
        <p>{router.error}</p>
        {setup}
      </Notice>
    );
  }
  if (router.hint === "add_login") {
    return (
      <Notice>
        <p>Your router looks like OpenWrt. Add its login to see how much data each device uses.</p>
        {setup}
      </Notice>
    );
  }
  if (router.hint === "install_nlbwmon") {
    return (
      <Notice>
        <p>
          Your OpenWrt router needs the <strong className="text-fg">nlbwmon</strong> package to count
          data per device.
        </p>
        {setup}
      </Notice>
    );
  }
  return (
    <Notice>
      <p className="max-w-prose">
        This router doesn't report data per device. Lanhawk can show it for routers running OpenWrt with
        the nlbwmon package. Apps on this PC are counted either way.
      </p>
      {setup}
    </Notice>
  );
}

/** Chart, table and detail panel. */
function Breakdown({
  kind,
  rows,
  nameLabel,
  other,
  otherLabel,
  series,
  range,
}: {
  kind: UsageKind;
  rows: UsageRow[];
  nameLabel: string;
  other?: ByteCounts;
  otherLabel?: string;
  series: UsageSeries;
  range: UsageRange;
}) {
  const [selected, setSelected] = useState<number | null>(null);
  const filled = useMemo(() => fillBuckets(series, rangeStart(range), Date.now()), [series, range]);
  const row = rows.find((r) => r.id === selected) ?? null;
  const sum = rows.reduce((a, r) => a + total(r), 0) + (other ? total(other) : 0);
  return (
    <div className="flex flex-col gap-6">
      <div className="rounded-card border border-line bg-surface p-5">
        <p className="mb-3 text-sm text-muted">
          Total <span className="font-medium text-fg tabular-nums">{bytes(sum)}</span>
        </p>
        <UsageChart series={filled} />
      </div>
      <LayoutGroup>
        <div className="flex items-start gap-6">
          <div className="min-w-0 flex-1">
            <UsageTable
              rows={rows}
              nameLabel={nameLabel}
              other={other}
              otherLabel={otherLabel}
              layoutPrefix={kind}
              selectedId={selected}
              onOpen={setSelected}
            />
          </div>
          {row && (
            <UsageDetail key={row.id} kind={kind} row={row} range={range} onClose={() => setSelected(null)} />
          )}
        </div>
      </LayoutGroup>
    </div>
  );
}
