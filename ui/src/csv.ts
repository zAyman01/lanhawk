// Tables as CSV text. No I/O, so `node --test` can run it.

export type Cell = string | number | null;

/** What a spreadsheet would run as a formula when a cell starts with it. */
const FORMULA = /^[=+\-@\t\r]/;

/** Names come from other devices on the network, so text never becomes a formula. */
function cell(v: Cell): string {
  if (v === null) return "";
  if (typeof v === "number") return String(v);
  const text = FORMULA.test(v) ? `'${v}` : v;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

/** Starts with a byte order mark: without it Excel misreads other alphabets. */
export function csv(header: readonly string[], rows: readonly (readonly Cell[])[]): string {
  return `\uFEFF${[header, ...rows].map((r) => `${r.map(cell).join(",")}\r\n`).join("")}`;
}

/** "2026-01-05 07:08:09" in local time, which spreadsheets read as a date. */
export function localStamp(ts: number): string {
  const d = new Date(ts);
  const two = (n: number) => String(n).padStart(2, "0");
  const date = [d.getFullYear(), two(d.getMonth() + 1), two(d.getDate())].join("-");
  return `${date} ${[d.getHours(), d.getMinutes(), d.getSeconds()].map(two).join(":")}`;
}
