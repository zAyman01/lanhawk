import { useEffect, useRef } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { axisText, clock, DAY, HOUR, MINUTE, shortDate } from "../format";
import { useColors } from "../prefs";

/** A design token's current value, e.g. `cssVar("--accent")`. */
export function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

export interface Palette {
  /** The colour of a place in the chart palette; null is the grey "Other". */
  series: (place: number | null) => string;
  surface: string;
  muted: string;
}

const PLACES = 8;

function readPalette(): Palette {
  const colors = Array.from({ length: PLACES }, (_, i) => cssVar(`--chart-${i + 1}`));
  const muted = cssVar("--text-muted");
  return {
    series: (place) => (place === null ? muted : colors[place % PLACES]!),
    surface: cssVar("--surface"),
    muted,
  };
}

export type ChartOptions = (p: Palette) => Pick<uPlot.Options, "series"> & Partial<uPlot.Options>;

/** The value at the cursor; nothing while the pointer is elsewhere. */
export function legendValue(format: (n: number) => string): uPlot.Series.Value {
  return (_u, v, _series, idx) => (idx === null ? "" : typeof v === "number" ? format(v) : "—");
}

/** Solid squares in the series' colours, listed in the order of the series. */
export function legend(p: Palette, places: readonly (number | null)[]): uPlot.Legend {
  return { markers: { width: 0, fill: (_u, i) => p.series(places[i - 1] ?? null) } };
}

const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0) === t;

/** Steps of the time axis. None is below a minute, which its labels end with. */
const TIME_STEPS = [
  ...[1, 2, 5, 10, 15, 30].map((n) => n * MINUTE),
  ...[1, 2, 3, 4, 6, 8, 12].map((n) => n * HOUR),
  ...[1, 2, 3, 5, 7, 14, 30, 60, 90, 180].map((n) => n * DAY),
];

/** Options every chart shares: axes, grid, crosshair and no zooming. */
function base(format: (n: number) => string): Omit<uPlot.Options, "width" | "height" | "series"> {
  const muted = cssVar("--text-muted");
  const line = { stroke: cssVar("--border"), width: 1 };
  const look: uPlot.Axis = {
    stroke: muted,
    grid: line,
    ticks: { ...line, size: 4 },
    font: "11px Segoe UI Variable, Segoe UI, system-ui, sans-serif",
  };
  return {
    ms: 1,
    cursor: { y: false, drag: { x: false, y: false } },
    axes: [
      {
        ...look,
        grid: { show: false },
        size: 30,
        space: 72,
        incrs: TIME_STEPS,
        values: (_u, times, _axis, _space, step) =>
          times.map((t) => (step >= DAY || midnight(t) ? shortDate(t) : clock(t))),
      },
      { ...look, size: 64, space: 36, values: (_u, values) => values.map((n) => axisText(format(n))) },
    ],
  };
}

interface Props {
  /** Builds the plot; memoize it, a new function builds a new plot. */
  options: ChartOptions;
  data: uPlot.AlignedData;
  /** Writes a value on the axis; keep its identity, too. */
  format: (n: number) => string;
  height: number;
  /** What the chart shows, in words: the drawing itself is hidden from screen readers. */
  summary: string;
  /** New data is on its way; this is the old one. */
  stale?: boolean;
}

/**
 * Thin uPlot wrapper. The plot is built anew when `options` or the theme
 * change; data changes are applied in one animation frame, and the width
 * follows the container.
 */
export function Chart({ options, data, format, height, summary, stale = false }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const latest = useRef(data);
  const frame = useRef(0);
  const colors = useColors();
  latest.current = data;

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const own = options(readPalette());
    const u = new uPlot({ ...base(format), ...own, width: el.clientWidth, height }, latest.current, el);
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
  }, [options, format, height, colors]);

  useEffect(() => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      plot.current?.setData(latest.current);
    });
  }, [data]);

  return (
    <figure className={`transition-opacity ${stale ? "opacity-50" : ""}`} aria-busy={stale}>
      <div ref={box} aria-hidden />
      <figcaption className="sr-only">{summary}</figcaption>
    </figure>
  );
}
