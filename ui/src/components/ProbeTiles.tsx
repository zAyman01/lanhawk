import { ms, pct } from "../format";
import { pingTargetsOf, seriesKey, targetLabel, useSeries } from "../metrics";

/** Latest RTT, jitter and 60 s loss per ping target. */
export function ProbeTiles() {
  const series = useSeries();
  return (
    <ul className="grid grid-cols-[repeat(auto-fit,minmax(11rem,1fr))] gap-3" aria-label="Ping targets">
      {pingTargetsOf(series).map((t) => {
        const list = series.get(seriesKey("ping", t));
        const s = list?.length ? list[list.length - 1]! : null;
        const lossy = (s?.loss ?? 0) > 0;
        return (
          <li key={t} className="rounded-card border border-line bg-surface p-4">
            <div className="truncate text-sm text-muted" title={t}>
              {targetLabel(t)}
            </div>
            <div className="mt-1 text-2xl font-semibold tabular-nums">
              {s && s.ms === null ? <span className="text-bad">Lost</span> : ms(s?.ms ?? null)}
            </div>
            <dl className="mt-2 grid grid-cols-2 gap-x-2 text-xs text-muted">
              <dt>Jitter</dt>
              <dd className="text-right tabular-nums text-fg">{ms(s?.jitter_ms ?? null)}</dd>
              <dt>Loss</dt>
              <dd className={`text-right tabular-nums ${lossy ? "text-bad" : "text-fg"}`}>
                {pct(s?.loss ?? null)}
              </dd>
            </dl>
          </li>
        );
      })}
    </ul>
  );
}
