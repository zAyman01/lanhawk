import { useEffect, useRef } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";

/** A design token's current value, e.g. `cssVar("--accent")`. */
export function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/** Line colours for series, in order, from the design tokens. */
export function seriesColors(): string[] {
  return [cssVar("--accent"), cssVar("--good"), cssVar("--warn"), "#a78bfa", cssVar("--bad")];
}

/** Axis styling shared by every chart. */
export function axis(extra: Partial<uPlot.Axis> = {}): uPlot.Axis {
  const muted = cssVar("--text-muted");
  const line = cssVar("--border");
  return {
    stroke: muted,
    grid: { stroke: line, width: 1 },
    ticks: { stroke: line, width: 1 },
    font: "11px Segoe UI Variable, Segoe UI, system-ui, sans-serif",
    ...extra,
  };
}

interface Props {
  /** Recreates the plot when its identity changes; memoize it. */
  options: Omit<uPlot.Options, "width" | "height">;
  data: uPlot.AlignedData;
  height: number;
  className?: string;
}

/**
 * Thin uPlot wrapper. The plot is created once per `options`; data changes
 * are applied in one animation frame, and the width follows the container.
 */
export function Chart({ options, data, height, className }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const latest = useRef(data);
  const frame = useRef(0);
  latest.current = data;

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const u = new uPlot({ ...options, width: el.clientWidth, height }, latest.current, el);
    plot.current = u;
    const ro = new ResizeObserver(() => {
      if (el.clientWidth !== u.width) u.setSize({ width: el.clientWidth, height });
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      u.destroy();
      plot.current = null;
    };
  }, [options, height]);

  useEffect(() => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      plot.current?.setData(latest.current);
    });
  }, [data]);

  return <div ref={box} className={className} aria-hidden />;
}
