// Positions for the radial network map. No I/O, so `node --test` can run it.

/** More devices than this are only counted. */
export const MAP_MAX = 72;
/** Places on each ring, inner to outer. */
const RINGS = [10, 22, 40] as const;

export interface Place {
  id: number;
  /** -1..1 from the centre. */
  x: number;
  y: number;
  ring: number;
}

/**
 * Spreads ids over up to three rings around the router. The same ids always
 * get the same places, in the order given.
 */
export function layout(ids: readonly number[]): Place[] {
  const shown = ids.slice(0, MAP_MAX);
  const rings: number[][] = [];
  let at = 0;
  for (const size of RINGS) {
    if (at >= shown.length) break;
    rings.push(shown.slice(at, at + size));
    at += size;
  }
  return rings.flatMap((ring, r) => {
    // One ring sits halfway out; more fill the space evenly.
    const radius = rings.length === 1 ? 0.68 : 0.42 + (0.54 * r) / (rings.length - 1);
    return ring.map((id, i) => {
      // Rings are turned against each other so links do not overlap.
      const angle = (2 * Math.PI * (i + r * 0.5)) / ring.length - Math.PI / 2;
      return { id, x: Math.cos(angle) * radius, y: Math.sin(angle) * radius, ring: r };
    });
  });
}
