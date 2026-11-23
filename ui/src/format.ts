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

/** "14 h 20 m", "35 m", "0 m". */
export function span(ms: number): string {
  const h = Math.floor(ms / HOUR);
  const m = Math.floor((ms % HOUR) / MINUTE);
  return h > 0 ? `${h} h ${m} m` : `${m} m`;
}

/** Sort key for dotted IPv4; other addresses sort after, as text. */
export function ipKey(ip: string | null): string {
  if (!ip) return "~";
  const parts = ip.split(".");
  if (parts.length !== 4) return `~${ip}`;
  return parts.map((p) => p.padStart(3, "0")).join(".");
}

export const typeLabel: Record<string, string> = {
  router: "Router",
  pc: "Computer",
  phone: "Phone",
  tablet: "Tablet",
  tv: "TV",
  printer: "Printer",
  speaker: "Speaker",
  camera: "Camera",
  console: "Console",
  iot: "Smart device",
  unknown: "Unknown",
};

export { DAY, HOUR };
