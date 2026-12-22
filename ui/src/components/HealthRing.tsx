import { motion, useReducedMotionConfig } from "framer-motion";
import type { Health } from "../health";
import { duration, ease } from "../motion";
import { TweenNumber } from "./TweenNumber";

const R = 70;
const LENGTH = 2 * Math.PI * R;
const stroke = { good: "var(--good)", warn: "var(--warn)", bad: "var(--bad)" } as const;

/** Health score as a ring that fills and recolours as the network changes. */
export function HealthRing({ health }: { health: Health | null }) {
  const reduce = useReducedMotionConfig();
  const color = health ? stroke[health.tone] : "var(--border)";
  return (
    <div className="relative size-44 shrink-0">
      <svg viewBox="0 0 160 160" className="size-full -rotate-90" aria-hidden>
        <circle cx="80" cy="80" r={R} fill="none" stroke="var(--surface-2)" strokeWidth="12" />
        <motion.circle
          cx="80"
          cy="80"
          r={R}
          fill="none"
          strokeWidth="12"
          strokeLinecap="round"
          strokeDasharray={LENGTH}
          initial={false}
          animate={{ strokeDashoffset: LENGTH * (1 - (health?.score ?? 0) / 100), stroke: color }}
          transition={{ duration: reduce ? 0 : duration.slow, ease }}
        />
      </svg>
      <div className="absolute inset-0 grid place-content-center text-center">
        <span className="text-4xl font-semibold tabular-nums">
          <TweenNumber value={health?.score ?? null} format={(n) => (n === null ? "—" : `${Math.round(n)}`)} />
        </span>
        <span className="text-sm text-muted">{health?.label ?? "Measuring…"}</span>
      </div>
    </div>
  );
}
