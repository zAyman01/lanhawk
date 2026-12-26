import { useEffect } from "react";
import { motion, useReducedMotionConfig, useSpring, useTransform } from "framer-motion";
import { bps, ms } from "../format";
import type { SpeedRunState } from "../speedRun";

const MIN = 1e6;
const MAX = 2e9;
const SWEEP = 240;
const R = 80;
const CX = 100;
const CY = 100;
/** Ends before the labels. */
const NEEDLE = R - 30;
const PHASE_LABEL = { latency: "Latency", download: "Download", upload: "Upload" } as const;

/** 0..1 on a log scale from 1 Mbps to 2 Gbps. */
export function gaugeFraction(v: number): number {
  if (v <= MIN) return 0;
  return Math.min(1, Math.log(v / MIN) / Math.log(MAX / MIN));
}

function point(angle: number, r = R) {
  const a = ((angle - 90) * Math.PI) / 180;
  return [CX + r * Math.cos(a), CY + r * Math.sin(a)] as const;
}

function arc(from: number, to: number): string {
  const [x0, y0] = point(from);
  const [x1, y1] = point(to);
  return `M ${x0} ${y0} A ${R} ${R} 0 ${to - from > 180 ? 1 : 0} 1 ${x1} ${y1}`;
}

const START = -SWEEP / 2;
const END = SWEEP / 2;
const TICKS = [1e6, 1e7, 1e8, 1e9];

/** Log-scale speed gauge: live speed while running, last result when idle. */
export function SpeedGauge({ state, lastDown }: { state: SpeedRunState; lastDown: number | null }) {
  const reduce = useReducedMotionConfig();
  const running = state.type === "running" ? state : null;
  const value = running
    ? (running.phase === "latency" ? 0 : (running.current_bps ?? 0))
    : state.type === "finished"
      ? state.result.down_bps
      : (lastDown ?? 0);

  const spring = useSpring(gaugeFraction(value), { stiffness: 120, damping: 20 });
  useEffect(() => {
    const f = gaugeFraction(value);
    if (reduce) spring.jump(f);
    else spring.set(f);
  }, [value, reduce, spring]);
  const angle = useTransform(spring, (f) => START + f * SWEEP);
  const tipX = useTransform(angle, (a) => point(a, NEEDLE)[0]);
  const tipY = useTransform(angle, (a) => point(a, NEEDLE)[1]);
  const fillPath = useTransform(spring, (f) => (f > 0.001 ? arc(START, START + f * SWEEP) : ""));

  const label = running ? PHASE_LABEL[running.phase] : state.type === "finished" ? "Download" : "Last download";
  const big =
    running?.phase === "latency"
      ? ms(running.latency_ms)
      : value > 0
        ? bps(value)
        : "—";

  return (
    <figure className="flex flex-col items-center">
      <svg viewBox="0 0 200 170" className="w-full max-w-sm" aria-hidden>
        <path d={arc(START, END)} stroke="var(--surface-2)" strokeWidth={12} fill="none" strokeLinecap="round" />
        <motion.path d={fillPath} stroke="var(--accent)" strokeWidth={12} fill="none" strokeLinecap="round" />
        {TICKS.map((t) => {
          const a = START + gaugeFraction(t) * SWEEP;
          const [x, y] = point(a, R - 20);
          return (
            <text key={t} x={x} y={y} textAnchor="middle" dominantBaseline="middle" fontSize={8} fill="var(--text-muted)">
              {t >= 1e9 ? "1G" : t >= 1e8 ? "100M" : t >= 1e7 ? "10M" : "1M"}
            </text>
          );
        })}
        <motion.line x1={CX} y1={CY} x2={tipX} y2={tipY} stroke="var(--text)" strokeWidth={2.5} strokeLinecap="round" />
        <circle cx={CX} cy={CY} r={5} fill="var(--text)" />
        <text x={CX} y={CY + 32} textAnchor="middle" fontSize={18} fontWeight={600} fill="var(--text)">
          {big}
        </text>
        <text x={CX} y={CY + 48} textAnchor="middle" fontSize={9} fill="var(--text-muted)">
          {label}
        </text>
      </svg>
      {running && (
        <div className="mt-1 h-1 w-48 overflow-hidden rounded bg-surface-2" aria-hidden>
          <div className="h-full bg-accent transition-[width] duration-200" style={{ width: `${running.fraction * 100}%` }} />
        </div>
      )}
      <figcaption className="sr-only" aria-live="polite">
        {running ? `${PHASE_LABEL[running.phase]} test running.` : `${label}: ${big}.`}
      </figcaption>
    </figure>
  );
}
