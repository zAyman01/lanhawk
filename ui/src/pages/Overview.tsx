import { useMemo } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { HealthRing } from "../components/HealthRing";
import { TweenNumber } from "../components/TweenNumber";
import { bps, bytes, ms, pct } from "../format";
import { bestInternet, health, sparkline } from "../health";
import { seriesKey, targetLabel, useSeries } from "../metrics";
import type { Go } from "../pages";
import { useDevices } from "../store";
import { useThroughput } from "../throughput";
import { useUsage } from "../usage";
import { total } from "../usageMath";

const TOP_APPS = 5;

const card = "rounded-card border border-line bg-surface p-5";

export function Overview({ go }: { go: Go }) {
  return (
    <section aria-labelledby="page-title" className="flex flex-col gap-6">
      <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
        Overview
      </h1>
      <div className="grid gap-6 lg:grid-cols-2">
        <HealthCard />
        <div className="grid grid-cols-2 gap-6">
          <ThroughputCard />
          <DevicesCard onOpen={() => go("devices")} />
          <LatencyCard onOpen={() => go("metrics")} />
        </div>
      </div>
      <TopApps onOpen={() => go("usage")} />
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
          <dd className="tabular-nums">{pct(net?.loss ?? null)}</dd>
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
          <ArrowDown className="size-5 text-accent" aria-hidden />
          <span className="sr-only">Download</span>
          <TweenNumber value={t.down_bps} format={rate} />
        </span>
        <span className="flex items-center gap-2">
          <ArrowUp className="size-5 text-good" aria-hidden />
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
  return (
    <button type="button" onClick={onOpen} className={`${card} text-left hover:bg-surface-2`}>
      <span className="text-sm text-muted">Devices online</span>
      <span className="mt-2 block text-3xl font-semibold tabular-nums">
        <TweenNumber value={online} format={(n) => `${Math.round(n ?? 0)}`} />
      </span>
      <span className="mt-1 block text-sm text-muted">{devices.length} known</span>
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

function TopApps({ onOpen }: { onOpen: () => void }) {
  const { data, error } = useUsage("today");
  const apps = data?.summary.apps.slice(0, TOP_APPS) ?? [];
  const max = apps[0] ? total(apps[0]) : 0;
  return (
    <section aria-labelledby="top-apps" className={card}>
      <div className="flex items-center justify-between">
        <h2 id="top-apps" className="text-lg font-semibold">
          Top apps today
        </h2>
        <button type="button" onClick={onOpen} className="text-sm text-accent hover:underline">
          All usage
        </button>
      </div>
      {error ? (
        <p className="mt-3 text-sm text-bad">{error}</p>
      ) : apps.length === 0 ? (
        <p className="mt-3 text-sm text-muted">
          {data ? "No network activity recorded today." : "Loading…"}
        </p>
      ) : (
        <ol className="mt-3 flex flex-col gap-3 text-sm">
          {apps.map((a) => (
            <li key={a.app_id} className="flex items-center gap-3">
              <AppIcon path={a.path} />
              <span className="w-48 truncate">{a.name}</span>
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
    </section>
  );
}
