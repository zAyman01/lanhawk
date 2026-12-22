// Current data rate: the whole network when the router reports it, else the
// apps on this PC.

import { useEffect, useRef, useState } from "react";
import { onLanEvent } from "./api";
import { useRouter } from "./router";

/** The helper flushes app usage this often. */
const TICK_MS = 10_000;
/** No tick means no traffic: the helper skips empty ones. */
const IDLE_MS = 25_000;

export interface Throughput {
  scope: "network" | "pc";
  down_bps: number | null;
  up_bps: number | null;
}

export function useThroughput(): Throughput {
  const router = useRouter();
  const [pc, setPc] = useState<{ down: number; up: number } | null>(null);
  const idle = useRef(0);

  useEffect(() => {
    const arm = () => {
      window.clearTimeout(idle.current);
      idle.current = window.setTimeout(() => setPc({ down: 0, up: 0 }), IDLE_MS);
    };
    const un = onLanEvent((e) => {
      if (e.type !== "usage_tick" || !e.data.collecting) return;
      const rate = (key: "bytes_in" | "bytes_out") =>
        ((e.data.apps.reduce((a, x) => a + x[key], 0) + e.data.other[key]) * 8000) / TICK_MS;
      setPc({ down: rate("bytes_in"), up: rate("bytes_out") });
      arm();
    });
    return () => {
      window.clearTimeout(idle.current);
      void un.then((f) => f());
    };
  }, []);

  if (router?.wan) return { scope: "network", ...router.wan };
  return { scope: "pc", down_bps: pc?.down ?? null, up_bps: pc?.up ?? null };
}
