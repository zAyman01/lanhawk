import { useState } from "react";
import { MapPin, Wifi, WifiOff } from "lucide-react";
import { api, errorText } from "../api";
import type { Band, WifiLink, WifiSecurity, WifiSnapshot } from "../types";
import { useWifi } from "../wifi";
import { Button } from "./Button";
import { card } from "./Page";
import { Segmented } from "./Segmented";
import { Tooltip } from "./Tooltip";

const BANDS: readonly Band[] = ["2.4", "5", "6"];

const SECURITY: Record<WifiSecurity, string> = {
  open: "None",
  enhanced_open: "Encrypted, no password",
  wep: "WEP",
  wpa: "WPA",
  wpa2: "WPA2",
  wpa3: "WPA3",
  unknown: "—",
};

/** 1 to 4 bars from signal strength. */
export function signalBars(dbm: number): number {
  if (dbm >= -55) return 4;
  if (dbm >= -67) return 3;
  if (dbm >= -75) return 2;
  return 1;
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
    ["Security", SECURITY[link.security]],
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
      <dl className="mt-3 grid grid-cols-2 gap-x-6 gap-y-1 text-sm sm:grid-cols-5">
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

/** What the user can do about a busy channel. */
function channelAdvice(band: Band, current: number | null, best: number | undefined): string | null {
  if (best === undefined) return null;
  if (current === null) return `The least crowded channel is ${best}.`;
  if (current === best) return `You are on channel ${current}. No other channel is less crowded.`;
  // Routers do not offer every channel of these bands, and some differ by country.
  const where = band === "2.4" ? "on the router's page" : "on the router's page, if it offers it";
  return `You are on channel ${current}. Channel ${best} is less crowded: choose it ${where}.`;
}

function Congestion({ snap }: { snap: WifiSnapshot }) {
  const bands = BANDS.filter((b) => snap.congestion.some((l) => l.band === b));
  const [picked, setPicked] = useState<Band | null>(null);
  const linkBand = snap.link?.band ?? null;
  const band = [picked, linkBand, bands[0]].find((b) => b && bands.includes(b));
  if (!band) return <p className="mt-4 text-sm text-muted">No nearby networks found yet.</p>;

  const loads = snap.congestion.filter((l) => l.band === band);
  const max = Math.max(1, ...loads.map((l) => l.others));
  const current = linkBand === band ? (snap.link?.channel ?? null) : null;
  const best = snap.best[band];
  return (
    <div className="mt-5">
      <div className="flex items-center justify-between gap-4">
        <h3 className="text-sm font-medium">Networks of others by channel</h3>
        <Segmented
          label="Band"
          options={bands.map((b) => ({ id: b, label: `${b} GHz` }))}
          value={band}
          onChange={setPicked}
        />
      </div>
      <ul className="mt-3 flex h-28 items-end gap-1">
        {loads.map((l) => {
          const tone = l.channel === current ? "text-accent" : "text-muted";
          return (
            <Tooltip
              key={l.channel}
              content={`Channel ${l.channel}: ${l.others} other networks share its air time, the strongest at ${l.strongest_dbm} dBm`}
            >
              <li className="flex min-w-6 flex-1 flex-col items-center gap-1 text-[11px] tabular-nums">
                <span className="text-muted">
                  {l.others}
                  <span className="sr-only"> other networks on channel {l.channel}</span>
                </span>
                <span
                  className={`w-full rounded-t forced-color-adjust-none ${l.channel === current ? "bg-accent" : "bg-muted/60"}`}
                  style={{ height: `${(l.others / max) * 72}px` }}
                  aria-hidden
                />
                <span className={tone} aria-hidden>
                  {l.channel}
                </span>
              </li>
            </Tooltip>
          );
        })}
      </ul>
      <p className="mt-2 text-sm text-muted">{channelAdvice(band, current, best)}</p>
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
        <Button onClick={() => void open()} className="mt-3">
          Open location settings
        </Button>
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
    <section aria-labelledby="wifi-title" className={card}>
      <h2 id="wifi-title" className="mb-3 font-medium">
        Wi-Fi
      </h2>
      {body}
    </section>
  );
}
