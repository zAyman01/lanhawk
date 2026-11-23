import { useState, type KeyboardEvent } from "react";
import { MapPin, Wifi, WifiOff } from "lucide-react";
import { api, errorText } from "../api";
import type { Band, ChannelLoad, WifiLink, WifiNetwork, WifiSnapshot } from "../types";
import { useWifi } from "../wifi";

const BANDS: readonly Band[] = ["2.4", "5", "6"];

/** 1 to 4 bars from signal strength. */
export function signalBars(dbm: number): number {
  if (dbm >= -55) return 4;
  if (dbm >= -67) return 3;
  if (dbm >= -75) return 2;
  return 1;
}

/** Channel with the fewest overlapping networks: 1, 6 or 11 on 2.4 GHz. */
export function leastCrowded(band: Band, loads: ChannelLoad[], nearby: WifiNetwork[]): number | null {
  if (band === "2.4") {
    const on = nearby.filter((n) => n.band === "2.4");
    const score = (c: number) => on.filter((n) => Math.abs(n.channel - c) <= 4).length;
    return [1, 6, 11].reduce((best, c) => (score(c) < score(best) ? c : best));
  }
  if (loads.length === 0) return null;
  return loads.reduce((best, l) => (l.overlapping < best.overlapping ? l : best)).channel;
}

function Bars({ dbm }: { dbm: number }) {
  const n = signalBars(dbm);
  return (
    <span className="inline-flex h-4 items-end gap-0.5" aria-hidden>
      {[1, 2, 3, 4].map((i) => (
        <span
          key={i}
          className={`w-1 rounded-sm ${i <= n ? "bg-accent" : "bg-surface-2"}`}
          style={{ height: `${i * 25}%` }}
        />
      ))}
    </span>
  );
}

