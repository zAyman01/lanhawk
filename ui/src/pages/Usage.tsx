import { useMemo, useState } from "react";
import { LayoutGroup } from "framer-motion";
import { AppIcon } from "../components/AppIcon";
import { Button } from "../components/Button";
import { PlanCorrection, PlanSummary } from "../components/DataPlan";
import { DeviceIcon } from "../components/DeviceIcon";
import { ExportButton } from "../components/ExportButton";
import { Notice } from "../components/Notice";
import { card, Page } from "../components/Page";
import { Segmented } from "../components/Segmented";
import { TrafficBars } from "../components/TrafficBars";
import { UsageChart } from "../components/UsageChart";
import { UsageDetail } from "../components/UsageDetail";
import { UsageTable, type UsageRow } from "../components/UsageTable";
import { localStamp } from "../csv";
import { useDataPlan } from "../dataPlan";
import { displayName } from "../devices";
import { bytes } from "../format";
import type { PageProps } from "../pages";
import { loginCountsDevices, useRouter } from "../router";
import { useDevices, useHelperState } from "../store";
import type { ByteCounts, RouterStatus, UsageRange, UsageSeries } from "../types";
import { useDeviceUsage, useInternetUsage, useUsage, type UsageKind } from "../usage";
import { fillBuckets, fillPoints, rangeBucket, rangeStart, total } from "../usageMath";

const RANGES = [
  { id: "today", label: "Today" },
  { id: "week", label: "7 days" },
  { id: "month", label: "30 days" },
] as const;

const VIEWS = [
  { id: "internet", label: "Internet" },
  { id: "device", label: "Devices" },
  { id: "app", label: "Apps" },
] as const;

type View = (typeof VIEWS)[number]["id"];

const TEXT: Record<View, string> = {
  internet: "Everything sent and received over your internet connection.",
  device: "Data use by device, as your router counts it.",
  app: "Data use by app on this PC.",
};

export function Usage({ go, view: start }: PageProps) {
  const [range, setRange] = useState<UsageRange>("today");
  const [view, setView] = useState<View>(VIEWS.find((v) => v.id === start)?.id ?? "internet");
  const helper = useHelperState();
  return (
    <Page
      title="Usage"
      text={TEXT[view]}
      controls={
        <>
          <Segmented label="Usage by" options={VIEWS} value={view} onChange={setView} />
          <Segmented label="Time range" options={RANGES} value={range} onChange={setRange} />
        </>
      }
    >
      {helper.type === "fallback" ? (
        <Notice>Usage history needs the background service. Repair it from the banner above.</Notice>
      ) : view === "internet" ? (
        <Internet range={range} go={go} />
      ) : view === "app" ? (
        <Apps range={range} />
      ) : (
        <Devices range={range} go={go} />
      )}
    </Page>
  );
}

const Loading = () => <div className="h-[240px] animate-pulse rounded-card bg-surface" />;

function Internet({ range, go }: { range: UsageRange; go: PageProps["go"] }) {
  const { data, error, loading, range: covered } = useInternetUsage(range);
  const bucket = rangeBucket(covered);
  const points = useMemo(
    () => data && fillPoints(data.points, rangeBucket(covered), rangeStart(covered), Date.now()),
    [data, covered],
  );
  return (
    <>
      <PlanCard go={go} />
      {error ? (
        <p className="text-sm text-bad">{error}</p>
      ) : !data || !points ? (
        <Loading />
      ) : (
        <section aria-labelledby="internet-title" className={card}>
          <div className="mb-3 flex items-center justify-between gap-4">
            <div>
              <h2 id="internet-title" className="font-medium">
                {data.source === "router" ? "Whole network" : "This PC"}
              </h2>
              <p className="text-sm text-muted">
                Total{" "}
                <span className="font-medium text-fg tabular-nums">
                  {bytes(points.reduce((a, p) => a + total(p), 0))}
                </span>
              </p>
            </div>
            <ExportButton
              name={`internet-${covered}`}
              header={[bucket === "day" ? "Day" : "Hour", "Down (bytes)", "Up (bytes)"]}
              rows={() => points.map((p) => [localStamp(p.start), p.bytes_in, p.bytes_out])}
            />
          </div>
          <TrafficBars
            name={data.source === "router" ? "Whole network" : "This PC"}
            points={points}
            bucket={bucket}
            height={240}
            stale={loading}
          />
        </section>
      )}
    </>
  );
}

