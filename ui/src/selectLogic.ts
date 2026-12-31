// Pure keyboard and positioning logic for the custom Select listbox.

export interface Rect {
  top: number;
  left: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export interface Viewport {
  width: number;
  height: number;
}

export interface MenuPosition {
  top: number;
  left: number;
  minWidth: number;
  maxHeight: number;
  placement: "bottom" | "top";
}

const GAP = 4;
const EDGE_PAD = 8;
const MAX_MENU_H = 256;

/** Moves active option index by `delta` with wrapping. Returns -1 when empty. */
export function nextOptionIndex(current: number, delta: number, count: number): number {
  if (count <= 0) return -1;
  if (current < 0 || current >= count) return delta >= 0 ? 0 : count - 1;
  return (current + delta + count) % count;
}

/** First or last valid index, or -1 when empty. */
export function edgeOptionIndex(edge: "first" | "last", count: number): number {
  if (count <= 0) return -1;
  return edge === "first" ? 0 : count - 1;
}

/** Case-insensitive prefix match starting after `from`, wrapping around. */
export function typeaheadOptionIndex(
  labels: readonly string[],
  query: string,
  from: number,
): number {
  const needle = query.trim().toLowerCase();
  if (!needle || labels.length === 0) return -1;
  const start = (from + 1 + labels.length) % labels.length;
  for (let offset = 0; offset < labels.length; offset++) {
    const i = (start + offset) % labels.length;
    if (labels[i]!.toLowerCase().startsWith(needle)) {
      return i;
    }
  }
  return -1;
}

/** Positions a Select listbox relative to its trigger, flipping if needed. */
export function positionMenu(
  trigger: Rect,
  estimatedHeight: number,
  viewport: Viewport,
): MenuPosition {
  const below = Math.max(0, viewport.height - trigger.bottom - GAP - EDGE_PAD);
  const above = Math.max(0, trigger.top - GAP - EDGE_PAD);
  const wanted = Math.min(Math.max(estimatedHeight, 40), MAX_MENU_H);
  const placement: "bottom" | "top" = below >= wanted || below >= above ? "bottom" : "top";
  const maxHeight = Math.max(
    80,
    Math.min(MAX_MENU_H, placement === "bottom" ? below : above),
  );
  const actualH = Math.min(wanted, maxHeight);
  const top =
    placement === "bottom"
      ? Math.min(trigger.bottom + GAP, Math.max(EDGE_PAD, viewport.height - actualH - EDGE_PAD))
      : Math.max(EDGE_PAD, trigger.top - GAP - actualH);
  const minWidth = Math.min(Math.max(trigger.width, 120), Math.max(120, viewport.width - EDGE_PAD * 2));
  const left = Math.max(EDGE_PAD, Math.min(trigger.left, viewport.width - minWidth - EDGE_PAD));
  return { top, left, minWidth, maxHeight, placement };
}
