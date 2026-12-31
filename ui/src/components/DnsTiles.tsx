import { ms } from "../format";
import { DNS_TARGETS, seriesKey, targetLabel, useLatest } from "../metrics";
import { cardSurface } from "./Page";

function DnsTile({ target }: { target: string }) {
  const s = useLatest(seriesKey("dns", target));
  return (
    <li className={`p-4 ${cardSurface}`}>
      <div className="text-sm text-muted">{targetLabel(target)}</div>
      <div className="mt-1 text-xl font-semibold tabular-nums">
        {s && s.ms === null ? <span className="text-bad">Timed out</span> : ms(s?.ms ?? null)}
      </div>
    </li>
  );
}

/** Latest DNS lookup time per resolver. */
export function DnsTiles() {
  return (
    <section aria-labelledby="dns-title">
      <h2 id="dns-title" className="mb-3 font-medium">
        DNS lookup time
      </h2>
      <ul className="grid grid-cols-3 gap-3">
        {DNS_TARGETS.map((t) => (
          <DnsTile key={t} target={t} />
        ))}
      </ul>
    </section>
  );
}
