// Current internet speed: of the whole network when the router reports it,
// else of this PC.

import { useEffect, useRef, useState } from "react";
import { onLanEvent } from "./api";
import { useRouter } from "./router";

/** The helper sends what this PC used this often. */
const TICK_MS = 10_000;
/** No tick means no traffic: the helper skips empty ones. */
const IDLE_MS = 25_000;

export interface Throughput {
  scope: "network" | "pc";
  down_bps: number | null;
  up_bps: number | null;
}

const IDLE = { down: 0, up: 0 };
const bps = (bytes: number) => (bytes * 8_000) / TICK_MS;

export function useThroughput(): Throughput {
  const router = useRouter();
  const [pc, setPc] = useState<{ down: number; up: number } | null>(null);
  const idle = useRef(0);

  useEffect(() => {
    const un = onLanEvent((e) => {
      if (e.type === "usage_tick" && e.data.collecting) {
        // Traffic is being read, so silence about the internet means none.
        setPc((p) => p ?? IDLE);
      } else if (e.type === "internet_tick" && e.data.source === "this_pc") {
        setPc({ down: bps(e.data.bytes_in), up: bps(e.data.bytes_out) });
        window.clearTimeout(idle.current);
        idle.current = window.setTimeout(() => setPc(IDLE), IDLE_MS);
      }
    });
    return () => {
      window.clearTimeout(idle.current);
      void un.then((f) => f());
    };
  }, []);

  if (router?.wan) return { scope: "network", ...router.wan };
  return { scope: "pc", down_bps: pc?.down ?? null, up_bps: pc?.up ?? null };
}
