import { useMemo } from "react";
import { bytes } from "../format";
import type { RollupBucket, UsagePoint } from "../types";
import { StackedBars } from "./StackedBars";

interface Props {
  /** Whose traffic it is, for screen readers. */
  name: string;
  /** Every hour or day, idle ones too. */
  points: readonly UsagePoint[];
  bucket: RollupBucket;
  height?: number;
  stale?: boolean;
}

/** Download and upload per hour or day. */
export function TrafficBars({ name, points, bucket, height, stale }: Props) {
  const starts = useMemo(() => points.map((p) => p.start), [points]);
  const stacks = useMemo(
    () => [
      { label: "Down", color: 0, values: points.map((p) => p.bytes_in) },
      { label: "Up", color: 1, values: points.map((p) => p.bytes_out) },
    ],
    [points],
  );
  const sum = (key: "bytes_in" | "bytes_out") => bytes(points.reduce((a, p) => a + p[key], 0));
  return (
    <StackedBars
      starts={starts}
      bucket={bucket}
      stacks={stacks}
      height={height}
      stale={stale}
      summary={`${name}: ${sum("bytes_in")} down and ${sum("bytes_out")} up, shown per ${bucket}.`}
    />
  );
}