function LinkDetails({ link }: { link: WifiLink }) {
  const rows: [string, string][] = [
    ["Band", link.band ? `${link.band} GHz` : "—"],
    ["Channel", link.channel?.toString() ?? "—"],
    ["Link speed", link.rx_mbps !== null ? `${link.rx_mbps} / ${link.tx_mbps ?? "—"} Mbps` : "—"],
    ["Standard", link.phy],
  ];
  return (
    <div>
      <div className="flex items-center gap-3">
        <Wifi className="size-5 text-accent" aria-hidden />
        <span className="truncate text-lg font-semibold">{link.ssid ?? "Hidden network"}</span>
        <span className="ml-auto flex items-center gap-2 text-sm tabular-nums">
          <Bars dbm={link.signal_dbm} />
          <span>{link.signal_dbm} dBm</span>
          <span className="sr-only">, {signalBars(link.signal_dbm)} of 4 bars</span>
        </span>
      </div>
      <dl className="mt-3 grid grid-cols-2 gap-x-6 gap-y-1 text-sm sm:grid-cols-4">
        {rows.map(([k, v]) => (
          <div key={k}>
            <dt className="text-muted">{k}</dt>
            <dd className="tabular-nums">{v}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function Congestion({ snap }: { snap: WifiSnapshot }) {
  const bands = BANDS.filter((b) => snap.congestion.some((l) => l.band === b));
  const [picked, setPicked] = useState<Band | null>(null);
  const linkBand = snap.link?.band ?? null;
  const band =
    picked && bands.includes(picked)
      ? picked
      : linkBand && bands.includes(linkBand)
        ? linkBand
        : bands[0];

  if (!band) return <p className="mt-4 text-sm text-muted">No nearby networks found yet.</p>;

  const loads = snap.congestion.filter((l) => l.band === band);
  const max = Math.max(1, ...loads.map((l) => l.overlapping));
  const current = linkBand === band ? (snap.link?.channel ?? null) : null;
  const best = leastCrowded(band, loads, snap.nearby);
  const here = current !== null ? loads.find((l) => l.channel === current) : undefined;
  const summary =
    (here
      ? `Channel ${here.channel}: ${here.overlapping} ${here.overlapping === 1 ? "network overlaps" : "networks overlap"}. `
      : "") +
    (best !== null ? `Least crowded: ${best}.` : "");

  const onKey = (e: KeyboardEvent) => {
    const i = bands.indexOf(band);
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const next = bands[(i + step + bands.length) % bands.length]!;
    setPicked(next);
    document.getElementById(`wifi-tab-${next}`)?.focus();
  };

  return (
    <div className="mt-5">
      <div className="flex items-center justify-between">
        <h3 className="text-sm font-medium">Channel congestion</h3>
        <div
          role="tablist"
          aria-label="Band"
          className="flex rounded-lg bg-surface-2 p-0.5 text-sm"
          onKeyDown={onKey}
        >
          {bands.map((b) => (
            <button
              key={b}
              id={`wifi-tab-${b}`}
              type="button"
              role="tab"
              aria-selected={b === band}
              aria-controls="wifi-congestion"
              tabIndex={b === band ? 0 : -1}
              onClick={() => setPicked(b)}
              className={`rounded-md px-3 py-1 ${b === band ? "bg-surface text-fg shadow-sm" : "text-muted hover:text-fg"}`}
            >
              {b} GHz
            </button>
          ))}
        </div>
      </div>
      <div id="wifi-congestion" role="tabpanel" aria-labelledby={`wifi-tab-${band}`}>
        <div className="mt-3 flex h-28 items-end gap-1" aria-hidden>
          {loads.map((l) => (
            <div key={l.channel} className="flex min-w-6 flex-1 flex-col items-center gap-1">
              <span className="text-[10px] text-muted tabular-nums">{l.overlapping}</span>
              <div
                className={`w-full rounded-t ${l.channel === current ? "bg-accent" : "bg-muted/40"}`}
                style={{ height: `${(l.overlapping / max) * 72}px` }}
                title={`Channel ${l.channel}: ${l.networks} on channel, ${l.overlapping} overlapping, strongest ${l.strongest_dbm} dBm`}
              />
              <span
                className={`text-[10px] tabular-nums ${l.channel === current ? "text-accent" : "text-muted"}`}
              >
                {l.channel}
              </span>
            </div>
          ))}
        </div>
        <p className="sr-only">{summary}</p>
        {best !== null && (
          <p className="mt-2 text-xs text-muted" aria-hidden>
            Least crowded channel: {best}
          </p>
        )}
      </div>
    </div>
  );
}

function LocationDenied() {
  const [error, setError] = useState<string | null>(null);
  const open = () =>
    api.openLocationSettings().then(
      () => setError(null),
      (e: unknown) => setError(errorText(e)),
    );
  return (
    <div className="flex items-start gap-3">
      <MapPin className="mt-0.5 size-5 shrink-0 text-warn" aria-hidden />
      <div>
        <h3 className="font-medium">Wi-Fi details need location access</h3>
        <p className="mt-1 text-sm text-muted">
          Windows only shares Wi-Fi names and nearby networks with apps that have location
          permission. Lanhawk uses it only to read Wi-Fi details; your location is never stored or
          sent.
        </p>
        <button
          type="button"
          onClick={() => void open()}
          className="mt-3 rounded-lg border border-line bg-surface-2 px-3 py-1.5 text-sm font-medium hover:border-accent"
        >
          Open location settings
        </button>
        {error && <p className="mt-2 text-sm text-bad">{error}</p>}
      </div>
    </div>
  );
}

/** Current Wi-Fi link and nearby channel congestion (app-side, live only). */
export function WifiPanel() {
  const wifi = useWifi();
  let body;
  if (!wifi) body = <div className="h-16 animate-pulse rounded bg-surface-2" />;
  else if (wifi.type === "location_denied") body = <LocationDenied />;
  else if (wifi.type === "no_adapter")
    body = (
      <p className="flex items-center gap-2 text-sm text-muted">
        <WifiOff className="size-4" aria-hidden />
        No Wi-Fi adapter. Wi-Fi details appear when this PC uses Wi-Fi.
      </p>
    );
  else if (wifi.type === "radio_off")
    body = (
      <p className="flex items-center gap-2 text-sm text-muted">
        <WifiOff className="size-4" aria-hidden />
        Wi-Fi is turned off. Wi-Fi details appear when it is on.
      </p>
    );
  else if (wifi.type === "error") body = <p className="text-sm text-muted">{wifi.data}</p>;
  else
    body = (
      <>
        {wifi.data.link ? (
          <LinkDetails link={wifi.data.link} />
        ) : (
          <p className="text-sm text-muted">Not connected to Wi-Fi.</p>
        )}
        <Congestion snap={wifi.data} />
      </>
    );
  return (
    <section aria-labelledby="wifi-title" className="rounded-card border border-line bg-surface p-5">
      <h2 id="wifi-title" className="mb-3 font-medium">
        Wi-Fi
      </h2>
      {body}
    </section>
  );
}
