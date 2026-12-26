import type { DeviceType } from "./types";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export function ago(ts: number, now = Date.now()): string {
  const d = Math.max(0, now - ts);
  if (d < MINUTE) return "Just now";
  if (d < HOUR) return `${Math.floor(d / MINUTE)} min ago`;
  if (d < DAY) return `${Math.floor(d / HOUR)} h ago`;
  return `${Math.floor(d / DAY)} d ago`;
}

/** "5 d 20 h", "14 h 20 min", "35 min", "45 s": the largest unit and the next. */
export function span(ms: number): string {
  const two = (big: number, bigUnit: string, small: number, smallUnit: string) =>
    small > 0 ? `${big} ${bigUnit} ${small} ${smallUnit}` : `${big} ${bigUnit}`;
  if (ms >= DAY) return two(Math.floor(ms / DAY), "d", Math.floor((ms % DAY) / HOUR), "h");
  if (ms >= HOUR) return two(Math.floor(ms / HOUR), "h", Math.floor((ms % HOUR) / MINUTE), "min");
  if (ms >= MINUTE) return `${Math.floor(ms / MINUTE)} min`;
  return `${Math.floor(ms / 1_000)} s`;
}

/** "Today", "Yesterday", "Friday, 8 May", with the year when it is another one. */
export function dayLabel(ts: number, now = Date.now()): string {
  const day = new Date(ts);
  const today = new Date(now);
  if (day.toDateString() === today.toDateString()) return "Today";
  today.setDate(today.getDate() - 1);
  if (day.toDateString() === today.toDateString()) return "Yesterday";
  return day.toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: day.getFullYear() === new Date(now).getFullYear() ? undefined : "numeric",
  });
}

/** "14:05" or "2:05 PM", as Windows is set. */
export function clock(ts: number): string {
  return new Date(ts).toLocaleTimeString(undefined, { timeStyle: "short" });
}

/** "8 May" or "May 8". */
export function shortDate(ts: number): string {
  return new Date(ts).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

/** Sort key for dotted IPv4; other addresses sort after, as text. */
export function ipKey(ip: string | null): string {
  if (!ip) return "~";
  const parts = ip.split(".");
  if (parts.length !== 4) return `~${ip}`;
  return parts.map((p) => p.padStart(3, "0")).join(".");
}

export const typeLabel: Record<DeviceType, string> = {
  router: "Router",
  pc: "Computer",
  phone: "Phone",
  tablet: "Tablet",
  tv: "TV",
  printer: "Printer",
  speaker: "Speaker",
  camera: "Camera",
  console: "Console",
  watch: "Watch",
  server: "Server or NAS",
  network: "Switch or access point",
  iot: "Smart device",
  unknown: "Unknown",
};

/** "12 ms", "0.8 ms", "—". */
export function ms(n: number | null): string {
  if (n === null || !Number.isFinite(n)) return "—";
  return n < 10 ? `${n.toFixed(1)} ms` : `${Math.round(n)} ms`;
}

/** Fraction 0..1 as "0%", "2.5%", "100%"; "—" when unknown. */
export function pct(f: number | null): string {
  if (f === null || !Number.isFinite(f)) return "—";
  const p = f * 100;
  return p === 0 || p >= 10 ? `${Math.round(p)}%` : `${p.toFixed(1)}%`;
}

/** Bits per second: "940 Mbps", "12.4 Mbps", "850 kbps". */
export function bps(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(n >= 1e10 ? 0 : 2)} Gbps`;
  if (n >= 1e6) return n >= 1e8 ? `${Math.round(n / 1e6)} Mbps` : `${(n / 1e6).toFixed(1)} Mbps`;
  return `${Math.round(n / 1e3)} kbps`;
}

/** Bytes, base 1000: "512 B", "1.2 KB", "340.5 MB", "2.1 GB". */
export function bytes(n: number): string {
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) {
    n /= 1000;
    i++;
  }
  return i === 0 ? `${Math.round(n)} B` : `${n.toFixed(1)} ${units[i]}`;
}

/** A formatted number for an axis: "250.0 MB" becomes "250 MB", "5.0%" becomes "5%". */
export function axisText(text: string): string {
  return text.replace(/\.0(?!\d)/, "");
}

export { DAY, HOUR, MINUTE };
