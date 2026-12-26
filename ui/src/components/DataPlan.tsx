import { useId, useState } from "react";
import { TriangleAlert } from "lucide-react";
import { errorText } from "../api";
import { correctDataUsed } from "../dataPlan";
import { axisText, bytes, pct, shortDate } from "../format";
import { countedSince, nothingCounted, outlook } from "../plan";
import type { DataPlan } from "../types";
import { Button } from "./Button";
import { field } from "./Page";

/** Where the meter changes its colour; the helper alerts at the same share. */
const NEARLY = 0.8;
const GB = 1e9;

const size = (n: number) => axisText(bytes(n));

/** How much of the plan is used, and what is left for the other days. */
export function PlanSummary({ plan }: { plan: DataPlan }) {
  const o = outlook(plan);
  if (plan.limit === null || o.share === null || o.left === null || o.perDay === null) {
    if (nothingCounted(plan)) return <p className="text-muted">Nothing counted yet.</p>;
    return (
      <p>
        <span className="text-2xl font-semibold tabular-nums">{size(plan.used)}</span>{" "}
        <span className="text-muted">used since {shortDate(countedSince(plan) ?? plan.start)}</span>
      </p>
    );
  }
  const bar = o.share >= 1 ? "bg-bad" : o.share >= NEARLY ? "bg-warn" : "bg-accent";
  const passes = o.share < 1 && o.expected !== null && o.expected > plan.limit;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-baseline justify-between gap-4">
        <p>
          <span className="text-2xl font-semibold tabular-nums">{size(plan.used)}</span>{" "}
          <span className="text-muted">of {size(plan.limit)} used</span>
        </p>
        <span className="font-medium tabular-nums">{pct(o.share)}</span>
      </div>
      <div
        role="meter"
        aria-label="Data plan used"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.min(100, Math.round(o.share * 100))}
        aria-valuetext={`${pct(o.share)} used`}
        className="h-3 overflow-hidden rounded-full bg-surface-2"
      >
        <div className={`h-full rounded-full ${bar}`} style={{ width: `${Math.min(1, o.share) * 100}%` }} />
      </div>
      <p className="text-sm text-muted">
        {o.share >= 1
          ? `The plan is used up. It starts over on ${shortDate(plan.end)}.`
          : o.daysLeft === 1
            ? `${size(o.left)} left for today. The plan starts over tomorrow.`
            : `${size(o.left)} left until ${shortDate(plan.end)}, about ${size(o.perDay)} a day.`}
      </p>
      {passes && (
        <p className="flex items-center gap-2 text-sm text-warn">
          <TriangleAlert className="size-4 shrink-0" aria-hidden />
          At this pace you will use about {size(o.expected!)} by then.
        </p>
      )}
    </div>
  );
}

/** Lets the user enter what the provider counted, which may differ from ours. */
export function PlanCorrection({ plan }: { plan: DataPlan }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const since = countedSince(plan);

  const send = async (used: number | null) => {
    setBusy(true);
    try {
      await correctDataUsed(used);
      setError(null);
      setOpen(false);
      setText("");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-3 text-sm">
      <div className="flex flex-wrap items-center gap-3">
        <p className="flex-1 text-muted">
          {plan.source === "router"
            ? "Counted by your router, for every device."
            : "Counts only this PC, because your router reports no totals."}
          {since !== null && ` Nothing was counted before ${shortDate(since)}.`}
          {plan.corrected && " Set to your provider's number, and counted from there."}
        </p>
        {plan.corrected && (
          <Button disabled={busy} onClick={() => void send(null)}>
            Use Lanhawk's count
          </Button>
        )}
        <Button aria-expanded={open} onClick={() => setOpen((v) => !v)}>
          Match my provider
        </Button>
      </div>
      {open && (
        <form
          className="flex flex-wrap items-end gap-3 rounded-lg bg-surface-2 p-4"
          onSubmit={(e) => {
            e.preventDefault();
            void send(Number(text) * GB);
          }}
        >
          <div className="flex flex-col gap-1">
            <label htmlFor={id}>Used in this period, according to your provider</label>
            <span className="flex items-center gap-2">
              <input
                id={id}
                type="number"
                inputMode="decimal"
                min={0}
                max={1_000_000}
                step="any"
                required
                autoFocus
                value={text}
                onChange={(e) => setText(e.target.value)}
                className={`${field} w-32 bg-surface`}
              />
              GB
            </span>
          </div>
          <Button type="submit" look="primary" disabled={busy}>
            Save
          </Button>
        </form>
      )}
      {error && (
        <p role="alert" className="text-bad">
          {error}
        </p>
      )}
    </div>
  );
}
