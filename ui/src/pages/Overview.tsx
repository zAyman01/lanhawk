import { useMemo } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { useActivity } from "../activity";
import { entries } from "../activityLog";
import { ActivityList } from "../components/ActivityList";
import { AppIcon } from "../components/AppIcon";
import { PlanSummary } from "../components/DataPlan";
import { HealthRing } from "../components/HealthRing";
import { card, Page } from "../components/Page";
import { SecurityShield } from "../components/SecurityShield";
import { TweenNumber } from "../components/TweenNumber";
import { useDataPlan } from "../dataPlan";
import { bps, bytes, ms } from "../format";
import { bestInternet, health, lossText, sparkline } from "../health";
import { seriesKey, targetLabel, useSeries } from "../metrics";
import { useScanState } from "../networks";
import type { Go, PageProps } from "../pages";
import { notScanned } from "../scanState";
import { verdict } from "../security";
import { useSecurityChecks } from "../securityChecks";
import { useDevices, useHelperState } from "../store";
import { useThroughput } from "../throughput";
import { useUsage } from "../usage";
import { total } from "../usageMath";

/** Rows that make the two lists about equally tall. */
const APPS = 6;
const ENTRIES = 4;

export function Overview({ go }: PageProps) {
  // Without the service there is no history to show.
  const service = useHelperState().type !== "fallback";
  return (
    <Page title="Overview">
      <div className="grid gap-6 lg:grid-cols-2">
        <HealthCard />
        <div className="grid grid-cols-2 gap-6">
          <ThroughputCard />
          <DevicesCard onOpen={() => go("devices")} />
          <LatencyCard onOpen={() => go("metrics")} />
        </div>
        {service && <PlanCard go={go} />}
        <SecurityCard onOpen={() => go("security")} />
        {service && <TopApps onOpen={() => go("usage", "app")} />}
        {service && <Recent go={go} />}
      </div>
    </Page>
  );
}

/** A titled card with a link to the page behind it. */
function Section({
  id,
  title,
  link,
  onOpen,
  children,
}: {
  id: string;
  title: string;
  link: string;
  onOpen: () => void;
  children: React.ReactNode;
}) {
  return (
    <section aria-labelledby={id} className={`${card} min-w-0`}>
      <div className="mb-3 flex items-center justify-between gap-4">
        <h2 id={id} className="text-lg font-semibold">
          {title}
        </h2>
        <button type="button" onClick={onOpen} className="py-0.5 text-sm whitespace-nowrap text-accent hover:underline">
          {link}
        </button>
      </div>
      {children}
    </section>
  );
}

function HealthCard() {
  const series = useSeries();
  const h = useMemo(() => health(series), [series]);
  const net = bestInternet(series);
  return (
    <div className={`${card} flex items-center gap-8`}>
      <HealthRing health={h} />
      <div className="min-w-0">
        <h2 className="text-lg font-semibold">Network health</h2>
        <p className="mt-1 text-sm text-muted" aria-live="polite">
          {h ? (h.reason ?? "Nothing is slowing you down.") : "Waiting for the first measurements."}
        </p>
        <dl className="mt-4 grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
          <dt className="text-muted">Latency</dt>
          <dd className="tabular-nums">{ms(net?.ms ?? null)}</dd>
          <dt className="text-muted">Jitter</dt>
          <dd className="tabular-nums">{ms(net?.jitter_ms ?? null)}</dd>
          <dt className="text-muted">Packet loss</dt>
          <dd className="tabular-nums">{lossText(series, net)}</dd>
        </dl>
      </div>
    </div>
  );
}

function ThroughputCard() {
  const t = useThroughput();
  const rate = (n: number | null) => (n === null ? "—" : bps(n));
  return (
    <div className={`${card} col-span-2`}>
      <h2 className="text-sm text-muted">
        {t.scope === "network" ? "Internet, whole network" : "Internet, this PC"}
      </h2>
      <div className="mt-2 flex flex-wrap gap-x-8 gap-y-2 text-2xl font-semibold tabular-nums">
        <span className="flex items-center gap-2">
          <ArrowDown className="size-5 text-chart-1" aria-hidden />
          <span className="sr-only">Download</span>
          <TweenNumber value={t.down_bps} format={rate} />
        </span>
        <span className="flex items-center gap-2">
          <ArrowUp className="size-5 text-chart-2" aria-hidden />
          <span className="sr-only">Upload</span>
          <TweenNumber value={t.up_bps} format={rate} />
        </span>
      </div>
    </div>
  );
}

