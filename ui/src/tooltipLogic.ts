// Pure placement and clamping logic for the custom Tooltip popover.

import type { Rect, Viewport } from "./selectLogic.ts";

export type TooltipSide = "top" | "bottom" | "left" | "right";

export interface Size {
  width: number;
  height: number;
}

export interface TooltipCoords {
  top: number;
  left: number;
  side: TooltipSide;
}

const GAP = 8;
const EDGE_PAD = 8;

const OPPOSITE: Record<TooltipSide, TooltipSide> = {
  top: "bottom",
  bottom: "top",
  left: "right",
  right: "left",
};

function fits(side: TooltipSide, trigger: Rect, tip: Size, viewport: Viewport): boolean {
  switch (side) {
    case "top":
      return trigger.top - GAP - tip.height >= EDGE_PAD;
    case "bottom":
      return trigger.bottom + GAP + tip.height <= viewport.height - EDGE_PAD;
    case "left":
      return trigger.left - GAP - tip.width >= EDGE_PAD;
    case "right":
      return trigger.right + GAP + tip.width <= viewport.width - EDGE_PAD;
  }
}

/** Places a tooltip on `preferred`, flipping to the opposite side if needed. */
export function placeTooltip(
  trigger: Rect,
  tip: Size,
  viewport: Viewport,
  preferred: TooltipSide = "top",
): TooltipCoords {
  const side = fits(preferred, trigger, tip, viewport)
    ? preferred
    : fits(OPPOSITE[preferred], trigger, tip, viewport)
      ? OPPOSITE[preferred]
      : preferred;

  let top = 0;
  let left = 0;
  if (side === "top") {
    top = trigger.top - GAP - tip.height;
    left = trigger.left + (trigger.width - tip.width) / 2;
  } else if (side === "bottom") {
    top = trigger.bottom + GAP;
    left = trigger.left + (trigger.width - tip.width) / 2;
  } else if (side === "left") {
    top = trigger.top + (trigger.height - tip.height) / 2;
    left = trigger.left - GAP - tip.width;
  } else {
    top = trigger.top + (trigger.height - tip.height) / 2;
    left = trigger.right + GAP;
  }

  return {
    side,
    top: Math.max(EDGE_PAD, Math.min(top, Math.max(EDGE_PAD, viewport.height - tip.height - EDGE_PAD))),
    left: Math.max(EDGE_PAD, Math.min(left, Math.max(EDGE_PAD, viewport.width - tip.width - EDGE_PAD))),
  };
}
