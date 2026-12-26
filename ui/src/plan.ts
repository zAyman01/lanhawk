// What the data plan's numbers mean for the rest of the cycle. No I/O, so
// `node --test` can run it.

import { DAY } from "./format.ts";
import type { DataPlan } from "./types";
import { total } from "./usageMath.ts";

export interface Outlook {
  /** 0..1, and above 1 past the limit; null without a limit. */
  share: number | null;
  /** Bytes until the limit, never below zero. */
  left: number | null;
  /** Days until the plan renews, today included. */
  daysLeft: number;
  /** Bytes each of these days may take. */
  perDay: number | null;
  /** Bytes the whole cycle takes at the pace so far; null until a day was counted. */
  expected: number | null;
}

/** The first day counted, when it came after the cycle began: `used` is too low then. Else null. */
export function countedSince(p: DataPlan): number | null {
  const first = p.days[0]?.start;
  return first !== undefined && first > p.start && !p.corrected ? first : null;
}

/** True after an install and for the first moments of a cycle: `used` means nothing yet. */
export const nothingCounted = (p: DataPlan): boolean => p.days.length === 0 && !p.corrected;

export function outlook(p: DataPlan, now = Date.now()): Outlook {
  const today = new Date(now).setHours(0, 0, 0, 0);
  // Rounded: a day is an hour longer or shorter when the clocks change.
  const daysLeft = Math.max(1, Math.round((p.end - today) / DAY));
  const left = p.limit === null ? null : Math.max(0, p.limit - p.used);
  // Counting may have begun in the middle of the cycle, so the pace comes from
  // the days Lanhawk counted, not from `used`.
  const counted = p.days[0] ? now - p.days[0].start : 0;
  const pace = p.days.reduce((a, d) => a + total(d), 0) / counted;
  return {
    share: p.limit ? p.used / p.limit : null,
    left,
    daysLeft,
    perDay: left === null ? null : left / daysLeft,
    expected: counted >= DAY ? p.used + pace * Math.max(0, p.end - now) : null,
  };
}