function DevicesCard({ onOpen }: { onOpen: () => void }) {
  const devices = useDevices();
  const online = devices.filter((d) => d.online).length;
  const blocked = notScanned(useScanState()) !== null;
  return (
    <button type="button" onClick={onOpen} className={`${card} text-left hover:bg-surface-2`}>
      <span className="text-sm text-muted">Devices online</span>
      <span className="mt-2 block text-3xl font-semibold tabular-nums">
        <TweenNumber value={online} format={(n) => `${Math.round(n ?? 0)}`} />
      </span>
      <span className="mt-1 block text-sm text-muted">{blocked ? "This network is not scanned" : `${devices.length} known`}</span>
    </button>
  );
}

const W = 200;
const H = 48;

function LatencyCard({ onOpen }: { onOpen: () => void }) {
  const series = useSeries();
  const net = bestInternet(series);
  const list = net ? (series.get(seriesKey("ping", net.target)) ?? []) : [];
  const path = sparkline(list, W, H);
  return (
    <button type="button" onClick={onOpen} className={`${card} text-left hover:bg-surface-2`}>
      <span className="text-sm text-muted">Latency, last 10 minutes</span>
      <span className="mt-2 block text-3xl font-semibold tabular-nums">
        <TweenNumber value={net?.ms ?? null} format={ms} />
      </span>
      {path ? (
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" className="mt-1 h-8 w-full" aria-hidden>
          <path
            d={path}
            fill="none"
            stroke="var(--accent)"
            strokeWidth="1.5"
            vectorEffect="non-scaling-stroke"
            strokeLinejoin="round"
          />
        </svg>
      ) : (
        <span className="mt-1 block text-sm text-muted">{net ? targetLabel(net.target) : "No samples yet"}</span>
      )}
    </button>
  );
}

function PlanCard({ go }: { go: Go }) {
  const plan = useDataPlan();
  return (
    <Section
      id="overview-plan"
      title="Data plan"
      link={plan?.limit === null ? "Set a limit" : "Details"}
      onOpen={() => (plan?.limit === null ? go("settings", "data") : go("usage"))}
    >
      {plan ? <PlanSummary plan={plan} /> : <div className="h-20 animate-pulse rounded bg-surface-2" />}
    </Section>
  );
}

function SecurityCard({ onOpen }: { onOpen: () => void }) {
  const checks = useSecurityChecks();
  const open = checks.filter((c) => c.level === "bad" || c.level === "warn");
  return (
    <Section id="overview-security" title="Security" link="All checks" onOpen={onOpen}>
      <div className="flex items-start gap-4">
        <SecurityShield checks={checks} className="size-8" />
        <div className="min-w-0 text-sm">
          <p className="font-medium">{verdict(checks)}</p>
          <ul className="mt-1.5 space-y-1 text-muted">
            {open.slice(0, 3).map((c) => (
              <li key={c.id} className="truncate">
                {c.title}
              </li>
            ))}
          </ul>
        </div>
      </div>
    </Section>
  );
}

function TopApps({ onOpen }: { onOpen: () => void }) {
  const { data, error } = useUsage("today");
  const apps = data?.summary.apps.slice(0, APPS) ?? [];
  const max = apps[0] ? total(apps[0]) : 0;
  return (
    <Section id="overview-apps" title="Top apps today" link="All apps" onOpen={onOpen}>
      {error ? (
        <p className="text-sm text-bad">{error}</p>
      ) : apps.length === 0 ? (
        <p className="text-sm text-muted">{data ? "No network activity recorded today." : "Loading…"}</p>
      ) : (
        <ol className="flex flex-col gap-3 text-sm">
          {apps.map((a) => (
            <li key={a.app_id} className="flex items-center gap-3">
              <AppIcon path={a.path} />
              <span className="w-36 truncate">{a.name}</span>
              <span className="h-1.5 flex-1 rounded-full bg-surface-2" aria-hidden>
                <span
                  className="block h-full rounded-full bg-accent transition-[width]"
                  style={{ width: `${max > 0 ? (total(a) / max) * 100 : 0}%` }}
                />
              </span>
              <span className="w-20 text-right tabular-nums">{bytes(total(a))}</span>
            </li>
          ))}
        </ol>
      )}
    </Section>
  );
}

function Recent({ go }: { go: Go }) {
  const activity = useActivity();
  const latest = useMemo(() => (activity ? entries(activity, "all", 0).slice(0, ENTRIES) : null), [activity]);
  return (
    <Section id="overview-activity" title="Recent activity" link="All activity" onOpen={() => go("activity")}>
      {!latest ? (
        <p className="text-sm text-muted">Loading…</p>
      ) : latest.length === 0 ? (
        <p className="text-sm text-muted">Nothing yet. New devices and outages show up here.</p>
      ) : (
        <ActivityList entries={latest} go={go} time="ago" />
      )}
    </Section>
  );
}