function PlanCard({ go }: { go: PageProps["go"] }) {
  const plan = useDataPlan();
  const days = useMemo(
    () => plan && fillPoints(plan.days, "day", plan.start, Math.min(Date.now(), plan.end - 1)),
    [plan],
  );
  if (!plan || !days) return <Loading />;
  return (
    <section aria-labelledby="plan-title" className={`${card} flex flex-col gap-5`}>
      <div className="flex items-center justify-between gap-4">
        <h2 id="plan-title" className="font-medium">
          Data plan
        </h2>
        <Button onClick={() => go("settings", "data")}>{plan.limit === null ? "Set a limit" : "Change plan"}</Button>
      </div>
      <PlanSummary plan={plan} />
      <TrafficBars name="This period" points={days} bucket="day" height={150} />
      <PlanCorrection plan={plan} />
    </section>
  );
}

function Apps({ range }: { range: UsageRange }) {
  const { data, error, loading, range: covered } = useUsage(range);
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
        range={covered}
        loading={loading}
      />
    </>
  );
}

function Devices({ range, go }: { range: UsageRange; go: PageProps["go"] }) {
  const { data, error, loading, range: covered } = useDeviceUsage(range);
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
  return (
    <Breakdown kind="device" rows={rows} nameLabel="Device" series={data.series} range={covered} loading={loading} />
  );
}

/** Why there is no per-device usage, and what would change that. */
function DevicesNotice({ router, go }: { router: RouterStatus; go: PageProps["go"] }) {
  if (router.capabilities.client_traffic) {
    return <Notice>Counting has started. The first numbers appear within two minutes of traffic.</Notice>;
  }
  const text = router.error ? (
    router.error
  ) : router.hint === "install_nlbwmon" ? (
    <>
      Your OpenWrt router needs the <strong className="text-fg">nlbwmon</strong> package to count data per device.
    </>
  ) : loginCountsDevices(router) ? (
    "Your router may count data per device: OpenWrt with nlbwmon and MikroTik do. Add its login to find out."
  ) : (
    "This router doesn't report data per device. Lanhawk can show it for routers running OpenWrt with the nlbwmon package, and for MikroTik. Apps on this PC are counted either way."
  );
  return (
    <Notice>
      <p className="max-w-prose">{text}</p>
      <Button look="primary" onClick={() => go("settings", "router")}>
        Router settings
      </Button>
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
  loading,
}: {
  kind: UsageKind;
  rows: UsageRow[];
  nameLabel: string;
  other?: ByteCounts;
  otherLabel?: string;
  series: UsageSeries;
  range: UsageRange;
  loading: boolean;
}) {
  const [selected, setSelected] = useState<number | null>(null);
  const filled = useMemo(() => fillBuckets(series, rangeStart(range), Date.now()), [series, range]);
  const row = rows.find((r) => r.id === selected) ?? null;
  const sum = rows.reduce((a, r) => a + total(r), 0) + (other ? total(other) : 0);
  return (
    <div className="flex flex-col gap-6">
      <div className={card}>
        <div className="mb-3 flex items-center justify-between gap-4">
          <p className="text-sm text-muted">
            Total <span className="font-medium text-fg tabular-nums">{bytes(sum)}</span>
          </p>
          <ExportButton
            name={`${kind === "app" ? "apps" : "devices"}-usage-${range}`}
            header={[nameLabel, kind === "app" ? "Path" : "Address", "Down (bytes)", "Up (bytes)"]}
            rows={() => [
              ...rows.map((r) => [r.name, r.hint ?? null, r.bytes_in, r.bytes_out]),
              ...(other && otherLabel && total(other) > 0
                ? [[otherLabel, null, other.bytes_in, other.bytes_out]]
                : []),
            ]}
          />
        </div>
        <UsageChart kind={kind} series={filled} stale={loading} />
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
